//! Owns the hands-free link to the phone: connects and reconnects, turns
//! Bluetooth events into call state, and carries out the window's commands.

use std::collections::VecDeque;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use hfp::{io_return_hex, CallSetup, HandsFree, HfpError, HfpEvent, PhoneInfo, IO_RETURN_UNSUPPORTED};
use objc2::MainThreadMarker;
use tauri::{AppHandle, Emitter, Manager, UserAttentionType};
use tauri_plugin_notification::NotificationExt;

use crate::audio::{self, AudioSettings, CallAudio};
use crate::calls::{CallOutcome, CallPhase, CallRecord, CallTracker};
use crate::main_thread;
use crate::state::{LinkStatus, LogLevel, LogLine, Snapshot};
use crate::store::{Settings, Store, MAX_HISTORY};
use crate::window::show_main_window;

/// bluetoothd accepts connections only once its "powered on" state has
/// reached this process, which takes a moment after the first IOBluetooth call.
const STARTUP_DELAY: Duration = Duration::from_secs(2);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
const FIRST_RETRY: Duration = Duration::from_secs(5);
const MAX_RETRY: Duration = Duration::from_secs(60);
/// Caller ID arrives just after the ring starts; wait for it before notifying.
const CALLER_ID_GRACE: Duration = Duration::from_millis(1500);
const MAX_LOG_LINES: usize = 400;

pub const STATE_EVENT: &str = "phone-state";
pub const LOG_EVENT: &str = "phone-log";
pub const HISTORY_EVENT: &str = "history-changed";

const NO_PHONE_MESSAGE: &str =
    "No paired phone. Pair your phone with this Mac in System Settings > Bluetooth.";

pub struct PhoneService {
    app: AppHandle,
    mtm: MainThreadMarker,
    store: Store,
    settings: Settings,
    history: Vec<CallRecord>,
    phones: Vec<PhoneInfo>,
    link: Option<HandsFree>,
    status: LinkStatus,
    /// Bumped for every connection attempt, so timers and callbacks that
    /// belong to an older link are ignored.
    attempt: u64,
    wants_link: bool,
    retry_delay: Duration,
    retry_at_ms: Option<u64>,
    operator: Option<String>,
    own_number: Option<String>,
    tracker: CallTracker,
    audio_on_mac: bool,
    audio_supported: Option<bool>,
    log: VecDeque<LogLine>,
    started: bool,
    call_audio: CallAudio,
    /// The call (by start time) call audio was last started for, so a call
    /// whose audio failed to start isn't retried on every Bluetooth update.
    call_audio_for: Option<u64>,
}

impl PhoneService {
    pub fn new(app: AppHandle, mtm: MainThreadMarker, store: Store) -> Self {
        let mut service = Self {
            app,
            mtm,
            store,
            settings: Settings::default(),
            history: Vec::new(),
            phones: Vec::new(),
            link: None,
            status: LinkStatus::Disconnected,
            attempt: 0,
            wants_link: false,
            retry_delay: FIRST_RETRY,
            retry_at_ms: None,
            operator: None,
            own_number: None,
            tracker: CallTracker::default(),
            audio_on_mac: false,
            audio_supported: None,
            log: VecDeque::new(),
            started: false,
            call_audio: CallAudio::default(),
            call_audio_for: None,
        };
        match service.store.load_settings() {
            Ok(settings) => service.settings = settings,
            Err(error) => service.report(
                LogLevel::Error,
                "settingsLoadFailed",
                format!("Couldn't read settings, using defaults: {error}"),
            ),
        }
        match service.store.load_history() {
            Ok(history) => service.history = history,
            Err(error) => service.report(
                LogLevel::Error,
                "historyLoadFailed",
                format!("Couldn't read the call history: {error}"),
            ),
        }
        service
    }

