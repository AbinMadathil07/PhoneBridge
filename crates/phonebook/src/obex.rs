//! The part of OBEX (Object Exchange) that downloading a phonebook needs:
//! connect, GET until the phone says it's done, disconnect.

/// PBAP's OBEX target, from the Phone Book Access Profile specification.
const PBAP_TARGET: [u8; 16] = [
    0x79, 0x61, 0x35, 0xf0, 0xf0, 0xc5, 0x11, 0xd8, 0x09, 0x66, 0x08, 0x00, 0x20, 0x0c, 0x9a, 0x66,
];

/// The largest packet this side accepts; the phone keeps its replies within it.
const MAX_PACKET: u16 = 0xFFFE;
const OBEX_VERSION: u8 = 0x10;

const CONNECT: u8 = 0x80;
const DISCONNECT: u8 = 0x81;
const GET_FINAL: u8 = 0x83;

pub(crate) const CONTINUE: u8 = 0x90;
pub(crate) const SUCCESS: u8 = 0xA0;
pub(crate) const UNAUTHORIZED: u8 = 0xC1;
pub(crate) const FORBIDDEN: u8 = 0xC3;

const HEADER_NAME: u8 = 0x01;
const HEADER_TYPE: u8 = 0x42;
const HEADER_TARGET: u8 = 0x46;
const HEADER_BODY: u8 = 0x48;
const HEADER_END_OF_BODY: u8 = 0x49;
const HEADER_APP_PARAMETERS: u8 = 0x4C;
const HEADER_CONNECTION_ID: u8 = 0xCB;

const PHONEBOOK: &str = "telecom/pb.vcf";
const PHONEBOOK_TYPE: &str = "x-bt/phonebook";
const TAG_MAX_LIST_COUNT: u8 = 0x04;
const TAG_PROPERTY_SELECTOR: u8 = 0x06;
const TAG_FORMAT: u8 = 0x07;
const FORMAT_VCARD_30: u8 = 0x01;
/// VERSION, FN, N and TEL: names and numbers, without photos.
const NAMES_AND_NUMBERS: u64 = 0b1000_0111;
const NO_LIMIT: u16 = 0xFFFF;

/// Connect replies have version, flags and packet size before their headers.
const CONNECT_REPLY_PREFIX: usize = 7;
const PACKET_PREFIX: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MalformedPacket;

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Reply {
    pub code: u8,
    pub connection_id: Option<u32>,
    pub body: Vec<u8>,
}

pub(crate) fn connect_request() -> Vec<u8> {
    let mut body = vec![OBEX_VERSION, 0x00];
    body.extend_from_slice(&MAX_PACKET.to_be_bytes());
    push_bytes_header(&mut body, HEADER_TARGET, &PBAP_TARGET);
    packet(CONNECT, body)
}

/// The first GET names the phonebook and what to put in each vCard.
pub(crate) fn phonebook_request(connection_id: u32) -> Vec<u8> {
    let mut body = connection_header(connection_id);
    push_text_header(&mut body, HEADER_NAME, PHONEBOOK);
    let mut kind = PHONEBOOK_TYPE.as_bytes().to_vec();
    kind.push(0);
    push_bytes_header(&mut body, HEADER_TYPE, &kind);
    let mut parameters = vec![TAG_FORMAT, 1, FORMAT_VCARD_30, TAG_PROPERTY_SELECTOR, 8];
    parameters.extend_from_slice(&NAMES_AND_NUMBERS.to_be_bytes());
    parameters.extend_from_slice(&[TAG_MAX_LIST_COUNT, 2]);
    parameters.extend_from_slice(&NO_LIMIT.to_be_bytes());
    push_bytes_header(&mut body, HEADER_APP_PARAMETERS, &parameters);
    packet(GET_FINAL, body)
}

/// Asks for the next part after a "continue" reply.
pub(crate) fn next_part_request(connection_id: u32) -> Vec<u8> {
    packet(GET_FINAL, connection_header(connection_id))
}

pub(crate) fn disconnect_request(connection_id: u32) -> Vec<u8> {
    packet(DISCONNECT, connection_header(connection_id))
}

/// Takes the first whole packet off the front of `received`, once it has all arrived.
pub(crate) fn take_packet(received: &mut Vec<u8>) -> Result<Option<Vec<u8>>, MalformedPacket> {
    if received.len() < PACKET_PREFIX {
        return Ok(None);
    }
    let length = usize::from(u16::from_be_bytes([received[1], received[2]]));
    if length < PACKET_PREFIX {
        return Err(MalformedPacket);
    }
    if received.len() < length {
        return Ok(None);
    }
    Ok(Some(received.drain(..length).collect()))
}

pub(crate) fn parse_reply(packet: &[u8], to_connect: bool) -> Result<Reply, MalformedPacket> {
    let prefix = if to_connect { CONNECT_REPLY_PREFIX } else { PACKET_PREFIX };
    if packet.len() < prefix {
        return Err(MalformedPacket);
    }
    let mut reply = Reply { code: packet[0], ..Reply::default() };
    let mut rest = &packet[prefix..];
    while !rest.is_empty() {
        let (id, value, size) = next_header(rest)?;
        match id {
            HEADER_BODY | HEADER_END_OF_BODY => reply.body.extend_from_slice(value),
            HEADER_CONNECTION_ID => {
                let bytes: [u8; 4] = value.try_into().map_err(|_| MalformedPacket)?;
                reply.connection_id = Some(u32::from_be_bytes(bytes));
            }
            _ => {}
        }
        rest = &rest[size..];
    }
    Ok(reply)
}

