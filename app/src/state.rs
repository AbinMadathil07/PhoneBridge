//! What the window shows, sent as one snapshot whenever anything changes.

use hfp::{Indicators, PhoneInfo};
use serde::Serialize;

use crate::audio::CallAudioView;
use crate::calls::{Call, WaitingCall};
use crate::contacts::ContactsView;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LinkStatus {
    /// No paired phone to connect to.
    NoPhone,
    Disconnected,
    Connecting,
    Connected,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub phones: Vec<PhoneInfo>,
    pub phone_address: Option<String>,
    pub phone_name: Option<String>,
    pub link: LinkStatus,
    /// When the next automatic connection attempt happens (Unix ms).
    pub retry_at_ms: Option<u64>,
    pub indicators: Option<Indicators>,
    pub operator: Option<String>,
    pub own_number: Option<String>,
    pub call: Option<Call>,
    pub waiting: Option<WaitingCall>,
    pub audio_on_mac: bool,
    /// `Some(false)` once macOS has refused the Bluetooth call-audio link.
    pub audio_supported: Option<bool>,
    pub auto_connect: bool,
    /// Call audio over adb (cable, Wi-Fi, hotspot or Tailscale).
    pub call_audio: CallAudioView,
    /// The phone's contacts, for caller names.
    pub contacts: ContactsView,
    /// While Bluetooth isn't connected and calls go over call audio's
    /// connection instead: its route, such as "Tailscale (same network)".
    pub remote_calls: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LogLevel {
    Info,
    Warn,
    Error,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogLine {
    pub at_ms: u64,
    pub level: LogLevel,
    pub message: String,
}
