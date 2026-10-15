use serde::{Deserialize, Serialize};

/// The phone's `callsetup` indicator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CallSetup {
    None,
    Incoming,
    Outgoing,
    /// The other party's phone is ringing.
    Alerting,
}

impl CallSetup {
    pub fn from_indicator(value: i32) -> Self {
        match value {
            1 => Self::Incoming,
            2 => Self::Outgoing,
            3 => Self::Alerting,
            _ => Self::None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CallDirection {
    Outgoing,
    Incoming,
}

impl CallDirection {
    /// Maps the `+CLCC` direction field (0 outgoing, 1 incoming).
    pub fn from_clcc(value: i32) -> Self {
        if value == 1 {
            Self::Incoming
        } else {
            Self::Outgoing
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CallStatus {
    Active,
    Held,
    Dialing,
    Alerting,
    Incoming,
    Waiting,
    Unknown,
}

impl CallStatus {
    /// Maps the `+CLCC` status field.
    pub fn from_clcc(value: i32) -> Self {
        match value {
            0 => Self::Active,
            1 => Self::Held,
            2 => Self::Dialing,
            3 => Self::Alerting,
            4 => Self::Incoming,
            5 => Self::Waiting,
            _ => Self::Unknown,
        }
    }
}

/// One entry of the phone's current call list (`+CLCC`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CallInfo {
    pub index: i32,
    pub direction: CallDirection,
    pub status: CallStatus,
    pub multiparty: bool,
    pub number: Option<String>,
    pub name: Option<String>,
}

/// Everything the phone reports to the Mac over the hands-free link.
///
/// `status` fields are `IOReturn` codes: 0 means success.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum HfpEvent {
    Connected { status: i32 },
    Disconnected { status: i32 },
    AudioOpened { status: i32 },
    AudioClosed { status: i32 },
    Service { available: bool },
    CallActive { active: bool },
    CallSetup { setup: CallSetup },
    CallHeld { state: i32 },
    Signal { bars: i32 },
    Roaming { roaming: bool },
    Battery { level: i32 },
    IncomingCall { number: String },
    /// A second call is ringing while one is already in progress.
    CallWaiting { number: String },
    Ring { attempt: i32 },
    CurrentCall { call: CallInfo },
    SubscriberNumber { number: String },
    Operator { name: String },
    UnhandledResult { code: String },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn call_setup_maps_indicator_values() {
        assert_eq!(CallSetup::from_indicator(0), CallSetup::None);
        assert_eq!(CallSetup::from_indicator(1), CallSetup::Incoming);
        assert_eq!(CallSetup::from_indicator(2), CallSetup::Outgoing);
        assert_eq!(CallSetup::from_indicator(3), CallSetup::Alerting);
        assert_eq!(CallSetup::from_indicator(9), CallSetup::None);
    }

    #[test]
    fn clcc_fields_map_to_enums() {
        assert_eq!(CallDirection::from_clcc(0), CallDirection::Outgoing);
        assert_eq!(CallDirection::from_clcc(1), CallDirection::Incoming);
        assert_eq!(CallStatus::from_clcc(0), CallStatus::Active);
        assert_eq!(CallStatus::from_clcc(4), CallStatus::Incoming);
        assert_eq!(CallStatus::from_clcc(42), CallStatus::Unknown);
    }

    #[test]
    fn events_serialize_with_kind_tag() {
        let json = serde_json::to_value(HfpEvent::CallSetup {
            setup: CallSetup::Incoming,
        })
        .expect("serialize");
        assert_eq!(
            json,
            serde_json::json!({ "kind": "callSetup", "setup": "incoming" })
        );
    }
}
