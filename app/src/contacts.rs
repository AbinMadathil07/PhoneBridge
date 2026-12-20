//! The phone's contacts, copied over Bluetooth so calls and Recents show who
//! is calling. They stay on this Mac, in the app's data folder.
//!
//! Each download runs in a helper process (this app started with
//! [`PULL_ARGUMENT`]): on macOS 26, when a process closes a second RFCOMM
//! channel to a phone, IOBluetooth closes the process's first one instead,
//! which here is the hands-free link that carries every call command.

use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use objc2::MainThreadMarker;
use phonebook::{Contact, Directory, PullError, PullResult};
use serde::{Deserialize, Serialize};

/// Reconnecting to the same phone within this time doesn't sync again.
const AUTO_SYNC_GAP: Duration = Duration::from_secs(30 * 60);
/// `phonebridge --pull-contacts ADDRESS` downloads and prints the contacts.
pub const PULL_ARGUMENT: &str = "--pull-contacts";
/// The helper gives up a little before the app does.
const HELPER_TIMEOUT: Duration = Duration::from_secs(110);

/// The helper process: prints the result as one line of JSON. Returns the exit code.
pub fn run_pull_helper(address: &str) -> i32 {
    let Some(mtm) = MainThreadMarker::new() else {
        eprintln!("The contacts helper has to run on the main thread.");
        return 2;
    };
    let result = phonebook::pull_blocking(mtm, address, HELPER_TIMEOUT);
    match serde_json::to_string(&result) {
        Ok(json) => {
            println!("{json}");
            0
        }
        Err(error) => {
            eprintln!("Couldn't write the contacts: {error}");
            1
        }
    }
}

/// What the helper printed; anything else means it stopped early.
fn parse_helper_output(output: &str) -> PullResult {
    serde_json::from_str(output.trim()).unwrap_or(Err(PullError::Interrupted))
}

/// A running helper. Dropping it ends the download.
struct PullProcess {
    child: Arc<Mutex<Child>>,
}

impl PullProcess {
    /// `on_done` runs on a background thread once the helper has finished.
    fn start(address: &str, on_done: impl FnOnce(PullResult) + Send + 'static) -> Result<Self, String> {
        let program = std::env::current_exe()
            .map_err(|error| format!("Couldn't start reading the contacts: {error}"))?;
        let mut child = Command::new(program)
            .args([PULL_ARGUMENT, address])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| format!("Couldn't start reading the contacts: {error}"))?;
        let stdout = child.stdout.take();
        let child = Arc::new(Mutex::new(child));
        let waiter = Arc::clone(&child);
        thread::Builder::new()
            .name("contacts-helper".into())
            .spawn(move || {
                let mut output = String::new();
                if let Some(mut stdout) = stdout {
                    if let Err(error) = stdout.read_to_string(&mut output) {
                        log::debug!("logName=contactsHelperReadFailed, error={error}");
                    }
                }
                // The helper has closed its output, so this returns at once.
                match waiter.lock() {
                    Ok(mut child) => {
                        if let Err(error) = child.wait() {
                            log::debug!("logName=contactsHelperWaitFailed, error={error}");
                        }
                    }
                    Err(_) => log::debug!("logName=contactsHelperLockPoisoned"),
                }
                on_done(parse_helper_output(&output));
            })
            .map_err(|error| format!("Couldn't start reading the contacts: {error}"))?;
        Ok(Self { child })
    }
}

impl Drop for PullProcess {
    fn drop(&mut self) {
        if let Ok(mut child) = self.child.lock() {
            if let Err(error) = child.kill() {
                log::debug!("logName=contactsHelperKillFailed, error={error}");
            }
        }
    }
}

/// What `contacts.json` holds.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SavedContacts {
    /// The phone they came from.
    pub phone_address: Option<String>,
    pub synced_at_ms: Option<u64>,
    pub contacts: Vec<Contact>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContactsView {
    pub enabled: bool,
    pub count: usize,
    pub synced_at_ms: Option<u64>,
    pub syncing: bool,
    pub problem: Option<String>,
}

