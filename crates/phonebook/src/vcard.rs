//! Reads names and numbers out of vCards, versions 2.1 and 3.0, the way
//! phones send them over PBAP. Everything else in a card is skipped.

use crate::{Contact, ContactNumber};

/// Contacts with a name and at least one number, in the order the phone sent them.
pub fn parse_vcards(text: &str) -> Vec<Contact> {
    let mut contacts = Vec::new();
    let mut card: Option<Card> = None;
    for line in logical_lines(text) {
        let Some(property) = Property::parse(&line) else {
            continue;
        };
        match property.name.as_str() {
            "BEGIN" if property.value.eq_ignore_ascii_case("VCARD") => card = Some(Card::default()),
            "END" if property.value.eq_ignore_ascii_case("VCARD") => {
                contacts.extend(card.take().and_then(Card::into_contact));
            }
            _ => {
                if let Some(card) = card.as_mut() {
                    card.add(property);
                }
            }
        }
    }
    contacts
}

#[derive(Default)]
struct Card {
    formatted_name: Option<String>,
    structured_name: Option<String>,
    numbers: Vec<ContactNumber>,
}

impl Card {
    fn add(&mut self, property: Property) {
        match property.name.as_str() {
            "FN" => self.formatted_name = non_empty(unescape(&property.value)),
            "N" => self.structured_name = structured_name(&property.value),
            "TEL" => self.add_number(&property),
            _ => {}
        }
    }

    fn add_number(&mut self, property: &Property) {
        let number = property.value.trim();
        let number = number.strip_prefix("tel:").unwrap_or(number).trim();
        let key = digits(number);
        let known = self.numbers.iter().any(|existing| digits(&existing.number) == key);
        if !key.is_empty() && !known {
            self.numbers.push(ContactNumber {
                number: number.to_owned(),
                label: number_label(&property.parameters),
            });
        }
    }

    fn into_contact(self) -> Option<Contact> {
        let name = self.formatted_name.or(self.structured_name)?;
        (!self.numbers.is_empty()).then_some(Contact { name, numbers: self.numbers })
    }
}

struct Property {
    /// Upper case, without a group prefix such as `item1.`.
    name: String,
    /// Upper case, e.g. `TYPE=CELL` or vCard 2.1's bare `CELL`.
    parameters: Vec<String>,
    /// Decoded from quoted-printable when marked so; escapes are left in.
    value: String,
}

impl Property {
    fn parse(line: &str) -> Option<Self> {
        let (head, raw_value) = line.split_once(':')?;
        let mut parts = head.split(';');
        let name = parts.next()?;
        let name = name.rsplit('.').next().unwrap_or(name).trim().to_ascii_uppercase();
        let parameters: Vec<String> = parts.map(|p| p.trim().to_ascii_uppercase()).collect();
        let value = if parameters.iter().any(|p| p.ends_with("QUOTED-PRINTABLE")) {
            decode_quoted_printable(raw_value)
        } else {
            raw_value.to_owned()
        };
        Some(Self { name, parameters, value })
    }
}

/// Joins folded lines: vCard 3.0 continues a line with a leading space or
/// tab, quoted-printable values (2.1) end a line with `=` instead.
fn logical_lines(text: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for raw in text.split('\n') {
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        match lines.last_mut() {
            Some(last) if raw.starts_with([' ', '\t']) => last.push_str(&raw[1..]),
            Some(last) if last.ends_with('=') && is_quoted_printable(last) => {
                last.pop();
                last.push_str(raw);
            }
            _ => lines.push(raw.to_owned()),
        }
    }
    lines
}

fn is_quoted_printable(line: &str) -> bool {
    line.split_once(':')
        .is_some_and(|(head, _)| head.to_ascii_uppercase().contains("QUOTED-PRINTABLE"))
}

fn decode_quoted_printable(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let pair = (bytes.get(i + 1).and_then(hex_digit), bytes.get(i + 2).and_then(hex_digit));
        match (bytes[i], pair) {
            (b'=', (Some(high), Some(low))) => {
                out.push((high << 4) | low);
                i += 3;
            }
            (byte, _) => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_digit(byte: &u8) -> Option<u8> {
    char::from(*byte).to_digit(16).and_then(|digit| u8::try_from(digit).ok())
}

/// `N` is family;given;additional;prefix;suffix. Shown as "prefix given additional family suffix".
fn structured_name(value: &str) -> Option<String> {
    let parts = split_components(value);
    let part = |i: usize| parts.get(i).map(|p| p.trim()).unwrap_or("");
    let ordered = [part(3), part(1), part(2), part(0), part(4)];
    non_empty(ordered.iter().filter(|p| !p.is_empty()).copied().collect::<Vec<_>>().join(" "))
}

/// Splits at unescaped semicolons, unescaping each part.
fn split_components(value: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => current.extend(escaped(chars.next())),
            ';' => parts.push(std::mem::take(&mut current)),
            other => current.push(other),
        }
    }
    parts.push(current);
    parts
}

fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            out.extend(escaped(chars.next()));
        } else {
            out.push(c);
        }
    }
    out
}

/// What a backslash escape stands for; a line break becomes a space.
fn escaped(next: Option<char>) -> Option<char> {
    next.map(|c| if matches!(c, 'n' | 'N') { ' ' } else { c })
}

fn number_label(parameters: &[String]) -> Option<String> {
    let types: Vec<&str> = parameters
        .iter()
        .flat_map(|p| p.strip_prefix("TYPE=").unwrap_or(p.as_str()).split(','))
        .map(|t| t.trim().trim_matches('"'))
        .collect();
    let has = |wanted: &[&str]| types.iter().any(|t| wanted.contains(t));
    let label = if has(&["CELL", "MOBILE", "X-MOBILE"]) {
        "Mobile"
    } else if has(&["FAX"]) {
        "Fax"
    } else if has(&["PAGER"]) {
        "Pager"
    } else if has(&["WORK"]) {
        "Work"
    } else if has(&["HOME"]) {
        "Home"
    } else if has(&["MAIN"]) {
        "Main"
    } else {
        return None;
    };
    Some(label.to_owned())
}

fn digits(number: &str) -> String {
    number.chars().filter(char::is_ascii_digit).collect()
}

fn non_empty(text: String) -> Option<String> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number(number: &str, label: Option<&str>) -> ContactNumber {
        ContactNumber { number: number.to_owned(), label: label.map(str::to_owned) }
    }

    #[test]
    fn reads_vcard_30() {
        let text = "BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Asha Kumar\r\nN:Kumar;Asha;;;\r\n\
                    TEL;TYPE=CELL:+91 98123 45678\r\nTEL;TYPE=WORK,VOICE:080 1234 5678\r\nEND:VCARD\r\n";
        assert_eq!(
            parse_vcards(text),
            vec![Contact {
                name: "Asha Kumar".into(),
                numbers: vec![number("+91 98123 45678", Some("Mobile")), number("080 1234 5678", Some("Work"))],
            }]
        );
    }

    #[test]
    fn reads_vcard_21_quoted_printable() {
        let text = "BEGIN:VCARD\nVERSION:2.1\n\
                    FN;CHARSET=UTF-8;ENCODING=QUOTED-PRINTABLE:=E0=A4=85=E0=A4=AE=E0=A4=BF=\n=E0=A4=A4\n\
                    TEL;CELL;PREF:9812345678\nEND:VCARD\n";
        let contacts = parse_vcards(text);
        assert_eq!(contacts.len(), 1);
        assert_eq!(contacts[0].name, "अमित");
        assert_eq!(contacts[0].numbers, vec![number("9812345678", Some("Mobile"))]);
    }

    #[test]
    fn unfolds_lines_and_unescapes() {
        let text = "BEGIN:VCARD\nVERSION:3.0\nFN:Dr. Ravi\n  Shankar\\, Jr.\nTEL:+44 20 7946 0958\nEND:VCARD";
        let contacts = parse_vcards(text);
        assert_eq!(contacts[0].name, "Dr. Ravi Shankar, Jr.");
        assert_eq!(contacts[0].numbers, vec![number("+44 20 7946 0958", None)]);
    }

    #[test]
    fn falls_back_to_structured_name() {
        let text = "BEGIN:VCARD\nVERSION:3.0\nFN:\nN:Rao;Meera;K;Dr.;\nitem1.TEL;TYPE=HOME:040 2345 6789\nEND:VCARD";
        let contacts = parse_vcards(text);
        assert_eq!(contacts[0].name, "Dr. Meera K Rao");
        assert_eq!(contacts[0].numbers[0].label.as_deref(), Some("Home"));
    }

    #[test]
    fn skips_cards_without_name_or_number_and_repeats() {
        let text = "BEGIN:VCARD\nVERSION:3.0\nFN:\nN:\nTEL:+919876543210\nEND:VCARD\n\
                    BEGIN:VCARD\nVERSION:3.0\nFN:No Number\nEND:VCARD\n\
                    BEGIN:VCARD\nVERSION:3.0\nFN:Twice\nTEL:98123 45678\nTEL:9812345678\nTEL:tel:+1-415-555-0123\nEND:VCARD\n";
        let contacts = parse_vcards(text);
        assert_eq!(contacts.len(), 1);
        assert_eq!(contacts[0].name, "Twice");
        assert_eq!(contacts[0].numbers, vec![number("98123 45678", None), number("+1-415-555-0123", None)]);
    }

    #[test]
    fn ignores_text_outside_cards() {
        assert!(parse_vcards("FN:Stray\nTEL:12345\n").is_empty());
        assert!(parse_vcards("").is_empty());
    }
}
