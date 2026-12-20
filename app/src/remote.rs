//! Calls the phone's helper reports over call audio's connection, turned into
//! the Bluetooth hands-free events the call tracker already follows, for when
//! Bluetooth isn't connected.

use callaudio::{CallReport, CallSetupState};
use hfp::{CallDirection, CallInfo, CallSetup, CallStatus, HfpEvent};

/// The events that take the tracker from `previous` to `next`, in the order
/// a hands-free link sends them: a call that connects becomes active before
/// its set-up ends, so the tracker doesn't log it as missed.
pub fn hfp_events(previous: &CallReport, next: &CallReport) -> Vec<HfpEvent> {
    let mut events = Vec::new();
    if next.active && !previous.active {
        events.push(HfpEvent::CallActive { active: true });
    }
    if next.setup != previous.setup {
        events.push(HfpEvent::CallSetup { setup: hands_free_setup(next.setup) });
    }
    if !next.active && previous.active {
        events.push(HfpEvent::CallActive { active: false });
    }
    if next.held != previous.held {
        events.push(HfpEvent::CallHeld { state: i32::from(next.held) });
    }
    let started_ringing = next.setup == CallSetupState::Incoming && previous.setup != CallSetupState::Incoming;
    if let Some(number) = next.number.as_ref().filter(|_| started_ringing || next.number != previous.number) {
        events.push(number_event(next, number.clone()));
    }
    events
}

fn hands_free_setup(setup: CallSetupState) -> CallSetup {
    match setup {
        CallSetupState::None => CallSetup::None,
        CallSetupState::Incoming => CallSetup::Incoming,
        CallSetupState::Outgoing => CallSetup::Outgoing,
        CallSetupState::Alerting => CallSetup::Alerting,
    }
}

/// Who the call is with: the ringing caller, the one waiting, or else the
/// call in progress (a listed call only fills in a number not yet known).
fn number_event(report: &CallReport, number: String) -> HfpEvent {
    match (report.setup, report.active) {
        (CallSetupState::Incoming, false) => HfpEvent::IncomingCall { number },
        (CallSetupState::Incoming, true) => HfpEvent::CallWaiting { number },
        _ => HfpEvent::CurrentCall {
            call: CallInfo {
                index: 1,
                direction: CallDirection::Outgoing,
                status: CallStatus::Active,
                multiparty: false,
                number: Some(number),
                name: None,
            },
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calls::{CallOutcome, CallPhase, CallRecord, CallTracker};

    fn report(setup: CallSetupState, active: bool, number: Option<&str>) -> CallReport {
        CallReport { setup, active, held: 0, number: number.map(str::to_owned) }
    }

    /// Feeds reports to a tracker as the service does; returns finished calls.
    fn replay(tracker: &mut CallTracker, reports: &[CallReport]) -> Vec<CallRecord> {
        let mut previous = CallReport::default();
        let mut finished = Vec::new();
        for (step, next) in reports.iter().enumerate() {
            for event in hfp_events(&previous, next) {
                finished.extend(tracker.apply(&event, 1_000 * step as u64).finished);
            }
            previous = next.clone();
        }
        finished
    }

    const CALLER: &str = "+919812345678";

    #[test]
    fn an_answered_call() {
        let mut tracker = CallTracker::default();
        let ringing = report(CallSetupState::Incoming, false, Some(CALLER));
        assert!(replay(&mut tracker, std::slice::from_ref(&ringing)).is_empty());
        let call = tracker.call().unwrap();
        assert_eq!((call.phase, call.number.as_deref()), (CallPhase::Ringing, Some(CALLER)));

        let finished = replay(
            &mut tracker,
            &[ringing, report(CallSetupState::None, true, Some(CALLER)), CallReport::default()],
        );
        assert_eq!(finished.len(), 1);
        assert_eq!(finished[0].outcome, CallOutcome::Answered);
        assert_eq!(finished[0].direction, CallDirection::Incoming);
        assert_eq!(finished[0].number.as_deref(), Some(CALLER));
    }

    #[test]
    fn a_missed_call() {
        let mut tracker = CallTracker::default();
        let finished = replay(
            &mut tracker,
            &[report(CallSetupState::Incoming, false, Some(CALLER)), CallReport::default()],
        );
        assert_eq!(finished[0].outcome, CallOutcome::Missed);
    }

    #[test]
    fn a_call_declined_from_the_mac() {
        let mut tracker = CallTracker::default();
        let ringing = report(CallSetupState::Incoming, false, Some(CALLER));
        replay(&mut tracker, std::slice::from_ref(&ringing));
        tracker.declined_by_user();
        let mut finished = Vec::new();
        for event in hfp_events(&ringing, &CallReport::default()) {
            finished.extend(tracker.apply(&event, 5_000).finished);
        }
        assert_eq!(finished[0].outcome, CallOutcome::Declined);
    }

    #[test]
    fn an_outgoing_call_rings_then_connects() {
        let mut tracker = CallTracker::default();
        tracker.dialled(CALLER);
        let dialling = report(CallSetupState::Outgoing, false, None);
        replay(&mut tracker, std::slice::from_ref(&dialling));
        assert_eq!(tracker.call().unwrap().phase, CallPhase::Dialing);
        let alerting = report(CallSetupState::Alerting, false, Some(CALLER));
        replay(&mut tracker, &[dialling.clone(), alerting.clone()]);
        assert_eq!(tracker.call().unwrap().phase, CallPhase::Alerting);

        let finished = replay(
            &mut tracker,
            &[dialling, alerting, report(CallSetupState::None, true, Some(CALLER)), CallReport::default()],
        );
        assert_eq!(finished[0].outcome, CallOutcome::Answered);
        assert_eq!(finished[0].direction, CallDirection::Outgoing);
        assert_eq!(finished[0].number.as_deref(), Some(CALLER));
    }

    #[test]
    fn an_outgoing_call_nobody_answers() {
        let mut tracker = CallTracker::default();
        let finished = replay(
            &mut tracker,
            &[report(CallSetupState::Outgoing, false, None), report(CallSetupState::Alerting, false, None), CallReport::default()],
        );
        assert_eq!(finished[0].outcome, CallOutcome::Unanswered);
    }

    #[test]
    fn a_second_call_waits() {
        let mut tracker = CallTracker::default();
        let talking = report(CallSetupState::None, true, Some(CALLER));
        let waiting = report(CallSetupState::Incoming, true, Some("+917012345678"));
        replay(&mut tracker, &[talking, waiting]);
        let call = tracker.call().unwrap();
        assert_eq!(call.phase, CallPhase::Active);
        assert_eq!(tracker.waiting().unwrap().number.as_deref(), Some("+917012345678"));
    }

    #[test]
    fn holding_reaches_the_tracker() {
        let mut tracker = CallTracker::default();
        let talking = report(CallSetupState::None, true, None);
        let held = CallReport { held: 2, ..talking.clone() };
        replay(&mut tracker, &[talking, held]);
        assert!(tracker.call().unwrap().on_hold);
    }

    #[test]
    fn a_call_already_going_when_reports_start() {
        let mut tracker = CallTracker::default();
        replay(&mut tracker, &[report(CallSetupState::None, true, Some(CALLER))]);
        let call = tracker.call().unwrap();
        assert_eq!((call.phase, call.number.as_deref()), (CallPhase::Active, Some(CALLER)));
    }

    #[test]
    fn nothing_changes_nothing() {
        let same = report(CallSetupState::None, true, Some(CALLER));
        assert!(hfp_events(&same, &same).is_empty());
    }
}
