//! The phone's calls as its helper reports them, and the commands it takes,
//! so calls can be followed and handled over this connection when Bluetooth
//! isn't connected. Reports use the same terms as Bluetooth hands-free.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CallSetupState {
    #[default]
    None,
    /// A call is ringing on the phone (or waiting, during another call).
    Incoming,
    /// An outgoing call is being dialled.
    Outgoing,
    /// An outgoing call is ringing at the other end.
    Alerting,
}

/// One report: what Bluetooth hands-free would call set-up, call and held.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CallReport {
    pub setup: CallSetupState,
    /// A call is in progress (active or held).
    pub active: bool,
    /// 1: a call is held and another active; 2: held with none active.
    pub held: u8,
    /// The other party, when the phone knows it.
    pub number: Option<String>,
}

/// Reads `setup=incoming active=0 held=0 number=+919812345678`; `None` if it isn't one.
pub fn parse_call_report(text: &str) -> Option<CallReport> {
    let mut report = CallReport::default();
    let mut has_setup = false;
    for field in text.split_whitespace() {
        let (key, value) = field.split_once('=')?;
        match key {
            "setup" => {
                report.setup = match value {
                    "none" => CallSetupState::None,
                    "incoming" => CallSetupState::Incoming,
                    "outgoing" => CallSetupState::Outgoing,
                    "alerting" => CallSetupState::Alerting,
                    _ => return None,
                };
                has_setup = true;
            }
            "active" => report.active = value == "1",
            "held" => report.held = value.parse().ok().filter(|held| *held <= 2)?,
            "number" if is_dialable(value) => report.number = Some(value.to_owned()),
            _ => {}
        }
    }
    has_setup.then_some(report)
}

/// Digits, `*`, `#` and a leading `+`, as the helper sends them.
fn is_dialable(number: &str) -> bool {
    !number.is_empty()
        && number.len() <= 32
        && number
            .char_indices()
            .all(|(i, c)| c.is_ascii_digit() || c == '*' || c == '#' || (c == '+' && i == 0))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PhoneCommand {
    /// Dial an already normalized number (digits, `*`, `#`, a leading `+`).
    Dial(String),
    Answer,
    /// Hang up, or decline a call that is ringing.
    End,
}

impl PhoneCommand {
    /// The COMMAND frame's text; `None` for a number the phone wouldn't take.
    pub(crate) fn text(&self) -> Option<String> {
        match self {
            Self::Dial(number) => is_dialable(number).then(|| format!("dial {number}")),
            Self::Answer => Some("answer".to_owned()),
            Self::End => Some("end".to_owned()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_reports() {
        assert_eq!(
            parse_call_report("setup=incoming active=0 held=0 number=+919812345678"),
            Some(CallReport {
                setup: CallSetupState::Incoming,
                active: false,
                held: 0,
                number: Some("+919812345678".into()),
            })
        );
        assert_eq!(parse_call_report("setup=none active=1 held=2"), Some(CallReport { active: true, held: 2, ..CallReport::default() }));
        assert_eq!(parse_call_report("setup=alerting active=0 held=0").unwrap().setup, CallSetupState::Alerting);
    }

    #[test]
    fn rejects_what_isnt_a_report() {
        assert_eq!(parse_call_report(""), None);
        assert_eq!(parse_call_report("active=1 held=0"), None, "set-up is required");
        assert_eq!(parse_call_report("setup=ringing active=0 held=0"), None);
        assert_eq!(parse_call_report("setup=none active=0 held=7"), None);
        assert_eq!(parse_call_report("garbage"), None);
    }

    #[test]
    fn ignores_numbers_it_couldnt_dial_back() {
        let report = parse_call_report("setup=incoming active=0 held=0 number=;reboot").unwrap();
        assert_eq!(report.number, None);
        let later_fields = parse_call_report("setup=none active=0 held=0 extra=1").unwrap();
        assert_eq!(later_fields, CallReport::default(), "unknown fields are fine");
    }

    #[test]
    fn writes_commands() {
        assert_eq!(PhoneCommand::Dial("+919812345678".into()).text().as_deref(), Some("dial +919812345678"));
        assert_eq!(PhoneCommand::Dial("*121#".into()).text().as_deref(), Some("dial *121#"));
        assert_eq!(PhoneCommand::Dial("98 12".into()).text(), None);
        assert_eq!(PhoneCommand::Dial("1; end".into()).text(), None);
        assert_eq!(PhoneCommand::Answer.text().as_deref(), Some("answer"));
        assert_eq!(PhoneCommand::End.text().as_deref(), Some("end"));
    }
}
