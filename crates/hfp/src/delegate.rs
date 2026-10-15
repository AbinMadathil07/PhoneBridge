use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol};
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_foundation::{NSDictionary, NSNumber, NSString};
use objc2_io_bluetooth::{
    IOBluetoothHandsFree, IOBluetoothHandsFreeCallDirection, IOBluetoothHandsFreeCallIndex,
    IOBluetoothHandsFreeCallMultiparty, IOBluetoothHandsFreeCallName,
    IOBluetoothHandsFreeCallNumber, IOBluetoothHandsFreeCallStatus, IOBluetoothHandsFreeDelegate,
    IOBluetoothHandsFreeDevice, IOBluetoothHandsFreeDeviceDelegate,
};

use crate::at::{clean_number, parse_call_waiting, parse_operator_name};
use crate::event::{CallDirection, CallInfo, CallSetup, CallStatus, HfpEvent};

pub(crate) struct Ivars {
    on_event: Box<dyn Fn(HfpEvent)>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements and the class does not
    // implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PhoneBridgeHandsFreeDelegate"]
    #[ivars = Ivars]
    pub(crate) struct HandsFreeDelegate;

    unsafe impl NSObjectProtocol for HandsFreeDelegate {}

    unsafe impl IOBluetoothHandsFreeDelegate for HandsFreeDelegate {
        #[unsafe(method(handsFree:connected:))]
        fn connected(&self, _hands_free: Option<&IOBluetoothHandsFree>, status: Option<&NSNumber>) {
            self.emit(HfpEvent::Connected { status: int(status) });
        }

        #[unsafe(method(handsFree:disconnected:))]
        fn disconnected(&self, _hands_free: Option<&IOBluetoothHandsFree>, status: Option<&NSNumber>) {
            self.emit(HfpEvent::Disconnected { status: int(status) });
        }

        #[unsafe(method(handsFree:scoConnectionOpened:))]
        fn audio_opened(&self, _hands_free: Option<&IOBluetoothHandsFree>, status: Option<&NSNumber>) {
            self.emit(HfpEvent::AudioOpened { status: int(status) });
        }

        #[unsafe(method(handsFree:scoConnectionClosed:))]
        fn audio_closed(&self, _hands_free: Option<&IOBluetoothHandsFree>, status: Option<&NSNumber>) {
            self.emit(HfpEvent::AudioClosed { status: int(status) });
        }
    }

    unsafe impl IOBluetoothHandsFreeDeviceDelegate for HandsFreeDelegate {
        #[unsafe(method(handsFree:isServiceAvailable:))]
        fn service(&self, _device: Option<&IOBluetoothHandsFreeDevice>, value: Option<&NSNumber>) {
            self.emit(HfpEvent::Service { available: int(value) != 0 });
        }

        #[unsafe(method(handsFree:isCallActive:))]
        fn call_active(&self, _device: Option<&IOBluetoothHandsFreeDevice>, value: Option<&NSNumber>) {
            self.emit(HfpEvent::CallActive { active: int(value) != 0 });
        }

        #[unsafe(method(handsFree:callSetupMode:))]
        fn call_setup(&self, _device: Option<&IOBluetoothHandsFreeDevice>, value: Option<&NSNumber>) {
            self.emit(HfpEvent::CallSetup { setup: CallSetup::from_indicator(int(value)) });
        }

        #[unsafe(method(handsFree:callHoldState:))]
        fn call_held(&self, _device: Option<&IOBluetoothHandsFreeDevice>, value: Option<&NSNumber>) {
            self.emit(HfpEvent::CallHeld { state: int(value) });
        }

        #[unsafe(method(handsFree:signalStrength:))]
        fn signal(&self, _device: Option<&IOBluetoothHandsFreeDevice>, value: Option<&NSNumber>) {
            self.emit(HfpEvent::Signal { bars: int(value) });
        }

        #[unsafe(method(handsFree:isRoaming:))]
        fn roaming(&self, _device: Option<&IOBluetoothHandsFreeDevice>, value: Option<&NSNumber>) {
            self.emit(HfpEvent::Roaming { roaming: int(value) != 0 });
        }

        #[unsafe(method(handsFree:batteryCharge:))]
        fn battery(&self, _device: Option<&IOBluetoothHandsFreeDevice>, value: Option<&NSNumber>) {
            self.emit(HfpEvent::Battery { level: int(value) });
        }

