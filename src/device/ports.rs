//! Watches what gets plugged in, and into which physical USB port.

use crate::job::Job;
use crate::win::{from_wide, on_charger};
use std::time::Duration;
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    DIGCF_ALLCLASSES, DIGCF_PRESENT, HDEVINFO, SETUP_DI_REGISTRY_PROPERTY, SP_DEVINFO_DATA,
    SPDRP_DEVICEDESC, SPDRP_FRIENDLYNAME, SPDRP_LOCATION_PATHS, SetupDiDestroyDeviceInfoList,
    SetupDiEnumDeviceInfo, SetupDiGetClassDevsW, SetupDiGetDeviceInstanceIdW,
    SetupDiGetDeviceRegistryPropertyW,
};
use windows::Win32::Storage::FileSystem::GetLogicalDrives;
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CMONITORS};
use windows::core::w;

#[derive(Clone, Debug, PartialEq)]
pub struct UsbDevice {
    pub id: String,
    pub name: String,
    /// The same socket always gives the same path.
    pub port: String,
}

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub ready: bool,
    pub usb: Vec<UsbDevice>,
    /// One bit for each drive letter.
    pub drives: u32,
    pub screens: i32,
    pub charger: Option<bool>,
}

pub fn watch() -> Job<Snapshot, ()> {
    Job::start(|progress| {
        while !progress.stopped() {
            let snapshot = Snapshot {
                ready: true,
                usb: usb_devices(),
                drives: unsafe { GetLogicalDrives() },
                screens: unsafe { GetSystemMetrics(SM_CMONITORS) },
                charger: on_charger(),
            };
            progress.update(|l| *l = snapshot);
            std::thread::sleep(Duration::from_millis(600));
        }
    })
}

pub fn usb_devices() -> Vec<UsbDevice> {
    let mut found = Vec::new();
    unsafe {
        let flags = DIGCF_PRESENT | DIGCF_ALLCLASSES;
        let Ok(set) = SetupDiGetClassDevsW(None, w!("USB"), None, flags) else { return found };
        for index in 0.. {
            let mut info =
                SP_DEVINFO_DATA { cbSize: size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
            if SetupDiEnumDeviceInfo(set, index, &mut info).is_err() {
                break;
            }
            let mut id = [0u16; 512];
            if SetupDiGetDeviceInstanceIdW(set, &info, Some(&mut id), None).is_err() {
                continue;
            }
            let id = from_wide(&id);
            // Skips root hubs, and the separate functions inside one device.
            if !id.starts_with(r"USB\VID_") || id.contains("&MI_") {
                continue;
            }
            let name = property(set, &info, SPDRP_FRIENDLYNAME)
                .or_else(|| property(set, &info, SPDRP_DEVICEDESC))
                .unwrap_or_else(|| "USB device".into());
            let port = property(set, &info, SPDRP_LOCATION_PATHS).unwrap_or_else(|| id.clone());
            found.push(UsbDevice { id, name, port });
        }
        let _ = SetupDiDestroyDeviceInfoList(set);
    }
    found
}

fn property(
    set: HDEVINFO,
    info: &SP_DEVINFO_DATA,
    which: SETUP_DI_REGISTRY_PROPERTY,
) -> Option<String> {
    let mut buf = [0u16; 1024];
    let bytes = bytemuck::cast_slice_mut(&mut buf);
    unsafe { SetupDiGetDeviceRegistryPropertyW(set, info, which, None, Some(bytes), None).ok()? };
    let text = from_wide(&buf);
    (!text.is_empty()).then_some(text)
}

/// `PCIROOT(0)#PCI(1400)#USBROOT(0)#USB(3)#USB(1)` becomes `3.1`.
pub fn short_port(path: &str) -> String {
    let steps: Vec<_> = path
        .split('#')
        .filter_map(|p| p.strip_prefix("USB(")?.strip_suffix(')'))
        .collect();
    if steps.is_empty() { "?".into() } else { steps.join(".") }
}

#[cfg(test)]
mod tests {
    use super::short_port;

    #[test]
    fn port_numbers_come_from_the_location_path() {
        assert_eq!(short_port("PCIROOT(0)#PCI(1400)#USBROOT(0)#USB(3)#USB(1)"), "3.1");
        assert_eq!(short_port("nonsense"), "?");
    }
}
