//! Downloads a paired phone's contacts and prints how many arrived, to check
//! a phone without the app. Names and numbers aren't printed.
//!
//! ```text
//! cargo run -p phonebook --example pull -- [ADDRESS]
//! ```

use std::process::ExitCode;
use std::time::{Duration, Instant};

use objc2::MainThreadMarker;

/// Long enough for the phone's user to answer an "allow access" prompt.
const TIMEOUT: Duration = Duration::from_secs(90);

fn main() -> ExitCode {
    let Some(mtm) = MainThreadMarker::new() else {
        eprintln!("The example has to run on the main thread.");
        return ExitCode::FAILURE;
    };
    let address = std::env::args().nth(1).or_else(|| {
        let phones = hfp::paired_phones(mtm);
        phones
            .iter()
            .find(|p| p.connected && p.hands_free_gateway)
            .or(phones.first())
            .map(|p| p.address.clone())
    });
    let Some(address) = address else {
        eprintln!("No paired phone. Pair it in System Settings > Bluetooth first.");
        return ExitCode::FAILURE;
    };

    println!("Asking the phone for its contacts; allow access if it asks.");
    let started = Instant::now();
    match phonebook::pull_blocking(mtm, &address, TIMEOUT) {
        Ok(contacts) => {
            let numbers: usize = contacts.iter().map(|c| c.numbers.len()).sum();
            let elapsed = started.elapsed().as_secs_f32();
            println!("{} contacts with {numbers} numbers in {elapsed:.1}s", contacts.len());
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
