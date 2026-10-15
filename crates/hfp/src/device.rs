use objc2::rc::Retained;
use objc2::MainThreadMarker;
use objc2_foundation::NSString;
use objc2_io_bluetooth::{kBluetoothDeviceClassMajorPhone, IOBluetoothDevice};
use serde::Serialize;

use crate::controller::HfpError;

/// A phone paired with this Mac.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneInfo {
    pub name: String,
    pub address: String,
    pub connected: bool,
    /// The phone's cached service list includes the hands-free audio gateway.
    pub hands_free_gateway: bool,
}

/// Paired Bluetooth devices whose class of device is "phone".
pub fn paired_phones(_mtm: MainThreadMarker) -> Vec<PhoneInfo> {
    let Some(devices) = (unsafe { IOBluetoothDevice::pairedDevices() }) else {
        return Vec::new();
    };
    devices
        .iter()
        .filter_map(|object| object.downcast::<IOBluetoothDevice>().ok())
        .filter(|device| unsafe { device.deviceClassMajor() } == kBluetoothDeviceClassMajorPhone)
        .map(|device| phone_info(&device))
        .collect()
}

/// Re-reads the phone's service list (SDP). The answer arrives asynchronously
/// and updates [`PhoneInfo::hands_free_gateway`].
pub fn refresh_services(_mtm: MainThreadMarker, address: &str) -> Result<(), HfpError> {
    let device = lookup(address)?;
    let status = unsafe { device.performSDPQuery(None) };
    if status != 0 {
        return Err(HfpError::ServiceQueryFailed(status));
    }
    Ok(())
}

pub(crate) fn lookup(address: &str) -> Result<Retained<IOBluetoothDevice>, HfpError> {
    if !is_valid_address(address) {
        return Err(HfpError::InvalidAddress(address.to_owned()));
    }
    let address = NSString::from_str(address);
    unsafe { IOBluetoothDevice::deviceWithAddressString(Some(&address)) }
        .filter(|device| unsafe { device.isPaired() })
        .ok_or_else(|| HfpError::PhoneNotPaired(address.to_string()))
}

fn phone_info(device: &IOBluetoothDevice) -> PhoneInfo {
    let address = unsafe { device.addressString() }
        .map(|a| a.to_string())
        .unwrap_or_default();
    let name = unsafe { device.nameOrAddress() }
        .map(|n| n.to_string())
        .unwrap_or_else(|| address.clone());
    PhoneInfo {
        name,
        address,
        connected: unsafe { device.isConnected() },
        hands_free_gateway: unsafe { device.isHandsFreeAudioGateway() },
    }
}

/// `00:11:22:33:44:55` or `00-11-22-33-44-55`, as IOBluetooth prints them.
fn is_valid_address(address: &str) -> bool {
    let parts: Vec<&str> = address.split([':', '-']).collect();
    parts.len() == 6
        && parts
            .iter()
            .all(|p| p.len() == 2 && p.chars().all(|c| c.is_ascii_hexdigit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_addresses() {
        assert!(is_valid_address("00:11:22:33:44:55"));
        assert!(is_valid_address("00-11-22-33-44-55"));
        assert!(!is_valid_address("00:11:22:33:44"));
        assert!(!is_valid_address("00:11:22:33:44:5Z"));
        assert!(!is_valid_address("iQOO 15"));
    }
}