    /// Connects to the phone if the user wants that. Called once the window
    /// is up, because the first IOBluetooth call waits for the user to answer
    /// macOS's Bluetooth permission prompt; later calls do nothing.
    pub fn start(&mut self) {
        if self.started {
            return;
        }
        self.started = true;
        self.report(
            LogLevel::Info,
            "appStarted",
            format!("PhoneBridge {} started", env!("CARGO_PKG_VERSION")),
        );
        self.phones = hfp::paired_phones(self.mtm);
        if self.selected_phone().is_none() {
            self.status = LinkStatus::NoPhone;
            self.report(LogLevel::Warn, "noPairedPhone", NO_PHONE_MESSAGE.to_owned());
        } else if self.settings.auto_connect {
            self.wants_link = true;
            let attempt = self.attempt;
            main_thread::after(STARTUP_DELAY, move |service| {
                if service.attempt == attempt && service.wants_link {
                    service.begin_attempt();
                }
            });
        }
        self.emit_state();
    }

    pub fn snapshot(&self) -> Snapshot {
        let phone = self.selected_phone();
        Snapshot {
            phones: self.phones.clone(),
            phone_address: phone.map(|p| p.address.clone()),
            phone_name: phone.map(|p| p.name.clone()),
            link: self.status,
            retry_at_ms: self.retry_at_ms,
            indicators: self.connected_link().ok().map(|link| link.indicators()),
            operator: self.operator.clone(),
            own_number: self.own_number.clone(),
            call: self.tracker.call().cloned(),
            waiting: self.tracker.waiting().cloned(),
            audio_on_mac: self.audio_on_mac,
            audio_supported: self.audio_supported,
            auto_connect: self.settings.auto_connect,
            call_audio: self.call_audio.view(self.settings.call_audio),
        }
    }

    pub fn audio_settings(&self) -> AudioSettings {
        AudioSettings::from_settings(&self.settings)
    }

    pub fn connection_prefs(&self) -> callaudio::ConnectionPrefs {
        audio::connection_prefs(&self.settings)
    }

    pub fn save_audio_settings(&mut self, chosen: AudioSettings) -> Result<(), String> {
        let chosen = chosen.validated()?;
        let reconnect = self.call_audio.is_running() && chosen.differs_for_session(&self.settings);
        chosen.apply_to(&mut self.settings);
        self.save_settings()?;
        if !self.settings.call_audio {
            self.call_audio.stop();
        } else if reconnect {
            let follows_call = self.call_audio.follows_call();
            self.call_audio.stop();
            self.start_call_audio_session(follows_call)?;
        }
        self.emit_state();
        Ok(())
    }

    /// Keeps the address `set_up_wireless` found, for the Wi-Fi connection.
    pub fn remember_wifi_address(&mut self, address: Option<String>) -> Result<(), String> {
        self.settings.wifi_address = address;
        self.save_settings()
    }

    /// From the window. Started during a call, it ends with the call;
    /// otherwise it stays ready for every call until stopped.
    pub fn start_call_audio(&mut self) -> Result<(), String> {
        self.start_call_audio_session(self.tracker.call().is_some())
    }

    pub fn stop_call_audio(&mut self) {
        self.call_audio.stop();
        self.emit_state();
    }

    pub fn on_audio_event(&mut self, generation: u64, event: callaudio::SessionEvent) {
        let call_over = matches!(event, callaudio::SessionEvent::Ready { .. }) && self.tracker.call().is_none();
        if let Some(note) = self.call_audio.apply(generation, event) {
            let level = if note.problem { LogLevel::Warn } else { LogLevel::Info };
            self.report_about_phone(level, "callAudioEvent", note.message);
        }
        if call_over && self.call_audio.follows_call() {
            self.call_audio.stop();
        }
        self.emit_state();
    }

    fn start_call_audio_session(&mut self, follows_call: bool) -> Result<(), String> {
        let started = self.call_audio.start(&self.settings, follows_call, |generation, event| {
            main_thread::post(move |service| service.on_audio_event(generation, event));
        });
        self.emit_state();
        started
    }

