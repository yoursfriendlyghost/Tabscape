//! Battery widget: the battery level of connected Bluetooth devices (headphones, earbuds,
//! mice, keyboards...) and game controllers.
//!
//! - Bluetooth: the same numbers Windows shows in Settings > Bluetooth & devices. Windows keeps
//!   them as a device property ({104EA319-...} 2) on the device's driver nodes; those are matched
//!   to the connected Bluetooth devices by their container id (one id per physical device).
//! - Controllers: Windows.Gaming.Input battery reports (Xbox controllers, wireless or Bluetooth).
//! - Other wireless controllers that act like an Xbox 360 controller (XInput: e.g. Cosmic Byte,
//!   8BitDo on a 2.4 GHz dongle): XInput only gives empty / low / medium / full, and only if the
//!   dongle says it's wireless.
//!   PlayStation controllers don't report one to Windows.

use windows::core::{Interface, GUID, HSTRING};
use windows::Devices::Bluetooth::{BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice};
use windows::Devices::Enumeration::{DeviceInformation, DeviceInformationKind};
use windows::Foundation::Collections::IIterable;
use windows::Foundation::IPropertyValue;
use windows::Gaming::Input::RawGameController;
use windows::System::Power::BatteryStatus;

const BATTERY_KEY: &str = "{104EA319-6EE2-4701-BD47-8DDBF425BBE5} 2";
const AEP_CONTAINER_KEY: &str = "System.Devices.Aep.ContainerId";
const COD_MAJOR_KEY: &str = "System.Devices.Aep.Bluetooth.Cod.Major";
const COD_MINOR_KEY: &str = "System.Devices.Aep.Bluetooth.Cod.Minor";

/// What kind of device (picks the icon). The number is what the UI uses.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Other = 0,
    Headphones = 1,
    Controller = 2,
    Mouse = 3,
    Keyboard = 4,
    Phone = 5,
}

#[derive(Clone, Debug)]
pub struct Device {
    pub name: String,
    /// 0-100
    pub level: u8,
    /// What to show instead of "NN%" (XInput only knows Low / Medium / Full)
    pub label: Option<&'static str>,
    pub kind: Kind,
    pub charging: bool,
}

/// Read everything (slow-ish: run it off the UI thread).
pub fn read() -> Vec<Device> {
    let mut out = controllers();
    // XInput sees the Xbox controllers above too: the first ones it lists are assumed to be those
    let known = out.len();
    out.extend(xinput_controllers().into_iter().skip(known));
    for d in bluetooth() {
        // an Xbox controller over Bluetooth shows up in both lists
        if !out.iter().any(|c| c.name.eq_ignore_ascii_case(&d.name)) {
            out.push(d);
        }
    }
    out
}

/// Ask Windows to start watching for controllers. The controller list only fills in after this
/// (and a moment later), so it's called once at start-up, not just before reading.
pub fn watch_controllers() {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let handler = windows::Foundation::EventHandler::<RawGameController>::new(|_, _| Ok(()));
        // never unregistered: it's kept for the life of the app
        let _ = RawGameController::RawGameControllerAdded(&handler);
    });
}

fn controllers() -> Vec<Device> {
    let mut out = Vec::new();
    let Ok(list) = RawGameController::RawGameControllers() else { return out };
    for c in list {
        let Ok(report) = c.TryGetBatteryReport() else { continue };
        let status = report.Status().unwrap_or(BatteryStatus::NotPresent);
        if status == BatteryStatus::NotPresent {
            continue; // wired, or doesn't say
        }
        let now = report.RemainingCapacityInMilliwattHours().and_then(|v| v.Value());
        let full = report.FullChargeCapacityInMilliwattHours().and_then(|v| v.Value());
        let (Ok(now), Ok(full)) = (now, full) else { continue };
        if full <= 0 {
            continue;
        }
        let name = c.DisplayName().map(|n| n.to_string()).unwrap_or_default();
        out.push(Device {
            name: if name.trim().is_empty() { "Controller".into() } else { name },
            level: ((now as f32 / full as f32) * 100.0).round().clamp(0.0, 100.0) as u8,
            label: None,
            kind: Kind::Controller,
            charging: status == BatteryStatus::Charging,
        });
    }
    out
}

