/// Extracts the operator name from a `+COPS: <mode>,<format>,"<name>"` reply.
pub fn parse_operator_name(result_code: &str) -> Option<String> {
    let rest = result_code.trim().strip_prefix("+COPS:")?;
    let name = first_quoted(rest)?.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

/// Extracts the caller from a call-waiting notice: `+CCWA: "<number>",<type>,...`.
pub fn parse_call_waiting(result_code: &str) -> Option<String> {
    let rest = result_code.trim().strip_prefix("+CCWA:")?;
    let number = clean_number(first_quoted(rest)?);
    (!number.is_empty()).then_some(number)
}

/// Removes the whitespace and stray quotes IOBluetooth leaves around numbers
/// it parsed out of `+CLIP`/`+CNUM` replies (seen as `919876543210"`).
pub fn clean_number(raw: &str) -> String {
    raw.trim().trim_matches('"').trim().to_owned()
}

/// Accepts a single printable AT command line such as `AT+COPS?`. Line breaks
/// are refused because they would let one call smuggle in several commands.
pub(crate) fn is_valid_at_command(command: &str) -> bool {
    command.len() <= 128
        && command.starts_with("AT")
        && command.chars().all(|c| c.is_ascii_graphic() || c == ' ')
}

fn first_quoted(text: &str) -> Option<&str> {
    let start = text.find('"')? + 1;
    let length = text[start..].find('"')?;
    Some(&text[start..start + length])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_operator_name() {
        assert_eq!(
            parse_operator_name("+COPS: 0,0,\"Jio 4G\"").as_deref(),
            Some("Jio 4G")
        );
        assert_eq!(
            parse_operator_name("+COPS: 0,0,\"airtel\",7").as_deref(),
            Some("airtel")
        );
    }

    #[test]
    fn ignores_other_result_codes() {
        assert_eq!(parse_operator_name("+COPS: 0"), None);
        assert_eq!(parse_operator_name("+COPS: 0,0,\"\""), None);
        assert_eq!(parse_operator_name("+BSIR: 1"), None);
    }

    #[test]
    fn parses_call_waiting() {
        assert_eq!(
            parse_call_waiting("+CCWA: \"+919876543210\",145,1").as_deref(),
            Some("+919876543210")
        );
        assert_eq!(parse_call_waiting("+CCWA: \"\",128,1"), None);
        assert_eq!(parse_call_waiting("+CLIP: \"123\",129"), None);
    }

    #[test]
    fn cleans_numbers() {
        assert_eq!(clean_number("919876543210\""), "919876543210");
        assert_eq!(clean_number(" \"+15551234567\" "), "+15551234567");
        assert_eq!(clean_number(""), "");
    }

    #[test]
    fn validates_at_commands() {
        assert!(is_valid_at_command("AT+COPS?"));
        assert!(is_valid_at_command("AT+COPS=3,0"));
        assert!(!is_valid_at_command("ATD123;\rATH"));
        assert!(!is_valid_at_command("+COPS?"));
        assert!(!is_valid_at_command(&format!("AT{}", "X".repeat(200))));
    }
}