    /// Starts call audio when the phone reports a call and stops it when the
    /// call is over.
    fn follow_call_for_audio(&mut self) {
        match self.tracker.call().map(|call| call.started_at_ms) {
            Some(call) if self.settings.call_audio && self.call_audio_for != Some(call) => {
                self.call_audio_for = Some(call);
                if !self.call_audio.is_running() {
                    if let Err(message) = self.start_call_audio_session(true) {
                        self.ui_log(LogLevel::Warn, message);
                    }
                }
            }
            None => {
                self.call_audio_for = None;
                if self.call_audio.follows_call() {
                    self.call_audio.stop();
                }
            }
            Some(_) => {}
        }
    }

    pub fn history(&self) -> Vec<CallRecord> {
        self.history.clone()
    }

    pub fn clear_history(&mut self) -> Result<(), String> {
        self.history.clear();
        self.store
            .save_history(&self.history)
            .map_err(|error| format!("Couldn't clear the call history: {error}"))?;
        self.emit(HISTORY_EVENT, ());
        Ok(())
    }

    pub fn log_lines(&self) -> Vec<LogLine> {
        self.log.iter().cloned().collect()
    }

    pub fn refresh_phones(&mut self) -> Vec<PhoneInfo> {
        self.phones = hfp::paired_phones(self.mtm);
        if self.status == LinkStatus::NoPhone && self.selected_phone().is_some() {
            self.status = LinkStatus::Disconnected;
        }
        self.emit_state();
        self.phones.clone()
    }

    pub fn select_phone(&mut self, address: &str) -> Result<(), String> {
        self.phones = hfp::paired_phones(self.mtm);
        let phone = self
            .phones
            .iter()
            .find(|p| p.address.eq_ignore_ascii_case(address))
            .ok_or("That phone isn't paired with this Mac.")?;
        self.settings.phone_address = Some(phone.address.clone());
        self.save_settings()?;
        self.drop_link();
        self.operator = None;
        self.own_number = None;
        self.connect()
    }

    pub fn set_auto_connect(&mut self, enabled: bool) -> Result<(), String> {
        self.settings.auto_connect = enabled;
        self.save_settings()?;
        self.emit_state();
        Ok(())
    }

    pub fn connect(&mut self) -> Result<(), String> {
        if self.selected_phone().is_none() {
            return Err(NO_PHONE_MESSAGE.to_owned());
        }
        self.wants_link = true;
        self.retry_delay = FIRST_RETRY;
        self.begin_attempt();
        Ok(())
    }

    pub fn disconnect(&mut self) {
        self.wants_link = false;
        self.drop_link();
        self.report(LogLevel::Info, "userDisconnected", "Disconnected from the phone".to_owned());
        self.emit_state();
    }

    pub fn dial(&mut self, number: &str) -> Result<String, String> {
        let dialled = self.connected_link()?.dial(number).map_err(|e| e.to_string())?;
        self.tracker.dialled(&dialled);
        self.ui_log(LogLevel::Info, format!("Dialling {dialled}"));
        Ok(dialled)
    }

    pub fn redial(&mut self) -> Result<(), String> {
        self.with_link(HandsFree::redial)
    }

    /// While macOS refuses call audio, answering keeps the audio on the phone
    /// instead of letting the phone try (and fail) to send it to the Mac.
    pub fn answer(&mut self) -> Result<(), String> {
        if self.audio_supported == Some(true) {
            self.with_link(HandsFree::answer)
        } else {
            self.with_link(HandsFree::answer_on_phone)
        }
    }

    pub fn decline(&mut self) -> Result<(), String> {
        self.tracker.declined_by_user();
        self.with_link(HandsFree::end_call)
    }

    pub fn hang_up(&mut self) -> Result<(), String> {
        self.with_link(HandsFree::end_call)
    }

    pub fn send_dtmf(&mut self, key: char) -> Result<(), String> {
        self.connected_link()?.send_dtmf(key).map_err(|e| e.to_string())
    }

    pub fn swap_calls(&mut self) -> Result<(), String> {
        self.with_link(HandsFree::swap_calls)
    }

