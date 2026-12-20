//! Downloads the phonebook over an RFCOMM channel to the phone's PBAP server.
//! IOBluetooth calls the channel's delegate on the main run loop, so the pull
//! runs there, one reply at a time.

use std::cell::RefCell;
use std::ffi::c_void;
use std::rc::Rc;
use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol};
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_foundation::{NSDate, NSDefaultRunLoopMode, NSRunLoop, NSString};
use objc2_io_bluetooth::{
    BluetoothRFCOMMChannelID, IOBluetoothDevice, IOBluetoothRFCOMMChannel,
    IOBluetoothRFCOMMChannelDelegate, IOBluetoothSDPUUID,
};

use crate::pull::{Pull, PullError, PullResult, Step};

/// The phonebook server (PBAP PSE) in a phone's list of Bluetooth services.
const PHONEBOOK_SERVER: u16 = 0x112F;
const IO_RETURN_SUCCESS: i32 = 0;
/// The first IOBluetooth call starts a process's session with bluetoothd,
/// which drops commands until its "powered on" state reaches the run loop.
const SESSION_WARM_UP: Duration = Duration::from_secs(2);

type OnDone = Box<dyn FnOnce(PullResult)>;

/// Downloads the contacts in this process, running the main run loop until
/// the phone has answered or `timeout` has passed.
///
/// Meant for a process of its own: on macOS 26, when a process closes a
/// second RFCOMM channel to a device, IOBluetooth closes the process's first
/// one instead, which in an app holding a hands-free link is that link.
pub fn pull_blocking(mtm: MainThreadMarker, address: &str, timeout: Duration) -> PullResult {
    paired_device(address)?;
    pump_until(SESSION_WARM_UP, || false);
    let outcome: Rc<RefCell<Option<PullResult>>> = Rc::default();
    let sink = Rc::clone(&outcome);
    let pull = PhonebookPull::start(mtm, address, move |result| *sink.borrow_mut() = Some(result))?;
    pump_until(timeout, || outcome.borrow().is_some());
    drop(pull);
    outcome.take().unwrap_or(Err(PullError::TimedOut))
}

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

/// Downloading a phone's contacts. Dropping it stops the download.
pub struct PhonebookPull {
    channel: Option<Retained<IOBluetoothRFCOMMChannel>>,
    // IOBluetooth holds its delegate unretained, so the pull owns it.
    delegate: Retained<PullDelegate>,
}

impl PhonebookPull {
    /// Starts downloading the contacts of the paired phone at `address`.
    /// `on_done` runs once, on the main thread, unless the pull is dropped
    /// first. A phone may ask its user to allow access before it answers.
    pub fn start(
        mtm: MainThreadMarker,
        address: &str,
        on_done: impl FnOnce(PullResult) + 'static,
    ) -> Result<Self, PullError> {
        let device = paired_device(address)?;
        let channel_id = phonebook_channel(&device)?;
        let delegate = PullDelegate::new(mtm, Box::new(on_done));
        let delegate_object: &AnyObject = &delegate;
        let mut channel = None;
        let status = unsafe {
            device.openRFCOMMChannelAsync_withChannelID_delegate(
                Some(&mut channel),
                channel_id,
                Some(delegate_object),
            )
        };
        // Built before checking, so a half-opened channel is closed by Drop.
        let pull = Self { channel, delegate };
        if status != IO_RETURN_SUCCESS {
            return Err(PullError::ChannelFailed(status));
        }
        Ok(pull)
    }
}

impl Drop for PhonebookPull {
    fn drop(&mut self) {
        self.delegate.ivars().on_done.borrow_mut().take();
        let Some(channel) = &self.channel else {
            return;
        };
        let detached = unsafe { channel.setDelegate(None) };
        let closed = unsafe { channel.closeChannel() };
        if detached != IO_RETURN_SUCCESS || closed != IO_RETURN_SUCCESS {
            log::debug!("logName=phonebookCloseFailed, detached={detached}, closed={closed}");
        }
    }
}

struct Ivars {
    pull: RefCell<Pull>,
    on_done: RefCell<Option<OnDone>>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements and the class does not
    // implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PhoneBridgePhonebookDelegate"]
    #[ivars = Ivars]
    struct PullDelegate;

    unsafe impl NSObjectProtocol for PullDelegate {}

    unsafe impl IOBluetoothRFCOMMChannelDelegate for PullDelegate {
        #[unsafe(method(rfcommChannelOpenComplete:status:))]
        fn open_complete(&self, channel: Option<&IOBluetoothRFCOMMChannel>, status: i32) {
            if status != IO_RETURN_SUCCESS {
                self.stop(PullError::ChannelFailed(status));
                return;
            }
            let step = self.ivars().pull.borrow_mut().opened();
            self.carry_out(channel, step);
        }

