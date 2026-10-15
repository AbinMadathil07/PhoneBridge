//! Connects to a paired phone as a hands-free unit and prints everything it
//! reports. Use it to check what a given phone and macOS version support.
//!
//! ```text
//! cargo run -p hfp --example probe -- [ADDRESS] [--audio] [--listen SECONDS]
//! ```
//!
//! `--audio` also tries to open the voice (SCO) link, which is what carries
//! call audio. `--listen` keeps the link up so you can call the phone and
//! watch the incoming-call events.

use std::cell::Cell;
use std::process::ExitCode;
use std::rc::Rc;
use std::time::{Duration, Instant};

use hfp::{io_return_hex, HandsFree, HfpEvent};
use objc2::MainThreadMarker;
use objc2_foundation::{NSDate, NSDefaultRunLoopMode, NSRunLoop};

struct Options {
    address: Option<String>,
    audio: bool,
    listen: Duration,
}

impl Options {
    fn parse(mut args: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut options = Options {
            address: None,
            audio: false,
            listen: Duration::ZERO,
        };
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--audio" => options.audio = true,
                "--listen" => {
                    let seconds = args
                        .next()
                        .and_then(|s| s.parse::<u64>().ok())
                        .ok_or("--listen needs a number of seconds")?;
                    options.listen = Duration::from_secs(seconds);
                }
                other if other.starts_with("--") => return Err(format!("unknown option {other}")),
                address => options.address = Some(address.to_owned()),
            }
        }
        Ok(options)
    }
}

fn main() -> ExitCode {
    let Some(mtm) = MainThreadMarker::new() else {
        eprintln!("The probe has to run on the main thread.");
        return ExitCode::FAILURE;
    };
    let options = match Options::parse(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::from(2);
        }
    };

    let phones = hfp::paired_phones(mtm);
    // The first IOBluetooth call starts a session with bluetoothd, which only
    // accepts connections once its "powered on" state reaches this run loop.
    pump_until(Duration::from_secs(2), || false);
    println!("Paired phones: {}", phones.len());
    for phone in &phones {
        println!(
            "  {} [{}] connected={} hands-free gateway={}",
            phone.name, phone.address, phone.connected, phone.hands_free_gateway
        );
    }

    let address = options.address.clone().or_else(|| {
        phones
            .iter()
            .find(|p| p.connected)
            .or(phones.first())
            .map(|p| p.address.clone())
    });
    let Some(address) = address else {
        eprintln!("No paired phone. Pair it in System Settings > Bluetooth first.");
        return ExitCode::FAILURE;
    };

    let advertises_gateway = phones
        .iter()
        .any(|p| p.address.eq_ignore_ascii_case(&address) && p.hands_free_gateway);
    if !advertises_gateway {
        println!("The cached service list has no hands-free gateway; asking the phone again...");
        if let Err(error) = hfp::refresh_services(mtm, &address) {
            eprintln!("Service query failed: {error}");
        }
        pump_until(Duration::from_secs(6), || false);
        let refreshed = hfp::paired_phones(mtm);
        let now = refreshed
            .iter()
            .find(|p| p.address.eq_ignore_ascii_case(&address));
        println!(
            "After refresh: hands-free gateway={}",
            now.is_some_and(|p| p.hands_free_gateway)
        );
    }

    let started = Instant::now();
    let connected = Rc::new(Cell::new(None::<i32>));
    let audio = Rc::new(Cell::new(None::<i32>));
    let hands_free = {
        let connected = Rc::clone(&connected);
        let audio = Rc::clone(&audio);
        HandsFree::new(mtm, &address, move |event| {
            println!("[{:>6.2}s] {event:?}", started.elapsed().as_secs_f32());
            match event {
                HfpEvent::Connected { status } => connected.set(Some(status)),
                HfpEvent::AudioOpened { status } => audio.set(Some(status)),
                _ => {}
            }
        })
    };
    let hands_free = match hands_free {
        Ok(hands_free) => hands_free,
        Err(error) => {
            eprintln!("Could not prepare the hands-free link: {error}");
            return ExitCode::FAILURE;
        }
    };

    println!("Mac hands-free features: 0x{:X}", hands_free.local_features());
    println!("Connecting to {address}...");
    hands_free.connect();
    pump_until(Duration::from_secs(25), || connected.get().is_some());
    match connected.get() {
        Some(0) => println!("Service level connection is up."),
        Some(status) => {
            println!("Connection failed: {}", io_return_hex(status));
            return ExitCode::FAILURE;
        }
        None => {
            println!("No answer from the phone within 25 s.");
            return ExitCode::FAILURE;
        }
    }

    println!("Phone features: 0x{:X}", hands_free.gateway_features());
    println!("Phone call-hold modes: 0x{:X}", hands_free.gateway_call_hold_modes());
    println!("Indicators: {:?}", hands_free.indicators());
    report(hands_free.request_operator_name());
    report(hands_free.request_subscriber_number());
    report(hands_free.request_call_list());
    pump_until(Duration::from_secs(5), || false);

    if options.audio {
        println!("Opening the voice (SCO) link...");
        report(hands_free.connect_audio());
        pump_until(Duration::from_secs(12), || audio.get().is_some());
        match audio.get() {
            Some(0) => println!("Voice link is open: call audio can reach the Mac."),
            Some(status) if status == hfp::IO_RETURN_UNSUPPORTED => println!(
                "macOS refused the voice link ({}, kIOReturnUnsupported).",
                io_return_hex(status)
            ),
            Some(status) => println!("Voice link failed: {}", io_return_hex(status)),
            None => println!("No voice-link result within 12 s."),
        }
        if hands_free.is_audio_connected() {
            pump_until(Duration::from_secs(3), || false);
            hands_free.disconnect_audio();
            pump_until(Duration::from_secs(2), || false);
        }
    }

    if !options.listen.is_zero() {
        println!(
            "Listening for {} s. Call the phone to see the incoming-call events.",
            options.listen.as_secs()
        );
        pump_until(options.listen, || false);
    }

    println!("Disconnecting.");
    hands_free.disconnect();
    pump_until(Duration::from_secs(3), || false);
    ExitCode::SUCCESS
}

fn report(result: Result<(), hfp::HfpError>) {
    if let Err(error) = result {
        println!("  request failed: {error}");
    }
}

/// Runs the main run loop, where IOBluetooth delivers its callbacks, until
/// `done` returns true or `limit` passes.
fn pump_until(limit: Duration, done: impl Fn() -> bool) {
    let deadline = Instant::now() + limit;
    let run_loop = NSRunLoop::currentRunLoop();
    let mode = unsafe { NSDefaultRunLoopMode };
    while !done() {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        let slice = (deadline - now).min(Duration::from_millis(200));
        let until = NSDate::dateWithTimeIntervalSinceNow(slice.as_secs_f64());
        if !run_loop.runMode_beforeDate(mode, &until) {
            // No run loop sources yet; runMode returns immediately.
            std::thread::sleep(slice);
        }
    }
}