    pub fn end_and_accept_waiting(&mut self) -> Result<(), String> {
        self.with_link(HandsFree::end_and_accept_waiting)
    }

    pub fn decline_waiting(&mut self) -> Result<(), String> {
        self.with_link(HandsFree::decline_waiting)
    }

    /// Asks for the call-audio link; the result shows up in the log.
    pub fn test_mac_audio(&mut self) -> Result<(), String> {
        self.with_link(HandsFree::connect_audio)?;
        self.ui_log(
            LogLevel::Info,
            "Asking for the call-audio link to the Mac…".to_owned(),
        );
        Ok(())
    }

    fn begin_attempt(&mut self) {
        self.attempt += 1;
        self.retry_at_ms = None;
        self.link = None;
        let attempt = self.attempt;
        let Some(address) = self.selected_phone().map(|p| p.address.clone()) else {
            self.status = LinkStatus::NoPhone;
            self.report(LogLevel::Warn, "noPairedPhone", NO_PHONE_MESSAGE.to_owned());
            self.emit_state();
            return;
        };
        let on_event = move |event: HfpEvent| {
            main_thread::post(move |service| service.on_event(attempt, event));
        };
        match HandsFree::new(self.mtm, &address, on_event) {
            Ok(link) => {
                link.connect();
                self.link = Some(link);
                self.status = LinkStatus::Connecting;
                self.report_about_phone(
                    LogLevel::Info,
                    "connectStarted",
                    format!("Connecting to {}…", self.phone_label()),
                );
                main_thread::after(CONNECT_TIMEOUT, move |service| {
                    service.connect_timed_out(attempt);
                });
            }
            Err(error) => {
                self.status = LinkStatus::Disconnected;
                self.report_about_phone(
                    LogLevel::Error,
                    "linkSetupFailed",
                    format!("Couldn't set up the Bluetooth link: {error}"),
                );
                self.schedule_retry();
            }
        }
        self.emit_state();
    }

    fn connect_timed_out(&mut self, attempt: u64) {
        if attempt != self.attempt || self.status != LinkStatus::Connecting {
            return;
        }
        let reason = "The phone didn't answer. Check that Bluetooth is on and the phone is nearby.";
        self.on_link_lost("connectTimedOut", reason.to_owned());
        self.emit_state();
    }

    fn on_event(&mut self, attempt: u64, event: HfpEvent) {
        if attempt != self.attempt {
            log::debug!("logName=staleHfpEvent");
            return;
        }
        log::debug!("logName=hfpEvent, kind={}", event_kind(&event));
        self.ui_log(event_level(&event), describe(&event));
        match &event {
            HfpEvent::Connected { status: 0 } => self.on_connected(),
            HfpEvent::Connected { status } => self.on_link_lost(
                "connectRefused",
                format!(
                    "The phone refused the hands-free connection ({})",
                    io_return_hex(*status)
                ),
            ),
            HfpEvent::Disconnected { .. } => {
                self.on_link_lost("linkLost", "The phone disconnected".to_owned());
            }
            HfpEvent::AudioOpened { status: 0 } => {
                self.audio_on_mac = true;
                self.audio_supported = Some(true);
            }
            HfpEvent::AudioOpened { status } => {
                self.audio_on_mac = false;
                if *status == IO_RETURN_UNSUPPORTED {
                    self.audio_supported = Some(false);
                }
            }
            HfpEvent::AudioClosed { .. } => self.audio_on_mac = false,
            HfpEvent::Operator { name } => self.operator = Some(name.clone()),
            HfpEvent::SubscriberNumber { number } if !number.is_empty() => {
                self.own_number = Some(number.clone());
            }
            HfpEvent::CallSetup { .. } | HfpEvent::CallActive { .. } | HfpEvent::CallHeld { .. } => {
                self.refresh_call_list();
            }
            _ => {}
        }
        let update = self.tracker.apply(&event, now_ms());
        self.follow_call_for_audio();
        if update.ringing {
            self.on_ringing();
        }
        if let Some(record) = update.finished {
            self.record_call(record);
        }
        self.emit_state();
    }

