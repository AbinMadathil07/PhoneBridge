//! Runs call audio over adb (crates/callaudio): started for calls the phone
//! reports over Bluetooth, or by hand from the window.

use callaudio::{Adb, ConnectionMode, ConnectionPrefs, Session, SessionConfig, SessionEvent};
use serde::{Deserialize, Serialize};

use crate::store::Settings;

pub const ADB_MISSING: &str = "adb isn't installed on this Mac. Install Android's platform tools \
                               (brew install android-platform-tools), then try again.";
const MAX_DEVICE_ID: usize = 512;

/// The call-audio part of the settings, as the window edits it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioSettings {
    pub enabled: bool,
    pub connection_mode: ConnectionMode,
    pub custom_address: Option<String>,
    /// Found by wireless set-up; shown in the window but not edited there.
    #[serde(default)]
    pub wifi_address: Option<String>,
    pub microphone: Option<String>,
    pub speaker: Option<String>,
    pub mute_phone_mic: bool,
}

impl AudioSettings {
    pub fn from_settings(settings: &Settings) -> Self {
        Self {
            enabled: settings.call_audio,
            connection_mode: settings.connection_mode,
            custom_address: settings.custom_address.clone(),
            wifi_address: settings.wifi_address.clone(),
            microphone: settings.microphone.clone(),
            speaker: settings.speaker.clone(),
            mute_phone_mic: settings.mute_phone_mic,
        }
    }

