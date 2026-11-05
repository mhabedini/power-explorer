//! Battery wear and live readings, straight from the battery driver. No admin needed.

use crate::model::{Findings, Outcome, Status};
use crate::win::{GENERIC_READ, GENERIC_WRITE, Handle, from_wide};
use serde::Serialize;
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, SP_DEVICE_INTERFACE_DATA,
    SP_DEVICE_INTERFACE_DETAIL_DATA_W, SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces,
    SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW,
};
use windows::Win32::System::Power::{
    BATTERY_CHARGING, BATTERY_DISCHARGING, BATTERY_INFORMATION, BATTERY_QUERY_INFORMATION,
    BATTERY_QUERY_INFORMATION_LEVEL, BATTERY_STATUS, BATTERY_UNKNOWN_CAPACITY,
    BATTERY_UNKNOWN_RATE, BATTERY_UNKNOWN_VOLTAGE, BATTERY_WAIT_STATUS, BatteryDeviceName,
    BatteryInformation, BatteryManufactureName, GUID_DEVICE_BATTERY,
    IOCTL_BATTERY_QUERY_INFORMATION, IOCTL_BATTERY_QUERY_STATUS, IOCTL_BATTERY_QUERY_TAG,
};

/// Set when capacities are percentages or arbitrary units instead of mWh.
const CAPACITY_RELATIVE: u32 = 0x4000_0000;
/// Clear for an external UPS, which is not what we are after.
const SYSTEM_BATTERY: u32 = 0x8000_0000;

#[derive(Clone, Debug, Default, Serialize)]
pub struct Battery {
    pub name: String,
    pub maker: String,
    pub chemistry: String,
    pub designed_mwh: u32,
    pub full_mwh: u32,
    /// Zero on many laptops means "not reported", not "brand new".
    pub cycles: u32,
    pub relative_units: bool,
    pub live: Live,
}

#[derive(Clone, Copy, Debug, Default, Serialize, PartialEq)]
pub struct Live {
    pub charge_mwh: Option<u32>,
    pub millivolts: Option<u32>,
    /// Positive while charging, negative while draining.
    pub milliwatts: Option<i32>,
    pub charging: bool,
    pub discharging: bool,
}

impl Battery {
    /// Share of the original capacity that is left, in percent.
    pub fn health(&self) -> Option<f32> {
        (self.designed_mwh > 0 && self.full_mwh > 0)
            .then(|| self.full_mwh as f32 / self.designed_mwh as f32 * 100.0)
    }

    pub fn percent(&self) -> Option<f32> {
        let charge = self.live.charge_mwh?;
        (self.full_mwh > 0).then(|| (charge as f32 / self.full_mwh as f32 * 100.0).min(100.0))
    }
}

pub fn read() -> Vec<Battery> {
    interface_paths().iter().filter_map(|path| read_one(path)).collect()
}

fn read_one(path: &str) -> Option<Battery> {
    let device = Handle::open(path, GENERIC_READ | GENERIC_WRITE).ok()?;
    let mut tag = [0u8; 4];
    device.ioctl(IOCTL_BATTERY_QUERY_TAG, &0u32.to_ne_bytes(), &mut tag).ok()?;
    let tag = u32::from_ne_bytes(tag);
    if tag == 0 {
        return None; // Empty bay.
    }

    let mut info = BATTERY_INFORMATION::default();
    query(&device, tag, BatteryInformation, as_bytes_mut(&mut info))?;
    if info.Capabilities & SYSTEM_BATTERY == 0 {
        return None;
    }
    let text = |level| {
        let mut buf = [0u16; 128];
        query(&device, tag, level, bytemuck::cast_slice_mut(&mut buf));
        from_wide(&buf)
    };
    let known = |v: u32| if v == BATTERY_UNKNOWN_CAPACITY { 0 } else { v };
    Some(Battery {
        name: text(BatteryDeviceName),
        maker: text(BatteryManufactureName),
        chemistry: String::from_utf8_lossy(&info.Chemistry).trim_matches(['\0', ' ']).to_owned(),
        designed_mwh: known(info.DesignedCapacity),
        full_mwh: known(info.FullChargedCapacity),
        cycles: info.CycleCount,
        relative_units: info.Capabilities & CAPACITY_RELATIVE != 0,
        live: live(&device, tag).unwrap_or_default(),
    })
}

fn query(
    device: &Handle,
    tag: u32,
    level: BATTERY_QUERY_INFORMATION_LEVEL,
    out: &mut [u8],
) -> Option<u32> {
    let request = BATTERY_QUERY_INFORMATION { BatteryTag: tag, InformationLevel: level, AtRate: 0 };
    device.ioctl(IOCTL_BATTERY_QUERY_INFORMATION, as_bytes(&request), out).ok()
}