    fn on_connected(&mut self) {
        self.status = LinkStatus::Connected;
        self.retry_delay = FIRST_RETRY;
        self.retry_at_ms = None;
        self.report_about_phone(
            LogLevel::Info,
            "connected",
            format!("Connected to {}", self.phone_label()),
        );
        let failures: Vec<HfpError> = match &self.link {
            Some(link) => [
                link.request_operator_name(),
                link.request_subscriber_number(),
                link.request_call_list(),
            ]
            .into_iter()
            .filter_map(Result::err)
            .collect(),
            None => Vec::new(),
        };
        for failure in failures {
            self.report(
                LogLevel::Warn,
                "detailsRequestFailed",
                format!("Couldn't ask the phone for its details: {failure}"),
            );
        }
    }

    fn on_link_lost(&mut self, log_name: &str, reason: String) {
        self.drop_link();
        self.report(LogLevel::Warn, log_name, reason);
        self.schedule_retry();
    }

    fn drop_link(&mut self) {
        self.attempt += 1;
        self.retry_at_ms = None;
        self.link = None;
        self.status = if self.selected_phone().is_some() {
            LinkStatus::Disconnected
        } else {
            LinkStatus::NoPhone
        };
        self.audio_on_mac = false;
        if let Some(record) = self.tracker.reset(now_ms()) {
            self.record_call(record);
        }
    }

    fn schedule_retry(&mut self) {
        if !self.wants_link {
            return;
        }
        let delay = self.retry_delay;
        self.retry_delay = (delay * 2).min(MAX_RETRY);
        self.retry_at_ms = Some(now_ms() + delay.as_millis() as u64);
        let attempt = self.attempt;
        main_thread::after(delay, move |service| {
            if service.attempt == attempt && service.wants_link {
                service.begin_attempt();
            }
        });
    }

    fn refresh_call_list(&self) {
        if let Ok(link) = self.connected_link() {
            if let Err(error) = link.request_call_list() {
                log::warn!("logName=callListRequestFailed, error={error}");
            }
        }
    }

    fn on_ringing(&mut self) {
        show_main_window(&self.app);
        if let Some(window) = self.app.get_webview_window("main") {
            if let Err(error) = window.request_user_attention(Some(UserAttentionType::Critical)) {
                log::warn!("logName=userAttentionFailed, error={error}");
            }
        }
        let started_at_ms = self.tracker.call().map(|call| call.started_at_ms);
        main_thread::after(CALLER_ID_GRACE, move |service| {
            service.notify_ringing(started_at_ms);
        });
    }

    fn notify_ringing(&mut self, started_at_ms: Option<u64>) {
        let Some(call) = self.tracker.call() else {
            return;
        };
        if call.phase != CallPhase::Ringing || Some(call.started_at_ms) != started_at_ms {
            return;
        }
        let caller = caller_label(call.name.as_deref(), call.number.as_deref());
        self.notify("Incoming call", &caller);
    }

    fn record_call(&mut self, record: CallRecord) {
        if record.outcome == CallOutcome::Missed {
            let caller = caller_label(record.name.as_deref(), record.number.as_deref());
            self.notify("Missed call", &caller);
        }
        self.history.insert(0, record);
        self.history.truncate(MAX_HISTORY);
        if let Err(error) = self.store.save_history(&self.history) {
            self.report(
                LogLevel::Error,
                "historySaveFailed",
                format!("Couldn't save the call history: {error}"),
            );
        }
        self.emit(HISTORY_EVENT, ());
    }

    fn notify(&mut self, title: &str, body: &str) {
        let shown = self.app.notification().builder().title(title).body(body).show();
        if let Err(error) = shown {
            self.report(
                LogLevel::Warn,
                "notificationFailed",
                format!("Couldn't show a notification: {error}"),
            );
        }
    }

