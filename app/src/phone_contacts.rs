//! Adding a contact on the phone. Bluetooth only reads contacts, so this goes
//! over adb: it opens the phone's own New Contact screen with the name and
//! number filled in, for the user to save there, then watches for the
//! contact to appear so the copy on this Mac can be refreshed.

use std::thread;
use std::time::{Duration, Instant};

use callaudio::{shell_quote, Adb};
use serde::Deserialize;

const MAX_NAME_CHARS: usize = 100;
const MAX_NUMBER_CHARS: usize = 40;
const NUMBER_PUNCTUATION: &str = "+*#()-. ";
/// How often, and how long, to look for the saved contact.
const WATCH_EVERY: Duration = Duration::from_secs(3);
const WATCH_FOR: Duration = Duration::from_secs(180);
/// `ContactsContract.CommonDataKinds.Phone.TYPE_MOBILE`.
const PHONE_TYPE_MOBILE: u8 = 2;
const EDITOR_FAILED: &str = "The phone couldn't open New Contact. Unlock it and try again.";

/// A contact to add, as typed in the window.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct NewContact {
    pub name: String,
    pub number: String,
}

impl NewContact {
    /// The name may be empty, to type on the phone; the number needs digits
    /// and only the characters phone numbers use.
    pub fn validated(self) -> Result<Self, String> {
        let words: Vec<&str> = self
            .name
            .split(|c: char| c.is_whitespace() || c.is_control())
            .filter(|word| !word.is_empty())
            .collect();
        let name = words.join(" ");
        let number = self.number.trim().to_owned();
        if name.chars().count() > MAX_NAME_CHARS {
            return Err(format!("Names can be up to {MAX_NAME_CHARS} characters."));
        }
        let dialable = number.chars().all(|c| c.is_ascii_digit() || NUMBER_PUNCTUATION.contains(c));
        let has_digits = number.chars().any(|c| c.is_ascii_digit());
        if !dialable || !has_digits || number.chars().count() > MAX_NUMBER_CHARS {
            return Err("Enter a phone number, like +91 98123 45678.".to_owned());
        }
        Ok(Self { name, number })
    }
}

/// Wakes the phone and opens New Contact with the details filled in.
pub fn editor_command(contact: &NewContact) -> String {
    let mut command = format!(
        "input keyevent KEYCODE_WAKEUP; am start -a android.intent.action.INSERT \
         -t vnd.android.cursor.dir/contact -e phone {} --ei phone_type {PHONE_TYPE_MOBILE}",
        shell_quote(&contact.number)
    );
    if !contact.name.is_empty() {
        command.push_str(" -e name ");
        command.push_str(&shell_quote(&contact.name));
    }
    command
}

/// Asks the phone's contacts which name a number has.
pub fn lookup_command(number: &str) -> String {
    let encoded: String = number
        .chars()
        .filter_map(|c| match c {
            '0'..='9' => Some(c.to_string()),
            '+' => Some("%2B".to_owned()),
            '*' => Some("%2A".to_owned()),
            '#' => Some("%23".to_owned()),
            _ => None,
        })
        .collect();
    let uri = format!("content://com.android.contacts/phone_lookup/{encoded}");
    format!("content query --uri {} --projection display_name", shell_quote(&uri))
}

/// The first name in `content query` output (`Row: 0 display_name=Asha`).
pub fn parse_lookup(output: &str) -> Option<String> {
    output
        .lines()
        .find_map(|line| {
            let row = line.trim().strip_prefix("Row: ")?;
            row.split_once("display_name=").map(|(_, name)| name.trim().to_owned())
        })
        .filter(|name| !name.is_empty() && name != "NULL")
}

/// Opens New Contact on the phone. Returns the name the number already has
/// there, if any, so the watcher can tell when the new one is saved.
pub fn open_editor(adb: &Adb, serial: &str, contact: &NewContact) -> Result<Option<String>, String> {
    let before = match adb.shell(serial, &lookup_command(&contact.number)) {
        Ok(output) => parse_lookup(&output),
        Err(error) => {
            log::debug!("logName=newContactLookupFailed, error={error}");
            None
        }
    };
    match adb.shell(serial, &editor_command(contact)) {
        Ok(output) if !output.lines().any(|line| line.trim_start().starts_with("Error")) => Ok(before),
        Ok(_) => Err(EDITOR_FAILED.to_owned()),
        Err(error) => {
            log::debug!("logName=newContactEditorFailed, error={error}");
            Err(EDITOR_FAILED.to_owned())
        }
    }
}