    /// Checks what the window sent: a typed address must be a host and
    /// port, and an empty device id means the system default.
    pub fn validated(mut self) -> Result<Self, String> {
        self.custom_address = match self.custom_address.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(typed) => Some(callaudio::normalize_address(typed)?),
        };
        for id in [&mut self.microphone, &mut self.speaker] {
            if id.as_deref().is_some_and(str::is_empty) {
                *id = None;
            }
            if id.as_deref().is_some_and(|value| value.len() > MAX_DEVICE_ID) {
                return Err("That audio device isn't valid.".to_owned());
            }
        }
        Ok(self)
    }

    /// A running session reconnects to pick up these changes.
    pub fn differs_for_session(&self, settings: &Settings) -> bool {
        self.connection_mode != settings.connection_mode
            || self.custom_address != settings.custom_address
            || self.microphone != settings.microphone
            || self.speaker != settings.speaker
            || self.mute_phone_mic != settings.mute_phone_mic
    }

    pub fn apply_to(self, settings: &mut Settings) {
        settings.call_audio = self.enabled;
        settings.connection_mode = self.connection_mode;
        settings.custom_address = self.custom_address;
        settings.microphone = self.microphone;
        settings.speaker = self.speaker;
        settings.mute_phone_mic = self.mute_phone_mic;
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum AudioState {
    #[default]
    Off,
    Connecting {
        step: String,
    },
    /// Connected to the phone, waiting for the call's audio.
    Ready {
        via: String,
    },
    Live {
        via: String,
    },
    Failed {
        message: String,
    },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CallAudioView {
    pub enabled: bool,
    pub state: AudioState,
    pub warning: Option<String>,
}

pub fn locate_adb() -> Result<Adb, String> {
    Adb::locate(None).ok_or_else(|| ADB_MISSING.to_owned())
}

pub fn connection_prefs(settings: &Settings) -> ConnectionPrefs {
    ConnectionPrefs {
        mode: settings.connection_mode,
        wifi_address: settings.wifi_address.clone(),
        custom_address: settings.custom_address.clone(),
    }
}

/// A line for the window's log, and whether it is a problem.
pub struct Note {
    pub message: String,
    pub problem: bool,
}

#[derive(Default)]
pub struct CallAudio {
    session: Option<Session>,
    /// Bumped on every start and stop, so late events from an old session are ignored.
    generation: u64,
    state: AudioState,
    warning: Option<String>,
    started_by_call: bool,
}

impl CallAudio {
    pub fn view(&self, enabled: bool) -> CallAudioView {
        CallAudioView { enabled, state: self.state.clone(), warning: self.warning.clone() }
    }

    pub fn is_running(&self) -> bool {
        self.session.is_some()
    }

    /// Started because of a call (rather than by hand), so it ends with the call.
    pub fn follows_call(&self) -> bool {
        self.session.is_some() && self.started_by_call
    }

    /// `on_event` must hand the events to the main thread; each carries the
    /// generation it belongs to.
    pub fn start(
        &mut self,
        settings: &Settings,
        by_call: bool,
        on_event: impl Fn(u64, SessionEvent) + Send + Sync + 'static,
    ) -> Result<(), String> {
        if self.session.is_some() {
            return Ok(());
        }
        let adb = locate_adb().inspect_err(|message| {
            self.state = AudioState::Failed { message: message.clone() };
        })?;
        self.generation += 1;
        let generation = self.generation;
        self.state = AudioState::Connecting { step: "Starting call audio…".to_owned() };
        self.warning = None;
        self.started_by_call = by_call;
        let config = SessionConfig {
            adb,
            prefs: connection_prefs(settings),
            microphone: settings.microphone.clone(),
            speaker: settings.speaker.clone(),
            mute_phone_mic: settings.mute_phone_mic,
        };
        self.session = Some(Session::start(config, move |event| on_event(generation, event)));
        Ok(())
    }

    /// Stops without blocking: the phone helper can take a moment to exit.
    pub fn stop(&mut self) {
        self.generation += 1;
        self.state = AudioState::Off;
        self.warning = None;
        if let Some(session) = self.session.take() {
            let spawned = std::thread::Builder::new()
                .name("call-audio-stop".into())
                .spawn(move || session.stop());
            if let Err(error) = spawned {
                log::error!("logName=callAudioStopThreadFailed, error={error}");
            }
        }
    }

    pub fn apply(&mut self, generation: u64, event: SessionEvent) -> Option<Note> {
        if generation != self.generation {
            return None;
        }
        let note = |message: String, problem: bool| Some(Note { message, problem });
        match event {
            SessionEvent::Connecting { step } => {
                self.state = AudioState::Connecting { step: step.clone() };
                note(step, false)
            }
            SessionEvent::Ready { via } => {
                self.state = AudioState::Ready { via: via.label().to_owned() };
                note(format!("Call audio is ready over {}", via.label()), false)
            }
            SessionEvent::Live { via } => {
                self.state = AudioState::Live { via: via.label().to_owned() };
                note(format!("Call audio is on this Mac, over {}", via.label()), false)
            }
            SessionEvent::Warning { message } => {
                self.warning = Some(message.clone());
                note(message, true)
            }
            SessionEvent::Stopped { error } => {
                // The session thread has finished, so dropping it doesn't wait.
                self.session = None;
                match error {
                    Some(message) => {
                        self.state = AudioState::Failed { message: message.clone() };
                        note(message, true)
                    }
                    None => {
                        self.state = AudioState::Off;
                        note("Call audio stopped".to_owned(), false)
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use callaudio::Via;

    #[test]
    fn ignores_events_from_old_sessions() {
        let mut audio = CallAudio { generation: 3, ..CallAudio::default() };
        assert!(audio.apply(2, SessionEvent::Ready { via: Via::Usb }).is_none());
        assert_eq!(audio.state, AudioState::Off);
    }

    #[test]
    fn follows_session_events() {
        let mut audio = CallAudio { generation: 1, ..CallAudio::default() };
        audio.apply(1, SessionEvent::Ready { via: Via::Tailscale });
        assert_eq!(audio.state, AudioState::Ready { via: "Tailscale".into() });
        let live = audio.apply(1, SessionEvent::Live { via: Via::Tailscale }).unwrap();
        assert!(live.message.contains("Tailscale") && !live.problem);
        assert_eq!(audio.state, AudioState::Live { via: "Tailscale".into() });

        let warning = audio
            .apply(1, SessionEvent::Warning { message: "Speaker problem".into() })
            .unwrap();
        assert!(warning.problem);
        assert_eq!(audio.view(true).warning.as_deref(), Some("Speaker problem"));

        audio.apply(1, SessionEvent::Stopped { error: Some("No phone on USB".into()) });
        assert_eq!(audio.state, AudioState::Failed { message: "No phone on USB".into() });
        assert!(!audio.is_running());
    }

    fn chosen() -> AudioSettings {
        AudioSettings::from_settings(&Settings::default())
    }

    #[test]
    fn validates_typed_addresses_and_devices() {
        let typed = AudioSettings { custom_address: Some(" 100.101.102.103 ".into()), ..chosen() };
        assert_eq!(typed.validated().unwrap().custom_address.as_deref(), Some("100.101.102.103:5555"));
        let blank = AudioSettings { custom_address: Some("  ".into()), microphone: Some(String::new()), ..chosen() };
        let blank = blank.validated().unwrap();
        assert_eq!((blank.custom_address, blank.microphone), (None, None));
        assert!(AudioSettings { custom_address: Some("a b".into()), ..chosen() }.validated().is_err());
        assert!(AudioSettings { speaker: Some("x".repeat(600)), ..chosen() }.validated().is_err());
    }

    #[test]
    fn applying_keeps_the_saved_wifi_address() {
        let mut settings = Settings { wifi_address: Some("192.168.1.20:5555".into()), ..Settings::default() };
        let change = AudioSettings {
            enabled: false,
            connection_mode: ConnectionMode::Tailscale,
            wifi_address: None,
            ..chosen()
        };
        assert!(change.differs_for_session(&settings));
        change.apply_to(&mut settings);
        assert!(!settings.call_audio);
        assert_eq!(settings.connection_mode, ConnectionMode::Tailscale);
        assert_eq!(settings.wifi_address.as_deref(), Some("192.168.1.20:5555"));
        assert!(!AudioSettings::from_settings(&settings).differs_for_session(&settings));
    }

    #[test]
    fn connection_prefs_come_from_settings() {
        let settings = Settings {
            connection_mode: callaudio::ConnectionMode::Hotspot,
            wifi_address: Some("192.168.1.20:5555".into()),
            ..Settings::default()
        };
        let prefs = connection_prefs(&settings);
        assert_eq!(prefs.mode, callaudio::ConnectionMode::Hotspot);
        assert_eq!(prefs.wifi_address.as_deref(), Some("192.168.1.20:5555"));
    }
}