/// How a sync ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Synced {
    Contacts(usize),
    Failed(PullError),
}

#[derive(Default)]
pub struct Contacts {
    directory: Directory,
    phone_address: Option<String>,
    synced_at_ms: Option<u64>,
    pull: Option<PullProcess>,
    /// The phone the running pull reads from.
    pulling_from: Option<String>,
    /// Bumped on every start and stop, so a late result from an old pull is ignored.
    generation: u64,
    problem: Option<String>,
}

impl Contacts {
    pub fn from_saved(saved: SavedContacts) -> Self {
        Self {
            directory: Directory::new(saved.contacts),
            phone_address: saved.phone_address,
            synced_at_ms: saved.synced_at_ms,
            ..Self::default()
        }
    }

    pub fn to_saved(&self) -> SavedContacts {
        SavedContacts {
            phone_address: self.phone_address.clone(),
            synced_at_ms: self.synced_at_ms,
            contacts: self.directory.contacts().to_vec(),
        }
    }

    pub fn view(&self, enabled: bool) -> ContactsView {
        ContactsView {
            enabled,
            count: self.directory.len(),
            synced_at_ms: self.synced_at_ms,
            syncing: self.pull.is_some(),
            problem: self.problem.clone(),
        }
    }

    pub fn name_for(&self, number: Option<&str>) -> Option<String> {
        self.directory.name_for(number?).map(str::to_owned)
    }