    fn with_link(&self, action: impl FnOnce(&HandsFree) -> Result<(), HfpError>) -> Result<(), String> {
        action(self.connected_link()?).map_err(|e| e.to_string())
    }

    fn connected_link(&self) -> Result<&HandsFree, String> {
        match (&self.link, self.status) {
            (Some(link), LinkStatus::Connected) => Ok(link),
            _ => Err("The phone isn't connected.".to_owned()),
        }
    }

    fn selected_phone(&self) -> Option<&PhoneInfo> {
        let saved = self.settings.phone_address.as_deref();
        saved
            .and_then(|address| self.phones.iter().find(|p| p.address.eq_ignore_ascii_case(address)))
            .or_else(|| self.phones.iter().find(|p| p.hands_free_gateway))
            .or_else(|| self.phones.first())
    }

    fn phone_label(&self) -> String {
        self.selected_phone()
            .map(|p| p.name.clone())
            .unwrap_or_else(|| "The phone".to_owned())
    }

    fn save_settings(&mut self) -> Result<(), String> {
        self.store.save_settings(&self.settings).map_err(|error| {
            let message = format!("Couldn't save settings: {error}");
            self.report(LogLevel::Error, "settingsSaveFailed", message.clone());
            message
        })
    }

    /// Writes to the app's log file and the window's log. Messages passed
    /// here must not contain phone numbers, names or addresses.
    fn report(&mut self, level: LogLevel, log_name: &str, message: String) {
        log::log!(file_level(level), "logName={log_name}, message={message:?}");
        self.ui_log(level, message);
    }

    /// For messages that name the phone or quote an address: the log file
    /// gets only the event, the window's log the whole message.
    fn report_about_phone(&mut self, level: LogLevel, log_name: &str, message: String) {
        log::log!(file_level(level), "logName={log_name}");
        self.ui_log(level, message);
    }

    /// Shows a line in the window's log only; it is kept in memory.
    fn ui_log(&mut self, level: LogLevel, message: String) {
        let line = LogLine {
            at_ms: now_ms(),
            level,
            message,
        };
        self.log.push_back(line.clone());
        if self.log.len() > MAX_LOG_LINES {
            self.log.pop_front();
        }
        self.emit(LOG_EVENT, line);
    }

    fn emit_state(&self) {
        self.emit(STATE_EVENT, self.snapshot());
    }

    fn emit<S: serde::Serialize + Clone>(&self, event: &str, payload: S) {
        if let Err(error) = self.app.emit(event, payload) {
            log::warn!("logName=uiEmitFailed, event={event}, error={error}");
        }
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0)
}

fn caller_label(name: Option<&str>, number: Option<&str>) -> String {
    name.or(number)
        .filter(|label| !label.is_empty())
        .unwrap_or("Unknown number")
        .to_owned()
}

fn file_level(level: LogLevel) -> log::Level {
    match level {
        LogLevel::Info => log::Level::Info,
        LogLevel::Warn => log::Level::Warn,
        LogLevel::Error => log::Level::Error,
    }
}

fn event_level(event: &HfpEvent) -> LogLevel {
    match event {
        HfpEvent::Connected { status } if *status != 0 => LogLevel::Error,
        HfpEvent::AudioOpened { status } if *status != 0 => LogLevel::Warn,
        HfpEvent::Disconnected { .. } => LogLevel::Warn,
        _ => LogLevel::Info,
    }
}

fn event_kind(event: &HfpEvent) -> &'static str {
    match event {
        HfpEvent::Connected { .. } => "connected",
        HfpEvent::Disconnected { .. } => "disconnected",
        HfpEvent::AudioOpened { .. } => "audioOpened",
        HfpEvent::AudioClosed { .. } => "audioClosed",
        HfpEvent::Service { .. } => "service",
        HfpEvent::CallActive { .. } => "callActive",
        HfpEvent::CallSetup { .. } => "callSetup",
        HfpEvent::CallHeld { .. } => "callHeld",
        HfpEvent::Signal { .. } => "signal",
        HfpEvent::Roaming { .. } => "roaming",
        HfpEvent::Battery { .. } => "battery",
        HfpEvent::IncomingCall { .. } => "incomingCall",
        HfpEvent::CallWaiting { .. } => "callWaiting",
        HfpEvent::Ring { .. } => "ring",
        HfpEvent::CurrentCall { .. } => "currentCall",
        HfpEvent::SubscriberNumber { .. } => "subscriberNumber",
        HfpEvent::Operator { .. } => "operator",
        HfpEvent::UnhandledResult { .. } => "unhandledResult",
    }
}