/// Wireless XInput controllers (up to 4). Wired ones, and dongles that claim to be wired, have
/// no battery level.
fn xinput_controllers() -> Vec<Device> {
    use windows::Win32::UI::Input::XboxController::*;
    let mut out = Vec::new();
    for i in 0..4u32 {
        let mut info = XINPUT_BATTERY_INFORMATION::default();
        if unsafe { XInputGetBatteryInformation(i, BATTERY_DEVTYPE_GAMEPAD, &mut info) } != 0 {
            continue; // nothing in this slot
        }
        if info.BatteryType == BATTERY_TYPE_DISCONNECTED || info.BatteryType == BATTERY_TYPE_WIRED {
            continue;
        }
        let (level, label) = match info.BatteryLevel {
            BATTERY_LEVEL_EMPTY => (5, "Empty"),
            BATTERY_LEVEL_LOW => (25, "Low"),
            BATTERY_LEVEL_MEDIUM => (60, "Medium"),
            _ => (100, "Full"),
        };
        out.push(Device { name: format!("Controller {}", i + 1), level, label: Some(label), kind: Kind::Controller, charging: false });
    }
    out
}

fn props(keys: &[&str]) -> windows::core::Result<IIterable<HSTRING>> {
    IIterable::<HSTRING>::try_from(keys.iter().map(|k| HSTRING::from(*k)).collect::<Vec<_>>())
}

fn guid_of(info: &DeviceInformation, key: &str) -> Option<GUID> {
    let v = info.Properties().ok()?.Lookup(&HSTRING::from(key)).ok()?;
    v.cast::<IPropertyValue>().ok()?.GetGuid().ok()
}

fn number_of(info: &DeviceInformation, key: &str) -> Option<u32> {
    let v = info.Properties().ok()?.Lookup(&HSTRING::from(key)).ok()?;
    let v = v.cast::<IPropertyValue>().ok()?;
    v.GetUInt8()
        .map(u32::from)
        .or_else(|_| v.GetUInt16().map(u32::from))
        .or_else(|_| v.GetUInt32())
        .ok()
}

fn bluetooth() -> Vec<Device> {
    // The connected Bluetooth devices, named as in Settings. Low Energy first: those can be
    // asked for a live reading (phones, many earbuds); the rest use the level Windows last saved.
    let mut out: Vec<Device> = Vec::new();
    let mut seen: Vec<GUID> = Vec::new();
    let selectors = [
        (true, BluetoothLEDevice::GetDeviceSelectorFromConnectionStatus(BluetoothConnectionStatus::Connected)),
        (false, BluetoothDevice::GetDeviceSelectorFromConnectionStatus(BluetoothConnectionStatus::Connected)),
    ];
    for (le, selector) in selectors {
        let Ok(selector) = selector else { continue };
        let Ok(found) = props(&[AEP_CONTAINER_KEY, COD_MAJOR_KEY, COD_MINOR_KEY])
            .and_then(|p| DeviceInformation::FindAllAsyncAqsFilterAndAdditionalProperties(&selector, &p)?.get())
        else {
            continue;
        };
        for d in found {
            let Some(id) = guid_of(&d, AEP_CONTAINER_KEY) else { continue };
            if seen.contains(&id) {
                continue; // the same device over classic and LE
            }
            let live = if le { d.Id().ok().and_then(|aep| live_level(&aep)) } else { None };
            let Some(level) = live.or_else(|| level_of(id)) else { continue };
            seen.push(id);
            let name = d.Name().map(|n| n.to_string()).unwrap_or_default();
            let kind = kind_of(&name, number_of(&d, COD_MAJOR_KEY), number_of(&d, COD_MINOR_KEY));
            out.push(Device {
                name: if name.is_empty() { "Bluetooth device".into() } else { name },
                level,
                label: None,
                kind,
                charging: false,
            });
        }
    }
    out
}

