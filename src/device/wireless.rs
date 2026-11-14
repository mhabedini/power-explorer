//! Real Wi-Fi and Bluetooth scans, which prove that the antennas work.

use crate::job::{Job, Progress};
use crate::model::{Findings, Outcome};
use crate::win::from_wide;
use std::time::Duration;
use windows::Win32::Devices::Bluetooth::{
    BLUETOOTH_DEVICE_INFO, BLUETOOTH_DEVICE_SEARCH_PARAMS, BLUETOOTH_FIND_RADIO_PARAMS,
    BluetoothFindDeviceClose, BluetoothFindFirstDevice, BluetoothFindFirstRadio,
    BluetoothFindNextDevice, BluetoothFindRadioClose,
};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::NetworkManagement::WiFi::{
    WLAN_BSS_LIST, WLAN_INTERFACE_INFO_LIST, WlanCloseHandle, WlanEnumInterfaces, WlanFreeMemory,
    WlanGetNetworkBssList, WlanOpenHandle, WlanScan, dot11_BSS_type_any,
};

#[derive(Clone, Debug, Default)]
pub struct Network {
    pub name: String,
    pub dbm: i32,
    pub band: &'static str,
}

#[derive(Clone, Debug, Default)]
pub struct Scan {
    pub stage: &'static str,
    pub adapter: Option<String>,
    /// Windows 11 hides networks from apps while location access is off.
    pub blocked: bool,
    pub networks: Vec<Network>,
    pub bluetooth: bool,
    pub nearby: usize,
}

pub fn scan() -> Job<Scan, Scan> {
    Job::start(|progress: &Progress<Scan>| {
        let mut s = Scan::default();
        progress.update(|l| l.stage = "Looking for Wi-Fi networks");
        unsafe { wifi(&mut s) };
        s.stage = "Looking for Bluetooth devices";
        progress.update(|l| *l = s.clone());
        unsafe { bluetooth(&mut s) };
        s
    })
}

unsafe fn wifi(s: &mut Scan) {
    let (mut version, mut client) = (0u32, HANDLE::default());
    unsafe {
        if WlanOpenHandle(2, None, &mut version, &mut client) != 0 {
            return; // The service is off, as it is on machines with no adapter.
        }
        let mut list: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
        if WlanEnumInterfaces(client, None, &mut list) == 0 && !list.is_null() {
            let first = (&raw const (*list).InterfaceInfo).cast();
            let adapters: &[windows::Win32::NetworkManagement::WiFi::WLAN_INTERFACE_INFO] =
                std::slice::from_raw_parts(first, (*list).dwNumberOfItems as usize);
            for adapter in adapters {
                s.adapter.get_or_insert(from_wide(&adapter.strInterfaceDescription));
                WlanScan(client, &adapter.InterfaceGuid, None, None, None);
            }
            if !adapters.is_empty() {
                // Drivers are required to finish a scan within four seconds.
                std::thread::sleep(Duration::from_millis(4200));
            }
            for adapter in adapters {
                let mut found: *mut WLAN_BSS_LIST = std::ptr::null_mut();
                let status = WlanGetNetworkBssList(
                    client,
                    &adapter.InterfaceGuid,
                    None,
                    dot11_BSS_type_any,
                    false,
                    None,
                    &mut found,
                );
                const ACCESS_DENIED: u32 = 5;
                s.blocked |= status == ACCESS_DENIED;
                if status != 0 || found.is_null() {
                    continue;
                }
                let first: *const windows::Win32::NetworkManagement::WiFi::WLAN_BSS_ENTRY =
                    (&raw const (*found).wlanBssEntries).cast();
                for i in 0..(*found).dwNumberOfItems as usize {
                    let entry = &*first.add(i);
                    let length = (entry.dot11Ssid.uSSIDLength as usize).min(32);
                    s.networks.push(Network {
                        name: String::from_utf8_lossy(&entry.dot11Ssid.ucSSID[..length]).into(),
                        dbm: entry.lRssi,
                        band: band(entry.ulChCenterFrequency),
                    });
                }
                WlanFreeMemory(found.cast());
            }
            WlanFreeMemory(list.cast());
        }
        WlanCloseHandle(client, None);
    }
    s.networks.sort_by_key(|n| -n.dbm);
}

