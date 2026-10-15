use std::fmt;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AllocAnyThread, MainThreadMarker};
use objc2_foundation::NSString;
use objc2_io_bluetooth::{
    IOBluetoothHandsFreeDevice, IOBluetoothHandsFreeIndicatorBattChg,
    IOBluetoothHandsFreeIndicatorCall, IOBluetoothHandsFreeIndicatorCallHeld,
    IOBluetoothHandsFreeIndicatorCallSetup, IOBluetoothHandsFreeIndicatorRoam,
    IOBluetoothHandsFreeIndicatorService, IOBluetoothHandsFreeIndicatorSignal,
};
use serde::Serialize;

use crate::at::is_valid_at_command;
use crate::delegate::HandsFreeDelegate;
use crate::device::lookup;
use crate::event::{CallSetup, HfpEvent};
use crate::number::{is_dtmf_digit, normalize_dial_string, InvalidNumber};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HfpError {
    InvalidAddress(String),
    PhoneNotPaired(String),
    InitFailed,
    NotConnected,
    InvalidNumber(InvalidNumber),
    InvalidDtmf(char),
    InvalidAtCommand,
    ServiceQueryFailed(i32),
}

impl fmt::Display for HfpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidAddress(a) => write!(f, "'{a}' is not a Bluetooth address"),
            Self::PhoneNotPaired(a) => write!(f, "no paired Bluetooth device has address {a}"),
            Self::InitFailed => f.write_str("macOS refused to create the hands-free link"),
            Self::NotConnected => f.write_str("the phone is not connected"),
            Self::InvalidNumber(e) => write!(f, "invalid number: {e}"),
            Self::InvalidDtmf(c) => write!(f, "'{c}' is not a keypad key"),
            Self::InvalidAtCommand => f.write_str("not a single printable AT command"),
            Self::ServiceQueryFailed(s) => {
                write!(f, "service query failed ({})", crate::io_return_hex(*s))
            }
        }
    }
}

impl std::error::Error for HfpError {}

/// The phone's status indicators as last reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Indicators {
    pub service: bool,
    pub call_active: bool,
    pub call_setup: CallSetup,
    pub call_held: i32,
    /// 0–5.
    pub signal: i32,
    pub roaming: bool,
    /// 0–5.
    pub battery: i32,
}

/// A hands-free link to one paired phone, with the Mac as the car kit.
pub struct HandsFree {
    hands_free: Retained<IOBluetoothHandsFreeDevice>,
    // IOBluetooth holds its delegate unretained, so the link owns it.
    _delegate: Retained<HandsFreeDelegate>,
    address: String,
}

impl HandsFree {
    /// Prepares a link to the paired phone at `address`. Events are delivered
    /// to `on_event` on the main thread. Nothing connects until [`Self::connect`].
    pub fn new(
        mtm: MainThreadMarker,
        address: &str,
        on_event: impl Fn(HfpEvent) + 'static,
    ) -> Result<Self, HfpError> {
        let device = lookup(address)?;
        let delegate = HandsFreeDelegate::new(mtm, Box::new(on_event));
        let delegate_object: &AnyObject = &delegate;
        let hands_free = unsafe {
            IOBluetoothHandsFreeDevice::initWithDevice_delegate(
                IOBluetoothHandsFreeDevice::alloc(),
                Some(&device),
                Some(delegate_object),
            )
        }
        .ok_or(HfpError::InitFailed)?;
        Ok(Self {
            hands_free,
            _delegate: delegate,
            address: address.to_owned(),
        })
    }

    pub fn address(&self) -> &str {
        &self.address
    }

    /// Opens the service level connection; the result arrives as
    /// [`HfpEvent::Connected`].
    pub fn connect(&self) {
        unsafe { self.hands_free.connect() }
    }

    pub fn disconnect(&self) {
        unsafe { self.hands_free.disconnect() }
    }

    pub fn is_connected(&self) -> bool {
        unsafe { self.hands_free.isConnected() }
    }

    /// Asks for the voice (SCO) link; the result arrives as
    /// [`HfpEvent::AudioOpened`].
    pub fn connect_audio(&self) -> Result<(), HfpError> {
        self.require_connected()?;
        unsafe { self.hands_free.connectSCO() };
        Ok(())
    }

    pub fn disconnect_audio(&self) {
        unsafe { self.hands_free.disconnectSCO() }
    }

    pub fn is_audio_connected(&self) -> bool {
        unsafe { self.hands_free.isSCOConnected() }
    }

    /// Dials through the phone and returns the number that was sent.
    pub fn dial(&self, number: &str) -> Result<String, HfpError> {
        self.require_connected()?;
        let number = normalize_dial_string(number).map_err(HfpError::InvalidNumber)?;
        unsafe { self.hands_free.dialNumber(Some(&NSString::from_str(&number))) };
        Ok(number)
    }

    pub fn redial(&self) -> Result<(), HfpError> {
        self.require_connected()?;
        unsafe { self.hands_free.redial() };
        Ok(())
    }

    pub fn answer(&self) -> Result<(), HfpError> {
        self.require_connected()?;
        unsafe { self.hands_free.acceptCall() };
        Ok(())
    }

