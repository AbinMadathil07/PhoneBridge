//! The steps of downloading the phonebook, one OBEX reply at a time. Free of
//! Bluetooth types, so the whole exchange can be tested.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::obex::{self, MalformedPacket};
use crate::vcard::parse_vcards;
use crate::Contact;

pub type PullResult = Result<Vec<Contact>, PullError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PullError {
    InvalidAddress,
    NotPaired,
    /// The phone's Bluetooth services don't include a phonebook server.
    NotOffered,
    /// IOBluetooth's status when the channel to the phonebook didn't open.
    ChannelFailed(i32),
    WriteFailed(i32),
    /// The phone's OBEX response code.
    Refused(u8),
    Closed,
    Malformed,
    /// The phone didn't finish in time; it may be waiting for its user to allow access.
    TimedOut,
    /// The download stopped without a result, for instance when its process ended.
    Interrupted,
}

impl PullError {
    /// A fixed word for log lines.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::InvalidAddress => "invalidAddress",
            Self::NotPaired => "notPaired",
            Self::NotOffered => "notOffered",
            Self::ChannelFailed(_) => "channelFailed",
            Self::WriteFailed(_) => "writeFailed",
            Self::Refused(_) => "refused",
            Self::Closed => "closed",
            Self::Malformed => "malformed",
            Self::TimedOut => "timedOut",
            Self::Interrupted => "interrupted",
        }
    }
}

impl fmt::Display for PullError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidAddress => f.write_str("That isn't a Bluetooth address."),
            Self::NotPaired => f.write_str("The phone isn't paired with this Mac."),
            Self::NotOffered => f.write_str(
                "The phone doesn't offer its contacts over Bluetooth. If it should, try again in a moment.",
            ),
            Self::ChannelFailed(status) => {
                write!(f, "Couldn't reach the phone's contacts (0x{:08X}).", *status as u32)
            }
            Self::WriteFailed(status) => {
                write!(f, "Lost the connection while asking for contacts (0x{:08X}).", *status as u32)
            }
            Self::Refused(obex::UNAUTHORIZED | obex::FORBIDDEN) => f.write_str(
                "The phone didn't allow access to its contacts. In the phone's Bluetooth settings \
                 for this Mac, turn on contact sharing, then sync again.",
            ),
            Self::Refused(code) => write!(f, "The phone couldn't share its contacts (OBEX 0x{code:02X})."),
            Self::Closed => f.write_str("The phone closed the connection before sending its contacts."),
            Self::Malformed => f.write_str("The phone sent contacts PhoneBridge couldn't read."),
            Self::TimedOut => f.write_str(
                "The phone didn't send its contacts in time. If it asked whether to share them, allow it, then sync again.",
            ),
            Self::Interrupted => f.write_str("Reading the contacts stopped before it finished. Try Sync now."),
        }
    }
}

impl std::error::Error for PullError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Opening,
    Connecting,
    Downloading { connection_id: u32 },
    Finished,
}

/// What to do with the channel next.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Send(Vec<u8>),
    /// `farewell` ends the OBEX session, once there is one.
    Finish { result: PullResult, farewell: Option<Vec<u8>> },
    Wait,
}

#[derive(Debug)]
pub(crate) struct Pull {
    stage: Stage,
    received: Vec<u8>,
    body: Vec<u8>,
}

impl Pull {
    pub(crate) fn new() -> Self {
        Self { stage: Stage::Opening, received: Vec::new(), body: Vec::new() }
    }

    /// The channel is open: start the OBEX session.
    pub(crate) fn opened(&mut self) -> Step {
        if self.stage != Stage::Opening {
            return Step::Wait;
        }
        self.stage = Stage::Connecting;
        Step::Send(obex::connect_request())
    }

    pub(crate) fn received(&mut self, bytes: &[u8]) {
        if self.stage != Stage::Finished {
            self.received.extend_from_slice(bytes);
        }
    }

    /// Handles the next whole reply, if one has arrived.
    pub(crate) fn next_step(&mut self) -> Step {
        if self.stage == Stage::Finished {
            return Step::Wait;
        }
        let packet = match obex::take_packet(&mut self.received) {
            Ok(Some(packet)) => packet,
            Ok(None) => return Step::Wait,
            Err(MalformedPacket) => return self.fail(PullError::Malformed, None),
        };
        match self.stage {
            Stage::Connecting => self.on_connect_reply(&packet),
            Stage::Downloading { connection_id } => self.on_part(connection_id, &packet),
            Stage::Opening | Stage::Finished => Step::Wait,
        }
    }

    /// Ends the pull from outside (the channel failed or closed). Returns
    /// whether it was still running, so its result is reported only once.
    pub(crate) fn stop(&mut self) -> bool {
        let running = self.stage != Stage::Finished;
        self.stage = Stage::Finished;
        running
    }

    fn on_connect_reply(&mut self, packet: &[u8]) -> Step {
        match obex::parse_reply(packet, true) {
            Ok(reply) if reply.code == obex::SUCCESS => match reply.connection_id {
                Some(connection_id) => {
                    self.stage = Stage::Downloading { connection_id };
                    Step::Send(obex::phonebook_request(connection_id))
                }
                None => self.fail(PullError::Malformed, None),
            },
            Ok(reply) => self.fail(PullError::Refused(reply.code), None),
            Err(MalformedPacket) => self.fail(PullError::Malformed, None),
        }
    }

