use std::fmt;

/// E.164 numbers have at most 15 digits; the extra room covers access
/// prefixes and service codes such as `*#06#`.
const MAX_DIAL_LENGTH: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InvalidNumber {
    Empty,
    TooLong,
    BadCharacter(char),
}

impl fmt::Display for InvalidNumber {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("the number is empty"),
            Self::TooLong => write!(f, "the number is longer than {MAX_DIAL_LENGTH} characters"),
            Self::BadCharacter(c) => write!(f, "'{c}' can't be dialled"),
        }
    }
}

impl std::error::Error for InvalidNumber {}

/// Strips the spacing and punctuation people type in phone numbers and checks
/// that what remains is dialable: digits, `*`, `#` and a leading `+`.
pub fn normalize_dial_string(input: &str) -> Result<String, InvalidNumber> {
    let mut dial = String::with_capacity(input.len());
    for c in input.trim().chars() {
        match c {
            '0'..='9' | '*' | '#' => dial.push(c),
            '+' if dial.is_empty() => dial.push(c),
            ' ' | '-' | '(' | ')' | '.' | '\u{a0}' => {}
            other => return Err(InvalidNumber::BadCharacter(other)),
        }
    }
    if dial.is_empty() || dial == "+" {
        return Err(InvalidNumber::Empty);
    }
    if dial.len() > MAX_DIAL_LENGTH {
        return Err(InvalidNumber::TooLong);
    }
    Ok(dial)
}

/// Keys a phone keypad can send as DTMF tones during a call.
pub fn is_dtmf_digit(c: char) -> bool {
    matches!(c, '0'..='9' | '*' | '#' | 'A'..='D')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_formatting() {
        assert_eq!(
            normalize_dial_string(" +91 (98765) 43-210 ").as_deref(),
            Ok("+919876543210")
        );
        assert_eq!(normalize_dial_string("*#06#").as_deref(), Ok("*#06#"));
    }

    #[test]
    fn rejects_bad_input() {
        assert_eq!(normalize_dial_string(""), Err(InvalidNumber::Empty));
        assert_eq!(normalize_dial_string(" + "), Err(InvalidNumber::Empty));
        assert_eq!(
            normalize_dial_string("12;ATH"),
            Err(InvalidNumber::BadCharacter(';'))
        );
        assert_eq!(
            normalize_dial_string("1+2"),
            Err(InvalidNumber::BadCharacter('+'))
        );
        assert_eq!(
            normalize_dial_string(&"1".repeat(MAX_DIAL_LENGTH + 1)),
            Err(InvalidNumber::TooLong)
        );
    }

    #[test]
    fn dtmf_keys() {
        for c in "0123456789*#ABCD".chars() {
            assert!(is_dtmf_digit(c), "{c}");
        }
        for c in "abcdE+ ;".chars() {
            assert!(!is_dtmf_digit(c), "{c}");
        }
    }
}