/// A header's id, value and total size. The top two bits of the id give its
/// shape: text or bytes with a length, one byte, or four bytes.
fn next_header(data: &[u8]) -> Result<(u8, &[u8], usize), MalformedPacket> {
    let id = data[0];
    let (start, size) = match id >> 6 {
        0 | 1 => {
            let length = data.get(1..3).ok_or(MalformedPacket)?;
            (3, usize::from(u16::from_be_bytes([length[0], length[1]])))
        }
        2 => (1, 2),
        _ => (1, 5),
    };
    if size < start || data.len() < size {
        return Err(MalformedPacket);
    }
    Ok((id, &data[start..size], size))
}

/// OBEX requests here are a few dozen bytes, well inside the 16-bit length.
fn packet(opcode: u8, body: Vec<u8>) -> Vec<u8> {
    let mut out = vec![opcode];
    out.extend_from_slice(&((body.len() + PACKET_PREFIX) as u16).to_be_bytes());
    out.extend(body);
    out
}

fn push_bytes_header(out: &mut Vec<u8>, id: u8, value: &[u8]) {
    out.push(id);
    out.extend_from_slice(&((value.len() + PACKET_PREFIX) as u16).to_be_bytes());
    out.extend_from_slice(value);
}

/// Text headers are UTF-16 (big-endian) ending in a null character.
fn push_text_header(out: &mut Vec<u8>, id: u8, text: &str) {
    let mut value: Vec<u8> = text.encode_utf16().flat_map(u16::to_be_bytes).collect();
    value.extend_from_slice(&[0, 0]);
    push_bytes_header(out, id, &value);
}

fn connection_header(connection_id: u32) -> Vec<u8> {
    let mut out = vec![HEADER_CONNECTION_ID];
    out.extend_from_slice(&connection_id.to_be_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connect_request_targets_pbap() {
        let request = connect_request();
        assert_eq!(&request[..7], &[0x80, 0x00, 0x1A, 0x10, 0x00, 0xFF, 0xFE]);
        assert_eq!(&request[7..10], &[0x46, 0x00, 0x13]);
        assert_eq!(&request[10..], &PBAP_TARGET);
    }

    #[test]
    fn phonebook_request_names_the_phonebook() {
        let request = phonebook_request(1);
        assert_eq!(request[0], 0x83);
        assert_eq!(usize::from(u16::from_be_bytes([request[1], request[2]])), request.len());
        assert_eq!(&request[3..8], &[0xCB, 0, 0, 0, 1]);
        let name: Vec<u8> = "telecom/pb.vcf".encode_utf16().flat_map(u16::to_be_bytes).collect();
        assert!(request.windows(name.len()).any(|w| w == name.as_slice()));
        assert!(request.windows(15).any(|w| w == b"x-bt/phonebook\0"));
        let selector = [0x06, 8, 0, 0, 0, 0, 0, 0, 0, 0x87];
        assert!(request.windows(selector.len()).any(|w| w == selector));
    }

    #[test]
    fn short_requests_carry_the_connection() {
        assert_eq!(next_part_request(7), vec![0x83, 0x00, 0x08, 0xCB, 0, 0, 0, 7]);
        assert_eq!(disconnect_request(7), vec![0x81, 0x00, 0x08, 0xCB, 0, 0, 0, 7]);
    }

    #[test]
    fn packets_are_taken_once_complete() {
        let mut received = vec![0xA0, 0x00, 0x05, 0x48];
        assert_eq!(take_packet(&mut received), Ok(None));
        received.extend_from_slice(&[0x00, 0x90, 0x00]);
        assert_eq!(take_packet(&mut received), Ok(Some(vec![0xA0, 0x00, 0x05, 0x48, 0x00])));
        assert_eq!(received, vec![0x90, 0x00]);
        assert_eq!(take_packet(&mut vec![0xA0, 0x00, 0x01]), Err(MalformedPacket));
    }

    #[test]
    fn reads_connect_reply() {
        let packet = [0xA0, 0x00, 0x0C, 0x10, 0x00, 0x20, 0x00, 0xCB, 0x00, 0x00, 0x00, 0x2A];
        let reply = parse_reply(&packet, true).unwrap();
        assert_eq!(reply.code, SUCCESS);
        assert_eq!(reply.connection_id, Some(42));
    }

    #[test]
    fn collects_body_and_skips_other_headers() {
        let mut packet = vec![0x90, 0x00, 0x00];
        packet.extend_from_slice(&[0x4C, 0x00, 0x07, 0x08, 0x02, 0x02, 0x5C]);
        packet.extend_from_slice(&[0x48, 0x00, 0x06, b'a', b'b', b'c']);
        packet.extend_from_slice(&[0x97, 0x01]);
        let length = packet.len() as u16;
        packet[1..3].copy_from_slice(&length.to_be_bytes());
        let reply = parse_reply(&packet, false).unwrap();
        assert_eq!(reply.code, CONTINUE);
        assert_eq!(reply.body, b"abc");
    }

    #[test]
    fn rejects_truncated_headers() {
        assert_eq!(parse_reply(&[0xA0, 0x00, 0x06, 0x48, 0x00, 0x09], false), Err(MalformedPacket));
        assert_eq!(parse_reply(&[0xA0, 0x00], false), Err(MalformedPacket));
        assert_eq!(parse_reply(&[0xA0, 0x00, 0x05, 0xCB, 0x00], false), Err(MalformedPacket));
    }
}
