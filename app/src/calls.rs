//! Turns the phone's indicator updates into calls that ring, get answered
//! and end, and produces a call-history record for each finished call.

use hfp::{CallDirection, CallInfo, CallSetup, CallStatus, HfpEvent};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CallPhase {
    /// Incoming call ringing on the phone.
    Ringing,
    /// Outgoing call being set up.
    Dialing,
    /// Outgoing call; the other phone is ringing.
    Alerting,
    Active,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Call {
    pub direction: CallDirection,
    pub number: Option<String>,
    pub name: Option<String>,
    pub phase: CallPhase,
    pub on_hold: bool,
    pub started_at_ms: u64,
    pub answered_at_ms: Option<u64>,
    /// The call was already going when the link came up, so its direction
    /// is a guess until the phone's call list confirms it.
    #[serde(skip)]
    direction_guessed: bool,
}

impl Call {
    fn new(direction: CallDirection, phase: CallPhase, number: Option<String>, now_ms: u64) -> Self {
        Self {
            direction,
            number,
            name: None,
            phase,
            on_hold: false,
            started_at_ms: now_ms,
            answered_at_ms: None,
            direction_guessed: false,
        }
    }
}

/// A second call ringing while one is already in progress.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WaitingCall {
    pub number: Option<String>,
    /// Filled in from the phone's contacts when the window is told about it.
    pub name: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CallOutcome {
    Answered,
    Missed,
    Declined,
    /// Outgoing call that ended before the other side picked up.
    Unanswered,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CallRecord {
    pub number: Option<String>,
    pub name: Option<String>,
    pub direction: CallDirection,
    pub outcome: CallOutcome,
    pub started_at_ms: u64,
    pub duration_secs: u64,
}

/// What an event changed, for the parts of the app that react to calls.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Update {
    /// A new incoming call started ringing.
    pub ringing: bool,
    pub finished: Option<CallRecord>,
}

#[derive(Debug)]
pub struct CallTracker {
    setup: CallSetup,
    active: bool,
    call: Option<Call>,
    waiting: Option<WaitingCall>,
    declined: bool,
    dialled: Option<String>,
}

impl Default for CallTracker {
    fn default() -> Self {
        Self {
            setup: CallSetup::None,
            active: false,
            call: None,
            waiting: None,
            declined: false,
            dialled: None,
        }
    }
}

impl CallTracker {
    pub fn call(&self) -> Option<&Call> {
        self.call.as_ref()
    }

    pub fn waiting(&self) -> Option<&WaitingCall> {
        self.waiting.as_ref()
    }

    /// Remembers the number the user dialled so the outgoing call shows it.
    pub fn dialled(&mut self, number: &str) {
        self.dialled = Some(number.to_owned());
    }

    /// Logs the ringing call as declined rather than missed.
    pub fn declined_by_user(&mut self) {
        if self.is_ringing() {
            self.declined = true;
        }
    }

    pub fn apply(&mut self, event: &HfpEvent, now_ms: u64) -> Update {
        let mut update = Update::default();
        match event {
            HfpEvent::CallSetup { setup } => {
                self.setup = *setup;
                self.on_setup(now_ms, &mut update);
            }
            HfpEvent::CallActive { active } => {
                self.active = *active;
                self.on_active(now_ms, &mut update);
            }
            HfpEvent::CallHeld { state } => {
                if let Some(call) = &mut self.call {
                    // 2: calls are held and none is active.
                    call.on_hold = *state == 2;
                }
            }
            HfpEvent::IncomingCall { number } => {
                if let Some(call) = self.call.as_mut().filter(|c| c.phase == CallPhase::Ringing) {
                    if !number.is_empty() {
                        call.number = Some(number.clone());
                    }
                }
            }
            HfpEvent::CallWaiting { number } => {
                if self.call.as_ref().is_some_and(|c| c.phase == CallPhase::Active) {
                    self.waiting = Some(WaitingCall {
                        number: Some(number.clone()).filter(|n| !n.is_empty()),
                        name: None,
                    });
                }
            }
            HfpEvent::CurrentCall { call } => self.merge_listed(call),
            HfpEvent::Disconnected { .. } => update.finished = self.reset(now_ms),
            _ => {}
        }
        update
    }

    /// Forgets everything, e.g. because the link to the phone dropped, and
    /// returns the record of the call that was in progress.
    pub fn reset(&mut self, now_ms: u64) -> Option<CallRecord> {
        self.setup = CallSetup::None;
        self.active = false;
        self.waiting = None;
        self.dialled = None;
        self.finish(now_ms)
    }

    fn is_ringing(&self) -> bool {
        self.call.as_ref().is_some_and(|c| c.phase == CallPhase::Ringing)
    }

    fn on_setup(&mut self, now_ms: u64, update: &mut Update) {
        match self.setup {
            CallSetup::Incoming => match &self.call {
                Some(call) if call.phase == CallPhase::Active => {
                    self.waiting.get_or_insert(WaitingCall { number: None, name: None });
                }
                Some(_) => {}
                None => {
                    self.call = Some(Call::new(CallDirection::Incoming, CallPhase::Ringing, None, now_ms));
                    update.ringing = true;
                }
            },
            CallSetup::Outgoing | CallSetup::Alerting => {
                let phase = if self.setup == CallSetup::Outgoing {
                    CallPhase::Dialing
                } else {
                    CallPhase::Alerting
                };
                match &mut self.call {
                    Some(call) if call.direction == CallDirection::Outgoing && call.phase != CallPhase::Active => {
                        call.phase = phase;
                    }
                    // A second outgoing call while one is in progress; the
                    // phone's own screen handles conference calls.
                    Some(_) => {}
                    None => {
                        let number = self.dialled.take();
                        self.call = Some(Call::new(CallDirection::Outgoing, phase, number, now_ms));
                    }
                }
            }
            CallSetup::None => {
                self.waiting = None;
                let unanswered = self.call.as_ref().is_some_and(|c| c.phase != CallPhase::Active);
                if !self.active && unanswered {
                    update.finished = self.finish(now_ms);
                }
            }
        }
    }

    fn on_active(&mut self, now_ms: u64, update: &mut Update) {
        if self.active {
            match &mut self.call {
                Some(call) if call.phase != CallPhase::Active => {
                    call.phase = CallPhase::Active;
                    call.answered_at_ms = Some(now_ms);
                }
                Some(_) => {}
                None => {
                    let mut call = Call::new(CallDirection::Outgoing, CallPhase::Active, None, now_ms);
                    call.answered_at_ms = Some(now_ms);
                    call.direction_guessed = true;
                    self.call = Some(call);
                }
            }
        } else if self.call.is_some() {
            update.finished = self.finish(now_ms);
            if self.setup == CallSetup::Incoming {
                // The waiting call keeps ringing after the first one ended.
                let number = self.waiting.take().and_then(|w| w.number);
                self.call = Some(Call::new(CallDirection::Incoming, CallPhase::Ringing, number, now_ms));
                update.ringing = true;
            }
        }
    }

    fn merge_listed(&mut self, listed: &CallInfo) {
        if listed.status == CallStatus::Waiting {
            if let Some(waiting) = self.waiting.as_mut().filter(|w| w.number.is_none()) {
                waiting.number = listed.number.clone();
            }
            return;
        }
        let Some(call) = &mut self.call else {
            return;
        };
        if call.number.is_none() {
            call.number = listed.number.clone();
        }
        if call.name.is_none() {
            call.name = listed.name.clone();
        }
        if call.direction_guessed {
            call.direction = listed.direction;
            call.direction_guessed = false;
        }
    }

    fn finish(&mut self, now_ms: u64) -> Option<CallRecord> {
        let call = self.call.take()?;
        let declined = std::mem::take(&mut self.declined);
        let outcome = match (call.answered_at_ms, call.direction) {
            (Some(_), _) => CallOutcome::Answered,
            (None, CallDirection::Incoming) if declined => CallOutcome::Declined,
            (None, CallDirection::Incoming) => CallOutcome::Missed,
            (None, CallDirection::Outgoing) => CallOutcome::Unanswered,
        };
        let duration_secs = call
            .answered_at_ms
            .map(|answered| now_ms.saturating_sub(answered) / 1000)
            .unwrap_or(0);
        Some(CallRecord {
            number: call.number,
            name: call.name,
            direction: call.direction,
            outcome,
            started_at_ms: call.started_at_ms,
            duration_secs,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(setup: CallSetup) -> HfpEvent {
        HfpEvent::CallSetup { setup }
    }

    fn active(active: bool) -> HfpEvent {
        HfpEvent::CallActive { active }
    }

    #[test]
    fn incoming_call_answered_and_hung_up() {
        let mut tracker = CallTracker::default();
        assert!(tracker.apply(&setup(CallSetup::Incoming), 1_000).ringing);
        tracker.apply(&HfpEvent::IncomingCall { number: "+911234567890".into() }, 1_500);
        assert_eq!(tracker.call().unwrap().number.as_deref(), Some("+911234567890"));

        tracker.apply(&active(true), 5_000);
        assert_eq!(tracker.apply(&setup(CallSetup::None), 5_010), Update::default());
        assert_eq!(tracker.call().unwrap().phase, CallPhase::Active);

        let record = tracker.apply(&active(false), 70_000).finished.unwrap();
        assert_eq!(record.outcome, CallOutcome::Answered);
        assert_eq!(record.direction, CallDirection::Incoming);
        assert_eq!(record.duration_secs, 65);
        assert_eq!(record.started_at_ms, 1_000);
        assert!(tracker.call().is_none());
    }

    #[test]
    fn incoming_call_missed_or_declined() {
        let mut tracker = CallTracker::default();
        tracker.apply(&setup(CallSetup::Incoming), 0);
        let missed = tracker.apply(&setup(CallSetup::None), 9_000).finished.unwrap();
        assert_eq!(missed.outcome, CallOutcome::Missed);
        assert_eq!(missed.duration_secs, 0);

        tracker.apply(&setup(CallSetup::Incoming), 10_000);
        tracker.declined_by_user();
        let declined = tracker.apply(&setup(CallSetup::None), 11_000).finished.unwrap();
        assert_eq!(declined.outcome, CallOutcome::Declined);
    }

    #[test]
    fn outgoing_call_unanswered_then_answered() {
        let mut tracker = CallTracker::default();
        tracker.dialled("12345");
        tracker.apply(&setup(CallSetup::Outgoing), 0);
        assert_eq!(tracker.call().unwrap().phase, CallPhase::Dialing);
        assert_eq!(tracker.call().unwrap().number.as_deref(), Some("12345"));
        tracker.apply(&setup(CallSetup::Alerting), 1_000);
        assert_eq!(tracker.call().unwrap().phase, CallPhase::Alerting);
        let record = tracker.apply(&setup(CallSetup::None), 20_000).finished.unwrap();
        assert_eq!(record.outcome, CallOutcome::Unanswered);

        tracker.dialled("67890");
        tracker.apply(&setup(CallSetup::Outgoing), 30_000);
        tracker.apply(&setup(CallSetup::Alerting), 31_000);
        tracker.apply(&active(true), 35_000);
        tracker.apply(&setup(CallSetup::None), 35_001);
        let record = tracker.apply(&active(false), 95_000).finished.unwrap();
        assert_eq!(record.outcome, CallOutcome::Answered);
        assert_eq!(record.number.as_deref(), Some("67890"));
        assert_eq!(record.duration_secs, 60);
    }

    #[test]
    fn waiting_call_is_shown_and_cleared() {
        let mut tracker = CallTracker::default();
        tracker.apply(&setup(CallSetup::Incoming), 0);
        tracker.apply(&active(true), 1_000);
        tracker.apply(&setup(CallSetup::None), 1_001);

        assert!(!tracker.apply(&setup(CallSetup::Incoming), 5_000).ringing);
        tracker.apply(&HfpEvent::CallWaiting { number: "999".into() }, 5_100);
        assert_eq!(tracker.waiting().unwrap().number.as_deref(), Some("999"));

        tracker.apply(&setup(CallSetup::None), 9_000);
        assert!(tracker.waiting().is_none());
        assert_eq!(tracker.call().unwrap().phase, CallPhase::Active);
    }

    #[test]
    fn waiting_call_rings_on_after_first_call_ends() {
        let mut tracker = CallTracker::default();
        tracker.apply(&active(true), 0);
        tracker.apply(&setup(CallSetup::Incoming), 1_000);
        tracker.apply(&HfpEvent::CallWaiting { number: "555".into() }, 1_100);

        let update = tracker.apply(&active(false), 2_000);
        assert_eq!(update.finished.unwrap().outcome, CallOutcome::Answered);
        assert!(update.ringing);
        let call = tracker.call().unwrap();
        assert_eq!(call.phase, CallPhase::Ringing);
        assert_eq!(call.number.as_deref(), Some("555"));
    }

    #[test]
    fn call_in_progress_when_linking_up_gets_details_from_call_list() {
        let mut tracker = CallTracker::default();
        tracker.apply(&active(true), 0);
        tracker.apply(
            &HfpEvent::CurrentCall {
                call: CallInfo {
                    index: 1,
                    direction: CallDirection::Incoming,
                    status: CallStatus::Active,
                    multiparty: false,
                    number: Some("+4412345".into()),
                    name: None,
                },
            },
            10,
        );
        let call = tracker.call().unwrap();
        assert_eq!(call.direction, CallDirection::Incoming);
        assert_eq!(call.number.as_deref(), Some("+4412345"));
    }

    #[test]
    fn link_loss_finishes_the_call() {
        let mut tracker = CallTracker::default();
        tracker.apply(&setup(CallSetup::Incoming), 0);
        tracker.apply(&active(true), 1_000);
        let record = tracker
            .apply(&HfpEvent::Disconnected { status: 0 }, 31_000)
            .finished
            .unwrap();
        assert_eq!(record.outcome, CallOutcome::Answered);
        assert_eq!(record.duration_secs, 30);
        assert!(tracker.call().is_none());
    }
}