fn live(device: &Handle, tag: u32) -> Option<Live> {
    let request = BATTERY_WAIT_STATUS { BatteryTag: tag, ..Default::default() };
    let mut status = BATTERY_STATUS::default();
    device.ioctl(IOCTL_BATTERY_QUERY_STATUS, as_bytes(&request), as_bytes_mut(&mut status)).ok()?;
    let known_rate = status.Rate as u32 != BATTERY_UNKNOWN_RATE;
    Some(Live {
        charge_mwh: (status.Capacity != BATTERY_UNKNOWN_CAPACITY).then_some(status.Capacity),
        millivolts: (status.Voltage != BATTERY_UNKNOWN_VOLTAGE).then_some(status.Voltage),
        milliwatts: known_rate.then_some(status.Rate),
        charging: status.PowerState & BATTERY_CHARGING != 0,
        discharging: status.PowerState & BATTERY_DISCHARGING != 0,
    })
}

// These Win32 structs are plain integers with no padding.
fn as_bytes<T: Copy>(value: &T) -> &[u8] {
    unsafe { std::slice::from_raw_parts((&raw const *value).cast(), size_of::<T>()) }
}
fn as_bytes_mut<T: Copy>(value: &mut T) -> &mut [u8] {
    unsafe { std::slice::from_raw_parts_mut((&raw mut *value).cast(), size_of::<T>()) }
}

fn interface_paths() -> Vec<String> {
    let mut paths = Vec::new();
    unsafe {
        let flags = DIGCF_PRESENT | DIGCF_DEVICEINTERFACE;
        let Ok(set) = SetupDiGetClassDevsW(Some(&GUID_DEVICE_BATTERY), None, None, flags) else {
            return paths;
        };
        for index in 0.. {
            let mut interface = SP_DEVICE_INTERFACE_DATA {
                cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
                ..Default::default()
            };
            if SetupDiEnumDeviceInterfaces(set, None, &GUID_DEVICE_BATTERY, index, &mut interface)
                .is_err()
            {
                break;
            }
            // u32 storage keeps the header aligned; the path follows its 4-byte size field.
            let mut buf = [0u32; 512];
            let detail = buf.as_mut_ptr().cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
            (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            let size = size_of_val(&buf) as u32;
            if SetupDiGetDeviceInterfaceDetailW(set, &interface, Some(detail), size, None, None)
                .is_ok()
            {
                let chars: &[u16] = bytemuck::cast_slice(&buf[1..]);
                paths.push(from_wide(chars));
            }
        }
        let _ = SetupDiDestroyDeviceInfoList(set);
    }
    paths
}

pub fn outcome(batteries: &[Battery], portable: bool) -> Outcome {
    if batteries.is_empty() && !portable {
        return Outcome::new(Status::Skipped, "This is a desktop computer, so it has no battery.");
    }
    if batteries.is_empty() {
        return Outcome::new(
            Status::Fail,
            "No battery detected. It is missing, dead, or disconnected.",
        );
    }
    let mut findings = Findings::default();
    let mut good = Vec::new();
    for b in batteries {
        match b.health() {
            None => findings.warn("The battery does not report its capacity. Run the drain test."),
            Some(h) if h < 50.0 => findings.fail(format!(
                "Battery holds only {h:.0}% of its original charge. Budget for a replacement."
            )),
            Some(h) if h < 75.0 => findings
                .warn(format!("Battery holds {h:.0}% of its original charge, so expect shorter runtime.")),
            Some(h) => good.push(format!("Battery holds {:.0}% of its original charge.", h.min(100.0))),
        }
        if b.cycles > 800 {
            findings.warn(format!("It has been through {} charge cycles.", b.cycles));
        }
    }
    let mut outcome = findings.outcome(good.join(" "));
    for b in batteries {
        outcome = outcome
            .detail("Battery", format!("{} {}", b.maker, b.name).trim())
            .detail("Original capacity", capacity(b, b.designed_mwh))
            .detail("Capacity now", capacity(b, b.full_mwh))
            .detail("Charge cycles", cycles(b));
    }
    outcome
}

pub fn capacity(b: &Battery, value: u32) -> String {
    match (value, b.relative_units) {
        (0, _) => "not reported".into(),
        (v, true) => format!("{v} (relative units)"),
        (v, false) => format!("{:.1} Wh", v as f32 / 1000.0),
    }
}

pub fn cycles(b: &Battery) -> String {
    if b.cycles == 0 { "not reported".into() } else { b.cycles.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn battery(designed: u32, full: u32, cycles: u32) -> Battery {
        Battery { designed_mwh: designed, full_mwh: full, cycles, ..Default::default() }
    }

    #[test]
    fn wear_sets_the_status() {
        let outcome = |b: &[Battery]| outcome(b, true);
        assert_eq!(outcome(&[battery(50_000, 46_000, 120)]).status, Status::Pass);
        assert_eq!(outcome(&[battery(50_000, 32_000, 400)]).status, Status::Warn);
        assert_eq!(outcome(&[battery(50_000, 20_000, 900)]).status, Status::Fail);
        assert_eq!(outcome(&[battery(0, 0, 0)]).status, Status::Warn);
        assert_eq!(outcome(&[]).status, Status::Fail);
    }

    #[test]
    fn only_a_laptop_needs_a_battery() {
        assert_eq!(outcome(&[], false).status, Status::Skipped);
        assert_eq!(outcome(&[], true).status, Status::Fail);
    }

    #[test]
    fn a_new_battery_can_exceed_its_design() {
        assert!(outcome(&[battery(50_000, 52_000, 0)], true).summary.contains("100%"));
    }
}