fn describe(event: &HfpEvent) -> String {
    let yes_no = |value: bool| if value { "yes" } else { "no" };
    match event {
        HfpEvent::Connected { status: 0 } => "Hands-free link is up".to_owned(),
        HfpEvent::Connected { status } => format!("Hands-free link failed ({})", io_return_hex(*status)),
        HfpEvent::Disconnected { status } => format!("Hands-free link closed ({})", io_return_hex(*status)),
        HfpEvent::AudioOpened { status: 0 } => "Call audio is on the Mac".to_owned(),
        HfpEvent::AudioOpened { status } if *status == IO_RETURN_UNSUPPORTED => {
            "macOS refused the call-audio link (kIOReturnUnsupported)".to_owned()
        }
        HfpEvent::AudioOpened { status } => format!("Call-audio link failed ({})", io_return_hex(*status)),
        HfpEvent::AudioClosed { .. } => "Call-audio link closed".to_owned(),
        HfpEvent::Service { available } => format!("Network service: {}", yes_no(*available)),
        HfpEvent::CallActive { active } => format!("Call in progress: {}", yes_no(*active)),
        HfpEvent::CallSetup { setup } => format!(
            "Call setup: {}",
            match setup {
                CallSetup::None => "none",
                CallSetup::Incoming => "incoming",
                CallSetup::Outgoing => "dialling",
                CallSetup::Alerting => "ringing at the other end",
            }
        ),
        HfpEvent::CallHeld { state } => format!("Held calls: {state}"),
        HfpEvent::Signal { bars } => format!("Signal: {bars}/5"),
        HfpEvent::Roaming { roaming } => format!("Roaming: {}", yes_no(*roaming)),
        HfpEvent::Battery { level } => format!("Phone battery: {level}/5"),
        HfpEvent::IncomingCall { number } => format!("Caller ID: {number}"),
        HfpEvent::CallWaiting { number } => format!("Call waiting from {number}"),
        HfpEvent::Ring { attempt } => format!("Ring {attempt}"),
        HfpEvent::CurrentCall { call } => format!(
            "Call #{}: {:?}, {:?}, {}",
            call.index,
            call.direction,
            call.status,
            call.number.as_deref().unwrap_or("no number")
        ),
        HfpEvent::SubscriberNumber { number } => format!("This phone's number: {number}"),
        HfpEvent::Operator { name } => format!("Carrier: {name}"),
        HfpEvent::UnhandledResult { code } => format!("Phone says: {code}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caller_label_prefers_name_then_number() {
        assert_eq!(caller_label(Some("Asha"), Some("+911")), "Asha");
        assert_eq!(caller_label(None, Some("+911")), "+911");
        assert_eq!(caller_label(Some(""), None), "Unknown number");
        assert_eq!(caller_label(None, None), "Unknown number");
    }

    #[test]
    fn describes_audio_refusal_plainly() {
        let text = describe(&HfpEvent::AudioOpened {
            status: IO_RETURN_UNSUPPORTED,
        });
        assert!(text.contains("refused"), "{text}");
        assert_eq!(
            event_level(&HfpEvent::AudioOpened {
                status: IO_RETURN_UNSUPPORTED
            }),
            LogLevel::Warn
        );
        assert_eq!(event_level(&HfpEvent::Signal { bars: 3 }), LogLevel::Info);
    }

    #[test]
    fn now_is_after_2025() {
        assert!(now_ms() > 1_735_689_600_000);
    }
}