        #[unsafe(method(handsFree:incomingCallFrom:))]
        fn incoming_call(&self, _device: Option<&IOBluetoothHandsFreeDevice>, number: Option<&NSString>) {
            self.emit(HfpEvent::IncomingCall { number: clean_number(&string(number)) });
        }

        #[unsafe(method(handsFree:ringAttempt:))]
        fn ring(&self, _device: Option<&IOBluetoothHandsFreeDevice>, attempt: Option<&NSNumber>) {
            self.emit(HfpEvent::Ring { attempt: int(attempt) });
        }

        #[unsafe(method(handsFree:currentCall:))]
        fn current_call(&self, _device: Option<&IOBluetoothHandsFreeDevice>, call: Option<&NSDictionary>) {
            if let Some(call) = call.and_then(call_info) {
                self.emit(HfpEvent::CurrentCall { call });
            }
        }

        #[unsafe(method(handsFree:subscriberNumber:))]
        fn subscriber_number(&self, _device: Option<&IOBluetoothHandsFreeDevice>, number: Option<&NSString>) {
            self.emit(HfpEvent::SubscriberNumber { number: clean_number(&string(number)) });
        }

        #[unsafe(method(handsFree:unhandledResultCode:))]
        fn unhandled_result(&self, _device: Option<&IOBluetoothHandsFreeDevice>, code: Option<&NSString>) {
            let code = string(code);
            if let Some(name) = parse_operator_name(&code) {
                self.emit(HfpEvent::Operator { name });
            } else if let Some(number) = parse_call_waiting(&code) {
                self.emit(HfpEvent::CallWaiting { number });
            } else {
                self.emit(HfpEvent::UnhandledResult { code });
            }
        }
    }
);

impl HandsFreeDelegate {
    pub(crate) fn new(mtm: MainThreadMarker, on_event: Box<dyn Fn(HfpEvent)>) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars { on_event });
        unsafe { msg_send![super(this), init] }
    }

    fn emit(&self, event: HfpEvent) {
        (self.ivars().on_event)(event);
    }
}

fn int(number: Option<&NSNumber>) -> i32 {
    number.map(|n| n.intValue()).unwrap_or(0)
}

fn string(value: Option<&NSString>) -> String {
    value.map(|s| s.to_string()).unwrap_or_default()
}

/// Reads one `+CLCC` entry. IOBluetooth passes the numeric fields as
/// NSNumber, but some phones' values arrive as strings, so both are accepted.
fn call_info(call: &NSDictionary) -> Option<CallInfo> {
    let index = dictionary_int(call, unsafe { IOBluetoothHandsFreeCallIndex })?;
    Some(CallInfo {
        index,
        direction: CallDirection::from_clcc(
            dictionary_int(call, unsafe { IOBluetoothHandsFreeCallDirection }).unwrap_or(0),
        ),
        status: CallStatus::from_clcc(
            dictionary_int(call, unsafe { IOBluetoothHandsFreeCallStatus }).unwrap_or(-1),
        ),
        multiparty: dictionary_int(call, unsafe { IOBluetoothHandsFreeCallMultiparty })
            .is_some_and(|m| m != 0),
        number: dictionary_string(call, unsafe { IOBluetoothHandsFreeCallNumber }),
        name: dictionary_string(call, unsafe { IOBluetoothHandsFreeCallName }),
    })
}

fn dictionary_value(dictionary: &NSDictionary, key: Option<&NSString>) -> Option<Retained<AnyObject>> {
    let key: &AnyObject = key?;
    dictionary.objectForKey(key)
}

fn dictionary_int(dictionary: &NSDictionary, key: Option<&NSString>) -> Option<i32> {
    let value = dictionary_value(dictionary, key)?;
    match value.downcast::<NSNumber>() {
        Ok(number) => Some(number.intValue()),
        Err(other) => other.downcast::<NSString>().ok()?.to_string().trim().parse().ok(),
    }
}

fn dictionary_string(dictionary: &NSDictionary, key: Option<&NSString>) -> Option<String> {
    let value = dictionary_value(dictionary, key)?;
    let text = match value.downcast::<NSString>() {
        Ok(text) => text.to_string(),
        Err(other) => other.downcast::<NSNumber>().ok()?.intValue().to_string(),
    };
    let text = clean_number(&text);
    (!text.is_empty()).then_some(text)
}