        #[unsafe(method(rfcommChannelData:data:length:))]
        fn data(&self, channel: Option<&IOBluetoothRFCOMMChannel>, data: *mut c_void, length: usize) {
            if data.is_null() || length == 0 {
                return;
            }
            // SAFETY: IOBluetooth passes `length` readable bytes for the duration of the call.
            let bytes = unsafe { std::slice::from_raw_parts(data.cast::<u8>(), length) };
            self.ivars().pull.borrow_mut().received(bytes);
            loop {
                let step = self.ivars().pull.borrow_mut().next_step();
                if !self.carry_out(channel, step) {
                    break;
                }
            }
        }

        #[unsafe(method(rfcommChannelClosed:))]
        fn closed(&self, _channel: Option<&IOBluetoothRFCOMMChannel>) {
            self.stop(PullError::Closed);
        }
    }
);

impl PullDelegate {
    fn new(mtm: MainThreadMarker, on_done: OnDone) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars {
            pull: RefCell::new(Pull::new()),
            on_done: RefCell::new(Some(on_done)),
        });
        unsafe { msg_send![super(this), init] }
    }

    /// Does what the pull asked for, without holding its state: writing can
    /// run the run loop, which may call this delegate again. Returns whether
    /// another reply may already be waiting.
    fn carry_out(&self, channel: Option<&IOBluetoothRFCOMMChannel>, step: Step) -> bool {
        match step {
            Step::Wait => false,
            Step::Send(packet) => match write(channel, packet) {
                Ok(()) => true,
                Err(error) => {
                    self.stop(error);
                    false
                }
            },
            Step::Finish { result, farewell } => {
                if let Some(Err(error)) = farewell.map(|packet| write(channel, packet)) {
                    log::debug!("logName=phonebookFarewellFailed, reason={}", error.kind());
                }
                self.deliver(result);
                false
            }
        }
    }

    fn stop(&self, error: PullError) {
        let running = self.ivars().pull.borrow_mut().stop();
        if running {
            self.deliver(Err(error));
        }
    }

    fn deliver(&self, result: PullResult) {
        let on_done = self.ivars().on_done.borrow_mut().take();
        if let Some(on_done) = on_done {
            on_done(result);
        }
    }
}

fn write(channel: Option<&IOBluetoothRFCOMMChannel>, mut packet: Vec<u8>) -> Result<(), PullError> {
    let channel = channel.ok_or(PullError::Closed)?;
    let length = u16::try_from(packet.len()).map_err(|_| PullError::Malformed)?;
    // SAFETY: the buffer outlives the call, which only reads it.
    let status = unsafe { channel.writeSync_length(packet.as_mut_ptr().cast(), length) };
    if status == IO_RETURN_SUCCESS {
        Ok(())
    } else {
        Err(PullError::WriteFailed(status))
    }
}

fn paired_device(address: &str) -> Result<Retained<IOBluetoothDevice>, PullError> {
    if !is_bluetooth_address(address) {
        return Err(PullError::InvalidAddress);
    }
    let address = NSString::from_str(address);
    unsafe { IOBluetoothDevice::deviceWithAddressString(Some(&address)) }
        .filter(|device| unsafe { device.isPaired() })
        .ok_or(PullError::NotPaired)
}

/// The phonebook server's RFCOMM channel, from the phone's cached service
/// list. When the list lacks it, asks the phone again for a later try.
fn phonebook_channel(device: &IOBluetoothDevice) -> Result<BluetoothRFCOMMChannelID, PullError> {
    let uuid = unsafe { IOBluetoothSDPUUID::uuid16(PHONEBOOK_SERVER) }.ok_or(PullError::NotOffered)?;
    let mut channel_id: BluetoothRFCOMMChannelID = 0;
    let found = unsafe { device.getServiceRecordForUUID(Some(&uuid)) }
        .is_some_and(|record| unsafe { record.getRFCOMMChannelID(&mut channel_id) } == IO_RETURN_SUCCESS);
    if found {
        return Ok(channel_id);
    }
    let status = unsafe { device.performSDPQuery(None) };
    if status != IO_RETURN_SUCCESS {
        log::debug!("logName=phonebookServiceQueryFailed, status={status}");
    }
    Err(PullError::NotOffered)
}

/// `00:11:22:33:44:55` or `00-11-22-33-44-55`, as IOBluetooth prints them.
fn is_bluetooth_address(address: &str) -> bool {
    let parts: Vec<&str> = address.split([':', '-']).collect();
    parts.len() == 6 && parts.iter().all(|p| p.len() == 2 && p.chars().all(|c| c.is_ascii_hexdigit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_addresses() {
        assert!(is_bluetooth_address("00:11:22:33:44:55"));
        assert!(is_bluetooth_address("00-11-22-33-44-55"));
        assert!(!is_bluetooth_address("00:11:22:33:44"));
        assert!(!is_bluetooth_address("Pixel 9"));
    }
}