fn band(kilohertz: u32) -> &'static str {
    match kilohertz / 1000 {
        ..3000 => "2.4 GHz",
        3000..5925 => "5 GHz",
        _ => "6 GHz",
    }
}

unsafe fn bluetooth(s: &mut Scan) {
    unsafe {
        let params = BLUETOOTH_FIND_RADIO_PARAMS {
            dwSize: size_of::<BLUETOOTH_FIND_RADIO_PARAMS>() as u32,
        };
        let mut radio = HANDLE::default();
        let Ok(find) = BluetoothFindFirstRadio(&params, &mut radio) else { return };
        let _ = BluetoothFindRadioClose(find);
        s.bluetooth = true;

        let search = BLUETOOTH_DEVICE_SEARCH_PARAMS {
            dwSize: size_of::<BLUETOOTH_DEVICE_SEARCH_PARAMS>() as u32,
            fReturnUnknown: true.into(),
            fIssueInquiry: true.into(),
            cTimeoutMultiplier: 4, // Units of 1.28 seconds.
            hRadio: radio,
            ..Default::default()
        };
        let mut device = BLUETOOTH_DEVICE_INFO {
            dwSize: size_of::<BLUETOOTH_DEVICE_INFO>() as u32,
            ..Default::default()
        };
        if let Ok(find) = BluetoothFindFirstDevice(&search, &mut device) {
            s.nearby = 1;
            while BluetoothFindNextDevice(find, &mut device).is_ok() {
                s.nearby += 1;
            }
            let _ = BluetoothFindDeviceClose(find);
        }
        let _ = CloseHandle(radio);
    }
}

impl Scan {
    pub fn bands(&self) -> String {
        let mut bands: Vec<_> = self.networks.iter().map(|n| n.band).collect();
        bands.sort_unstable();
        bands.dedup();
        bands.join(", ")
    }

    /// Network names stay out of this, because the outcome goes into the saved report.
    pub fn outcome(&self) -> Outcome {
        let mut f = Findings::default();
        match (&self.adapter, self.networks.first()) {
            (None, _) => f.fail("No Wi-Fi adapter found. It is missing, dead, or has no driver."),
            (Some(_), _) if self.blocked => {
                f.warn("Windows location access is off, so Wi-Fi networks could not be listed.")
            }
            (Some(_), None) => {
                f.warn("Wi-Fi found no networks. Check with a phone whether there are any here.")
            }
            (Some(_), Some(best)) if best.dbm < -80 => f.warn(format!(
                "Wi-Fi reception is very weak ({} dBm at best). An antenna may be loose.",
                best.dbm
            )),
            _ => {}
        }
        if !self.bluetooth {
            f.warn("Bluetooth is off or missing.");
        }
        let best = self.networks.first().map_or(0, |n| n.dbm);
        f.outcome(format!(
            "Wi-Fi sees {} networks, the strongest at {best} dBm. Bluetooth works.",
            self.networks.len()
        ))
        .detail("Wi-Fi adapter", self.adapter.clone().unwrap_or_else(|| "none".into()))
        .detail("Networks seen", self.networks.len().to_string())
        .detail("Bands", self.bands())
        .detail("Bluetooth", if self.bluetooth { "on" } else { "not available" })
        .detail("Bluetooth devices nearby", self.nearby.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Status;

    #[test]
    fn scan_results_are_judged() {
        let net = |dbm| Network { name: "x".into(), dbm, band: "5 GHz" };
        let good = Scan {
            adapter: Some("AX201".into()),
            networks: vec![net(-50)],
            bluetooth: true,
            ..Default::default()
        };
        assert_eq!(good.outcome().status, Status::Pass);
        assert_eq!(Scan { networks: vec![net(-88)], ..good.clone() }.outcome().status, Status::Warn);
        assert_eq!(Scan { networks: vec![], ..good.clone() }.outcome().status, Status::Warn);
        assert_eq!(Scan { adapter: None, ..good }.outcome().status, Status::Fail);
    }

    #[test]
    fn bands_by_frequency() {
        assert_eq!((band(2_437_000), band(5_180_000), band(6_115_000)), ("2.4 GHz", "5 GHz", "6 GHz"));
    }
}