/// Watches, on its own thread, for `number` to get a new name on the phone
/// and then calls `on_saved`, once. Gives up after a few minutes, which is
/// what happens when the user cancels on the phone.
pub fn watch_for_contact(
    adb: Adb,
    serial: String,
    number: String,
    before: Option<String>,
    on_saved: impl FnOnce() + Send + 'static,
) {
    let spawned = thread::Builder::new().name("new-contact-watch".into()).spawn(move || {
        let deadline = Instant::now() + WATCH_FOR;
        while Instant::now() < deadline {
            match adb.shell(&serial, &lookup_command(&number)) {
                Ok(output) => {
                    let now = parse_lookup(&output);
                    if now.is_some() && now != before {
                        on_saved();
                        return;
                    }
                }
                Err(error) => log::debug!("logName=newContactWatchFailed, error={error}"),
            }
            thread::sleep(WATCH_EVERY);
        }
        log::debug!("logName=newContactWatchEnded");
    });
    if let Err(error) = spawned {
        log::warn!("logName=newContactWatchNotStarted, error={error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;
    use std::sync::mpsc;

    fn contact(name: &str, number: &str) -> NewContact {
        NewContact { name: name.to_owned(), number: number.to_owned() }
    }

    /// An `adb` that answers lookups with `lookup` and anything else with `other`.
    fn fake_adb(label: &str, lookup: &str, other: &str) -> (Adb, PathBuf) {
        let dir = std::env::temp_dir().join(format!("phonebridge-fake-adb-{label}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("adb");
        let script = format!(
            "#!/bin/sh\ncase \"$4\" in *phone_lookup*) echo '{lookup}';; *) echo '{other}';; esac\n"
        );
        fs::write(&path, script).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        (Adb::locate(Some(&path)).unwrap(), dir)
    }

    #[test]
    fn validates_what_was_typed() {
        let typed = contact("  Asha\tKumar \n", " +91 98123-45678 ").validated().unwrap();
        assert_eq!(typed, contact("Asha Kumar", "+91 98123-45678"));
        assert_eq!(contact("", "121").validated().unwrap().name, "");
        assert!(contact("Asha", "").validated().is_err());
        assert!(contact("Asha", "call me").validated().is_err());
        assert!(contact("Asha", "+-()").validated().is_err());
        assert!(contact("Asha", &"9".repeat(41)).validated().is_err());
        assert!(contact(&"a".repeat(101), "121").validated().is_err());
    }

    #[test]
    fn editor_command_quotes_the_details() {
        let command = editor_command(&contact("D'Souza; reboot", "+91 98123 45678"));
        assert!(command.starts_with("input keyevent KEYCODE_WAKEUP; am start -a android.intent.action.INSERT"));
        assert!(command.contains("-e phone '+91 98123 45678' --ei phone_type 2"));
        assert!(command.ends_with(r"-e name 'D'\''Souza; reboot'"));
        assert!(!editor_command(&contact("", "121")).contains("-e name"));
    }

    #[test]
    fn lookup_command_encodes_the_number() {
        assert_eq!(
            lookup_command("+91 98123-45678"),
            "content query --uri 'content://com.android.contacts/phone_lookup/%2B919812345678' --projection display_name"
        );
        assert!(lookup_command("*121#").contains("phone_lookup/%2A121%23'"));
    }

    #[test]
    fn reads_lookup_answers() {
        assert_eq!(parse_lookup("Row: 0 display_name=Asha Kumar\n").as_deref(), Some("Asha Kumar"));
        assert_eq!(parse_lookup("Row: 0 display_name=Asha\nRow: 1 display_name=Ravi\n").as_deref(), Some("Asha"));
        assert_eq!(parse_lookup("No result found.\n"), None);
        assert_eq!(parse_lookup("Row: 0 display_name=NULL\n"), None);
    }

    #[test]
    fn opens_the_editor_through_adb() {
        let (adb, dir) = fake_adb("open", "Row: 0 display_name=Old Name", "Starting: Intent { act=android.intent.action.INSERT (has extras) }");
        let before = open_editor(&adb, "serial", &contact("Asha", "+919812345678")).unwrap();
        assert_eq!(before.as_deref(), Some("Old Name"));
        fs::remove_dir_all(dir).unwrap();

        let (adb, dir) = fake_adb("refused", "No result found.", "Error: Activity not started, unable to resolve Intent");
        assert_eq!(open_editor(&adb, "serial", &contact("Asha", "121")).unwrap_err(), EDITOR_FAILED);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reports_a_newly_saved_contact() {
        let (adb, dir) = fake_adb("watch", "Row: 0 display_name=Asha Kumar", "");
        let (saved, seen) = mpsc::channel();
        watch_for_contact(adb, "serial".into(), "+919812345678".into(), None, move || {
            saved.send(()).unwrap();
        });
        assert!(seen.recv_timeout(Duration::from_secs(5)).is_ok());
        fs::remove_dir_all(dir).unwrap();
    }
}