    fn on_part(&mut self, connection_id: u32, packet: &[u8]) -> Step {
        let farewell = Some(obex::disconnect_request(connection_id));
        let reply = match obex::parse_reply(packet, false) {
            Ok(reply) => reply,
            Err(MalformedPacket) => return self.fail(PullError::Malformed, farewell),
        };
        self.body.extend_from_slice(&reply.body);
        match reply.code {
            obex::CONTINUE => Step::Send(obex::next_part_request(connection_id)),
            obex::SUCCESS => {
                self.stage = Stage::Finished;
                let body = std::mem::take(&mut self.body);
                let contacts = parse_vcards(&String::from_utf8_lossy(&body));
                Step::Finish { result: Ok(contacts), farewell }
            }
            code => self.fail(PullError::Refused(code), farewell),
        }
    }

    fn fail(&mut self, error: PullError, farewell: Option<Vec<u8>>) -> Step {
        self.stage = Stage::Finished;
        Step::Finish { result: Err(error), farewell }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(code: u8, headers: &[u8]) -> Vec<u8> {
        let mut packet = vec![code, 0, 0];
        packet.extend_from_slice(headers);
        let length = packet.len() as u16;
        packet[1..3].copy_from_slice(&length.to_be_bytes());
        packet
    }

    fn connect_reply(code: u8, connection_id: Option<u32>) -> Vec<u8> {
        let mut headers = vec![0x10, 0x00, 0x20, 0x00];
        if let Some(id) = connection_id {
            headers.push(0xCB);
            headers.extend_from_slice(&id.to_be_bytes());
        }
        reply(code, &headers)
    }

    fn body(id: u8, text: &str) -> Vec<u8> {
        let mut header = vec![id];
        header.extend_from_slice(&((text.len() + 3) as u16).to_be_bytes());
        header.extend_from_slice(text.as_bytes());
        header
    }

    #[test]
    fn downloads_in_parts() {
        let mut pull = Pull::new();
        assert_eq!(pull.opened(), Step::Send(obex::connect_request()));
        pull.received(&connect_reply(obex::SUCCESS, Some(9)));
        assert_eq!(pull.next_step(), Step::Send(obex::phonebook_request(9)));
        assert_eq!(pull.next_step(), Step::Wait);

        let first = reply(obex::CONTINUE, &body(0x48, "BEGIN:VCARD\r\nFN:Asha\r\nTEL:98123"));
        let (start, end) = first.split_at(5);
        pull.received(start);
        assert_eq!(pull.next_step(), Step::Wait);
        pull.received(end);
        assert_eq!(pull.next_step(), Step::Send(obex::next_part_request(9)));

        pull.received(&reply(obex::SUCCESS, &body(0x49, " 45678\r\nEND:VCARD\r\n")));
        match pull.next_step() {
            Step::Finish { result: Ok(contacts), farewell } => {
                assert_eq!(contacts.len(), 1);
                assert_eq!(contacts[0].name, "Asha");
                assert_eq!(contacts[0].numbers[0].number, "98123 45678");
                assert_eq!(farewell, Some(obex::disconnect_request(9)));
            }
            other => panic!("expected the contacts, got {other:?}"),
        }
        pull.received(&reply(obex::SUCCESS, &[]));
        assert_eq!(pull.next_step(), Step::Wait);
        assert!(!pull.stop());
    }

    #[test]
    fn reports_a_refusal() {
        let mut pull = Pull::new();
        pull.opened();
        pull.received(&connect_reply(obex::FORBIDDEN, None));
        assert_eq!(
            pull.next_step(),
            Step::Finish { result: Err(PullError::Refused(obex::FORBIDDEN)), farewell: None }
        );
        assert!(PullError::Refused(obex::FORBIDDEN).to_string().contains("contact sharing"));
    }

    #[test]
    fn rejects_a_session_without_connection_id() {
        let mut pull = Pull::new();
        pull.opened();
        pull.received(&connect_reply(obex::SUCCESS, None));
        assert_eq!(pull.next_step(), Step::Finish { result: Err(PullError::Malformed), farewell: None });
    }

    #[test]
    fn stops_once() {
        let mut pull = Pull::new();
        assert!(pull.stop());
        assert!(!pull.stop());
        assert_eq!(pull.opened(), Step::Wait);
    }

    #[test]
    fn errors_have_log_words() {
        assert_eq!(PullError::Closed.kind(), "closed");
        assert_eq!(PullError::TimedOut.kind(), "timedOut");
        assert_eq!(PullError::ChannelFailed(-536870212).to_string(), "Couldn't reach the phone's contacts (0xE00002BC).");
    }

    #[test]
    fn results_survive_a_trip_through_json() {
        let failed: PullResult = Err(PullError::Refused(obex::FORBIDDEN));
        let json = serde_json::to_string(&failed).unwrap();
        assert_eq!(serde_json::from_str::<PullResult>(&json).unwrap(), failed);
    }
}
