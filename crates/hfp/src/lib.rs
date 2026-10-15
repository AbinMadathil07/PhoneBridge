//! Bluetooth Hands-Free Profile (HFP) for macOS in the hands-free unit role.
//!
//! The Mac behaves like a car kit for a paired phone. The phone stays the
//! "audio gateway": calls still go through its SIM and carrier, the Mac only
//! controls them (dial, answer, hang up, DTMF, caller ID, signal, battery).
//!
//! IOBluetooth delivers delegate callbacks on the run loop of the thread that
//! created the objects, so everything in this crate is main-thread only.

#![cfg(target_os = "macos")]

mod at;
mod controller;
mod delegate;
mod device;
mod event;
mod number;

pub use at::{clean_number, parse_call_waiting, parse_operator_name};
pub use controller::{HandsFree, HfpError, Indicators};
pub use device::{paired_phones, refresh_services, PhoneInfo};
pub use event::{CallDirection, CallInfo, CallSetup, CallStatus, HfpEvent};
pub use number::{is_dtmf_digit, normalize_dial_string, InvalidNumber};

/// `kIOReturnUnsupported`: what macOS reports when it refuses an operation.
pub const IO_RETURN_UNSUPPORTED: i32 = 0xE000_02C7_u32 as i32;

/// Formats an `IOReturn` status the way Apple documents them (`0xE00002C7`).
pub fn io_return_hex(status: i32) -> String {
    format!("0x{:08X}", status as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn io_return_hex_formats_unsupported() {
        assert_eq!(io_return_hex(IO_RETURN_UNSUPPORTED), "0xE00002C7");
        assert_eq!(io_return_hex(0), "0x00000000");
    }
}