    /// Answers and keeps the conversation on the phone's own earpiece.
    pub fn answer_on_phone(&self) -> Result<(), HfpError> {
        self.require_connected()?;
        unsafe { self.hands_free.acceptCallOnPhone() };
        Ok(())
    }

    /// Hangs up the current call, or declines a ringing one.
    pub fn end_call(&self) -> Result<(), HfpError> {
        self.require_connected()?;
        unsafe { self.hands_free.endCall() };
        Ok(())
    }

    pub fn send_dtmf(&self, key: char) -> Result<(), HfpError> {
        self.require_connected()?;
        if !is_dtmf_digit(key) {
            return Err(HfpError::InvalidDtmf(key));
        }
        unsafe { self.hands_free.sendDTMF(Some(&NSString::from_str(&key.to_string()))) };
        Ok(())
    }

    /// Puts the active call on hold and picks up the held or waiting one.
    pub fn swap_calls(&self) -> Result<(), HfpError> {
        self.require_connected()?;
        unsafe { self.hands_free.holdCall() };
        Ok(())
    }

    /// Ends the active call and picks up the held or waiting one.
    pub fn end_and_accept_waiting(&self) -> Result<(), HfpError> {
        self.require_connected()?;
        unsafe { self.hands_free.releaseActiveCalls() };
        Ok(())
    }

    /// Declines a waiting call, or ends held calls.
    pub fn decline_waiting(&self) -> Result<(), HfpError> {
        self.require_connected()?;
        unsafe { self.hands_free.releaseHeldCalls() };
        Ok(())
    }

    /// Each call arrives as [`HfpEvent::CurrentCall`].
    pub fn request_call_list(&self) -> Result<(), HfpError> {
        self.require_connected()?;
        unsafe { self.hands_free.currentCallList() };
        Ok(())
    }

    /// The phone's own number, if the SIM stores it, arrives as
    /// [`HfpEvent::SubscriberNumber`].
    pub fn request_subscriber_number(&self) -> Result<(), HfpError> {
        self.require_connected()?;
        unsafe { self.hands_free.subscriberNumber() };
        Ok(())
    }

    /// The carrier name arrives as [`HfpEvent::Operator`].
    pub fn request_operator_name(&self) -> Result<(), HfpError> {
        self.send_at_command("AT+COPS=3,0")?;
        self.send_at_command("AT+COPS?")
    }

    /// Sends a raw AT command; unrecognised replies arrive as
    /// [`HfpEvent::UnhandledResult`].
    pub fn send_at_command(&self, command: &str) -> Result<(), HfpError> {
        self.require_connected()?;
        if !is_valid_at_command(command) {
            return Err(HfpError::InvalidAtCommand);
        }
        unsafe { self.hands_free.sendATCommand(Some(&NSString::from_str(command))) };
        Ok(())
    }

    pub fn transfer_audio_to_mac(&self) -> Result<(), HfpError> {
        self.require_connected()?;
        unsafe { self.hands_free.transferAudioToComputer() };
        Ok(())
    }

    pub fn transfer_audio_to_phone(&self) -> Result<(), HfpError> {
        self.require_connected()?;
        unsafe { self.hands_free.transferAudioToPhone() };
        Ok(())
    }

    pub fn set_microphone_muted(&self, muted: bool) {
        unsafe { self.hands_free.setInputMuted(muted) }
    }

    pub fn indicators(&self) -> Indicators {
        let read = |name: Option<&NSString>| unsafe { self.hands_free.indicator(name) };
        unsafe {
            Indicators {
                service: read(IOBluetoothHandsFreeIndicatorService) != 0,
                call_active: read(IOBluetoothHandsFreeIndicatorCall) != 0,
                call_setup: CallSetup::from_indicator(read(IOBluetoothHandsFreeIndicatorCallSetup)),
                call_held: read(IOBluetoothHandsFreeIndicatorCallHeld),
                signal: read(IOBluetoothHandsFreeIndicatorSignal),
                roaming: read(IOBluetoothHandsFreeIndicatorRoam) != 0,
                battery: read(IOBluetoothHandsFreeIndicatorBattChg),
            }
        }
    }

    /// Features this Mac announces (`IOBluetoothHandsFreeDeviceFeatures` bits).
    pub fn local_features(&self) -> u32 {
        unsafe { self.hands_free.supportedFeatures() }
    }

    /// Features the phone announced (`IOBluetoothHandsFreeAudioGatewayFeatures` bits).
    pub fn gateway_features(&self) -> u32 {
        unsafe { self.hands_free.deviceSupportedFeatures() }
    }

    pub fn gateway_call_hold_modes(&self) -> u32 {
        unsafe { self.hands_free.deviceCallHoldModes() }
    }

    fn require_connected(&self) -> Result<(), HfpError> {
        if self.is_connected() {
            Ok(())
        } else {
            Err(HfpError::NotConnected)
        }
    }
}

impl Drop for HandsFree {
    fn drop(&mut self) {
        unsafe { self.hands_free.setDelegate(None) };
        // Also cancels a connection that is still being set up, which could
        // otherwise complete in the background with nobody listening.
        self.disconnect();
    }
}