    /// Sorted by name.
    pub fn list(&self) -> Vec<Contact> {
        self.directory.contacts().to_vec()
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Whether connecting to the phone at `address` should sync: not when a
    /// sync is running or this phone synced a short while ago.
    pub fn due(&self, address: &str, now_ms: u64) -> bool {
        let same_phone = self
            .phone_address
            .as_deref()
            .is_some_and(|saved| saved.eq_ignore_ascii_case(address));
        let recent = self
            .synced_at_ms
            .is_some_and(|at| now_ms.saturating_sub(at) < AUTO_SYNC_GAP.as_millis() as u64);
        self.pull.is_none() && !(same_phone && recent)
    }

    /// `on_done` gets the generation the result belongs to; it runs on a
    /// background thread.
    pub fn start(
        &mut self,
        address: &str,
        on_done: impl FnOnce(u64, PullResult) + Send + 'static,
    ) -> Result<(), String> {
        if self.pull.is_some() {
            return Ok(());
        }
        self.generation += 1;
        let generation = self.generation;
        match PullProcess::start(address, move |result| on_done(generation, result)) {
            Ok(pull) => {
                self.pull = Some(pull);
                self.pulling_from = Some(address.to_owned());
                self.problem = None;
                Ok(())
            }
            Err(message) => {
                self.problem = Some(message.clone());
                Err(message)
            }
        }
    }

    pub fn finish(&mut self, generation: u64, result: PullResult, now_ms: u64) -> Option<Synced> {
        if generation != self.generation {
            return None;
        }
        self.pull = None;
        let source = self.pulling_from.take();
        match result {
            Ok(contacts) => {
                let count = contacts.len();
                self.directory = Directory::new(contacts);
                self.phone_address = source;
                self.synced_at_ms = Some(now_ms);
                self.problem = None;
                Some(Synced::Contacts(count))
            }
            Err(error) => {
                self.problem = Some(error.to_string());
                Some(Synced::Failed(error))
            }
        }
    }

    /// Gives up on the pull of `generation` if it is still running.
    pub fn time_out(&mut self, generation: u64, message: &str) -> bool {
        if generation != self.generation || self.pull.is_none() {
            return false;
        }
        self.cancel();
        self.problem = Some(message.to_owned());
        true
    }

    pub fn cancel(&mut self) {
        self.generation += 1;
        self.pull = None;
        self.pulling_from = None;
    }

    pub fn forget(&mut self) {
        self.cancel();
        *self = Self { generation: self.generation, ..Self::default() };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phonebook::ContactNumber;

    const PHONE: &str = "00-11-22-33-AA-BB";
    const NOW: u64 = 1_700_000_000_000;

    fn asha() -> Contact {
        Contact {
            name: "Asha Kumar".into(),
            numbers: vec![ContactNumber { number: "098123 45678".into(), label: None }],
        }
    }

    fn saved(synced_at_ms: u64) -> SavedContacts {
        SavedContacts {
            phone_address: Some(PHONE.into()),
            synced_at_ms: Some(synced_at_ms),
            contacts: vec![asha()],
        }
    }

    #[test]
    fn looks_up_saved_contacts() {
        let contacts = Contacts::from_saved(saved(NOW));
        assert_eq!(contacts.name_for(Some("+919812345678")).as_deref(), Some("Asha Kumar"));
        assert_eq!(contacts.name_for(Some("+917000000000")), None);
        assert_eq!(contacts.name_for(None), None);
        assert_eq!(contacts.to_saved(), saved(NOW));
        assert_eq!(contacts.list(), vec![asha()]);
        let view = contacts.view(true);
        assert_eq!((view.count, view.syncing, view.problem), (1, false, None));
    }

    #[test]
    fn syncs_again_only_when_due() {
        let contacts = Contacts::from_saved(saved(NOW));
        assert!(!contacts.due(PHONE, NOW + 60_000));
        assert!(!contacts.due(&PHONE.to_lowercase(), NOW));
        assert!(contacts.due("66-77-88-99-CC-DD", NOW));
        assert!(contacts.due(PHONE, NOW + AUTO_SYNC_GAP.as_millis() as u64));
        assert!(Contacts::default().due(PHONE, NOW));
    }

    #[test]
    fn keeps_results_of_the_current_pull_only() {
        let mut contacts = Contacts::default();
        assert_eq!(contacts.finish(contacts.generation() + 1, Ok(vec![asha()]), NOW), None);
        assert_eq!(contacts.finish(contacts.generation(), Ok(vec![asha()]), NOW), Some(Synced::Contacts(1)));
        assert_eq!(contacts.view(true).synced_at_ms, Some(NOW));

        let failed = contacts.finish(contacts.generation(), Err(PullError::Closed), NOW);
        assert_eq!(failed, Some(Synced::Failed(PullError::Closed)));
        assert_eq!(contacts.view(true).count, 1);
        assert_eq!(contacts.view(true).problem, Some(PullError::Closed.to_string()));
    }

    #[test]
    fn reads_what_the_helper_printed() {
        let printed = serde_json::to_string(&Ok::<_, PullError>(vec![asha()])).unwrap();
        assert_eq!(parse_helper_output(&format!("{printed}\n")), Ok(vec![asha()]));
        let refused = serde_json::to_string(&Err::<Vec<Contact>, _>(PullError::Refused(0xC3))).unwrap();
        assert_eq!(parse_helper_output(&refused), Err(PullError::Refused(0xC3)));
        assert_eq!(parse_helper_output(""), Err(PullError::Interrupted));
        assert_eq!(parse_helper_output("not json"), Err(PullError::Interrupted));
    }

    #[test]
    fn time_out_needs_a_running_pull() {
        let mut contacts = Contacts::default();
        assert!(!contacts.time_out(contacts.generation(), "too slow"));
    }

    #[test]
    fn forget_clears_everything() {
        let mut contacts = Contacts::from_saved(saved(NOW));
        let before = contacts.generation();
        contacts.forget();
        assert!(contacts.generation() > before);
        assert_eq!(contacts.to_saved(), SavedContacts::default());
        assert_eq!(contacts.name_for(Some("098123 45678")), None);
    }
}