/// Ask a Low Energy device for its battery level right now (the standard Battery Service),
/// instead of the number Windows saved last. None if it has no such service, or Windows keeps
/// it to itself (it does for keyboards and mice).
fn live_level(aep_id: &HSTRING) -> Option<u8> {
    use windows::Devices::Bluetooth::BluetoothCacheMode;
    use windows::Devices::Bluetooth::GenericAttributeProfile::{
        GattCharacteristicUuids, GattCommunicationStatus, GattServiceUuids,
    };
    use windows::Storage::Streams::DataReader;
    let device = BluetoothLEDevice::FromIdAsync(aep_id).ok()?.get().ok()?;
    let level = (|| -> Option<u8> {
        let services = device
            .GetGattServicesForUuidWithCacheModeAsync(GattServiceUuids::Battery().ok()?, BluetoothCacheMode::Uncached)
            .ok()?
            .get()
            .ok()?;
        if services.Status().ok()? != GattCommunicationStatus::Success {
            return None;
        }
        let service = services.Services().ok()?.GetAt(0).ok()?;
        let chars = service
            .GetCharacteristicsForUuidWithCacheModeAsync(GattCharacteristicUuids::BatteryLevel().ok()?, BluetoothCacheMode::Uncached)
            .ok()?
            .get()
            .ok()?;
        let level = (|| -> Option<u8> {
            if chars.Status().ok()? != GattCommunicationStatus::Success {
                return None;
            }
            let c = chars.Characteristics().ok()?.GetAt(0).ok()?;
            let read = c.ReadValueWithCacheModeAsync(BluetoothCacheMode::Uncached).ok()?.get().ok()?;
            if read.Status().ok()? != GattCommunicationStatus::Success {
                return None;
            }
            let reader = DataReader::FromBuffer(&read.Value().ok()?).ok()?;
            reader.ReadByte().ok()
        })();
        let _ = service.Close();
        level
    })();
    let _ = device.Close();
    level.map(|l| l.min(100))
}

/// The battery level Windows has for one physical device: it's on one of the device's driver
/// nodes (they share the container id).
fn level_of(container: GUID) -> Option<u8> {
    let aqs = format!("System.Devices.ContainerId:=\"{{{container:?}}}\"");
    let found = props(&[BATTERY_KEY])
        .and_then(|p| {
            DeviceInformation::FindAllAsyncWithKindAqsFilterAndAdditionalProperties(&HSTRING::from(aqs), &p, DeviceInformationKind::Device)?
                .get()
        })
        .ok()?;
    found.into_iter().find_map(|d| number_of(&d, BATTERY_KEY)).map(|l| l.min(100) as u8)
}

/// From the Bluetooth "class of device" when there is one, otherwise from the name.
fn kind_of(name: &str, major: Option<u32>, minor: Option<u32>) -> Kind {
    match (major, minor) {
        (Some(2), _) => return Kind::Phone,      // phone
        (Some(4), _) => return Kind::Headphones, // audio/video
        (Some(5), Some(m)) => {
            // peripheral: bits 4-5 keyboard/pointing, bits 0-3 joystick/gamepad
            if m & 0x0F == 1 || m & 0x0F == 2 {
                return Kind::Controller;
            }
            if m & 0x30 == 0x10 {
                return Kind::Keyboard;
            }
            if m & 0x30 == 0x20 {
                return Kind::Mouse;
            }
        }
        _ => {}
    }
    let n = name.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| n.contains(w));
    if has(&["iphone", "galaxy", "pixel", "redmi", "oneplus", "phone", "poco", "realme", "vivo", "oppo", "moto"]) {
        Kind::Phone
    } else if has(&["controller", "gamepad", "dualsense", "dualshock", "joy-con", "pro controller"]) {
        Kind::Controller
    } else if has(&["bud", "pods", "head", "ear", "wh-", "wf-", "jbl", "beats", "audio", "speaker", "sound"]) {
        Kind::Headphones
    } else if has(&["mouse", "mx master", "mx anywhere"]) {
        Kind::Mouse
    } else if has(&["keyboard", "keys"]) {
        Kind::Keyboard
    } else {
        Kind::Other
    }
}
