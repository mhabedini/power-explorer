//! What the laptop is made of, so it can be compared with the seller's advert.

use super::wmi::{RowExt, Wmi};
use crate::model::{Findings, Outcome};
use crate::win::{from_wide, is_portable, memory, reg_string, reg_subkeys, reg_u64, wide};
use serde::Serialize;
use windows::Win32::Graphics::Gdi::{
    DEVMODEW, DISPLAY_DEVICE_ATTACHED_TO_DESKTOP, DISPLAY_DEVICEW, ENUM_CURRENT_SETTINGS,
    EnumDisplayDevicesW, EnumDisplaySettingsW,
};
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_MAXIMUMTOUCHES};
use windows::core::PCWSTR;

#[derive(Clone, Debug, Default, Serialize)]
pub struct Specs {
    pub maker: String,
    pub model: String,
    pub serial: String,
    pub is_laptop: bool,
    pub bios: String,
    pub bios_date: String,
    pub cpu: String,
    pub cores: u64,
    pub threads: u64,
    pub ram_bytes: u64,
    pub ram_slots: u64,
    pub ram_sticks: Vec<RamStick>,
    pub gpus: Vec<Gpu>,
    pub windows: String,
    pub windows_installed: String,
    pub panels: Vec<Panel>,
    pub modes: Vec<Mode>,
    pub faulty_devices: Vec<(String, u64)>,
    pub cameras: Vec<String>,
    pub fingerprint: bool,
    pub touch_points: i32,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct RamStick {
    pub slot: String,
    pub bytes: u64,
    pub kind: &'static str,
    pub mts: u64,
    pub maker: String,
    pub part: String,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Gpu {
    pub name: String,
    pub vram_bytes: u64,
    pub driver: String,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Panel {
    pub name: String,
    pub built_in: bool,
    pub inches: f32,
    pub year: u64,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Mode {
    pub width: u32,
    pub height: u32,
    pub hertz: u32,
}

pub fn read() -> Specs {
    let mut s = Specs {
        ram_bytes: memory().0,
        touch_points: unsafe { GetSystemMetrics(SM_MAXIMUMTOUCHES) },
        modes: modes(),
        gpus: gpus(),
        ..Default::default()
    };
    if let Some(w) = Wmi::cimv2() {
        let pc = w.first("SELECT Manufacturer, Model, PCSystemType FROM Win32_ComputerSystem");
        s.maker = pc.text("Manufacturer");
        s.model = pc.text("Model");
        let product = w.first("SELECT Version FROM Win32_ComputerSystemProduct");
        // Lenovo puts a type number in Model and the name people know in Version.
        if s.maker.eq_ignore_ascii_case("lenovo") && product.text("Version").contains(' ') {
            s.model = format!("{} ({})", product.text("Version"), s.model);
        }
        let case = w.first("SELECT ChassisTypes FROM Win32_SystemEnclosure");
        let portable = match case.get("ChassisTypes") {
            Some(wmi::Variant::Array(kinds)) => kinds.iter().any(|k| {
                matches!(k, wmi::Variant::UI2(8..=11 | 14 | 30..=32))
                    || matches!(k, wmi::Variant::I4(8..=11 | 14 | 30..=32))
            }),
            _ => false,
        };
        s.is_laptop = portable || is_portable();

        let bios = w.first("SELECT SerialNumber, SMBIOSBIOSVersion, ReleaseDate FROM Win32_BIOS");
        s.serial = bios.text("SerialNumber");
        s.bios = bios.text("SMBIOSBIOSVersion");
        s.bios_date = cim_date(&bios.text("ReleaseDate"));

        let cpu = w.first("SELECT Name, NumberOfCores, NumberOfLogicalProcessors FROM Win32_Processor");
        s.cpu = cpu.text("Name");
        s.cores = cpu.num("NumberOfCores").unwrap_or(0);
        s.threads = cpu.num("NumberOfLogicalProcessors").unwrap_or(0);

        s.ram_slots = w
            .query("SELECT MemoryDevices FROM Win32_PhysicalMemoryArray")
            .iter()
            .filter_map(|r| r.num("MemoryDevices"))
            .sum();
        s.ram_sticks = w
            .query("SELECT * FROM Win32_PhysicalMemory")
            .iter()
            .map(|r| RamStick {
                slot: r.text("DeviceLocator"),
                bytes: r.num("Capacity").unwrap_or(0),
                kind: ram_kind(r.num("SMBIOSMemoryType").unwrap_or(0)),
                mts: r.num("ConfiguredClockSpeed").or(r.num("Speed")).unwrap_or(0),
                maker: r.text("Manufacturer"),
                part: r.text("PartNumber"),
            })
            .collect();

        let os = w.first("SELECT Caption, BuildNumber, InstallDate FROM Win32_OperatingSystem");
        s.windows = format!(
            "{} (build {})",
            os.text("Caption").trim_start_matches("Microsoft "),
            os.text("BuildNumber")
        );
        s.windows_installed = cim_date(&os.text("InstallDate"));

        // 22 is "disabled by the user", 45 is "not plugged in". Neither is a fault.
        s.faulty_devices = w
            .query("SELECT Name, ConfigManagerErrorCode FROM Win32_PnPEntity WHERE ConfigManagerErrorCode <> 0")
            .iter()
            .filter_map(|r| Some((r.text("Name"), r.num("ConfigManagerErrorCode")?)))
            .filter(|(_, code)| !matches!(code, 22 | 45))
            .map(|(name, code)| (if name.is_empty() { "Unknown device".into() } else { name }, code))
            .collect();
        s.cameras = w
            .query("SELECT Name FROM Win32_PnPEntity WHERE PNPClass = 'Camera' OR PNPClass = 'Image'")
            .iter()
            .map(|r| r.text("Name"))
            .collect();
        s.fingerprint =
            !w.query("SELECT Name FROM Win32_PnPEntity WHERE PNPClass = 'Biometric'").is_empty();
    }
    s.panels = panels();
    s
}

/// Turns a CIM date such as `20240131…` or an already converted one into `2024-01-31`.
fn cim_date(raw: &str) -> String {
    match raw.get(..8) {
        Some(d) if d.bytes().all(|b| b.is_ascii_digit()) => {
            format!("{}-{}-{}", &d[..4], &d[4..6], &d[6..8])
        }
        _ => raw.get(..10).unwrap_or(raw).to_owned(),
    }
}

fn ram_kind(code: u64) -> &'static str {
    match code {
        24 => "DDR3",
        26 => "DDR4",
        27 => "LPDDR",
        28 => "LPDDR2",
        29 => "LPDDR3",
        30 => "LPDDR4",
        34 => "DDR5",
        35 => "LPDDR5",
        _ => "RAM",
    }
}

/// From the registry, because WMI cannot express more than 4 GB of video memory.
pub fn gpus() -> Vec<Gpu> {
    const CLASS: &str =
        r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
    let mut found: Vec<Gpu> = Vec::new();
    for key in reg_subkeys(CLASS).iter().filter(|k| k.starts_with('0')) {
        let path = format!(r"{CLASS}\{key}");
        let Some(name) = reg_string(&path, "DriverDesc") else { continue };
        // Virtual displays have no PCI address.
        let is_pci = reg_string(&path, "MatchingDeviceId")
            .is_some_and(|id| id.to_ascii_lowercase().starts_with("pci\\"));
        if !is_pci || found.iter().any(|g| g.name == name) {
            continue;
        }
        found.push(Gpu {
            name,
            vram_bytes: reg_u64(&path, "HardwareInformation.qwMemorySize").unwrap_or(0),
            driver: reg_string(&path, "DriverVersion").unwrap_or_default(),
        });
    }
    found
}

fn panels() -> Vec<Panel> {
    let Some(w) = Wmi::open("ROOT\\WMI") else { return Vec::new() };
    let sizes = w.query("SELECT * FROM WmiMonitorBasicDisplayParams");
    let links = w.query("SELECT * FROM WmiMonitorConnectionParams");
    w.query("SELECT * FROM WmiMonitorID")
        .iter()
        .map(|m| {
            let id = m.text("InstanceName");
            let size = sizes.iter().find(|r| r.text("InstanceName") == id);
            let link = links.iter().find(|r| r.text("InstanceName") == id);
            let cm = |k| size.and_then(|r| r.num(k)).unwrap_or(0) as f32;
            let diagonal = cm("MaxHorizontalImageSize").hypot(cm("MaxVerticalImageSize")) / 2.54;
            let output = link.and_then(|r| r.num("VideoOutputTechnology"));
            let name = m.char_array("UserFriendlyName");
            Panel {
                name: if name.is_empty() {
                    format!("{} {}", m.char_array("ManufacturerName"), m.char_array("ProductCodeID"))
                } else {
                    name
                },
                // LVDS, embedded DisplayPort, embedded UDI, "internal".
                built_in: matches!(output, Some(6 | 11 | 13 | 0x8000_0000)),
                inches: diagonal,
                year: m.num("YearOfManufacture").unwrap_or(0),
            }
        })
        .collect()
}

fn modes() -> Vec<Mode> {
    let mut found = Vec::new();
    for index in 0.. {
        let mut device =
            DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
        if !unsafe { EnumDisplayDevicesW(PCWSTR::null(), index, &mut device, 0) }.as_bool() {
            break;
        }
        if !device.StateFlags.contains(DISPLAY_DEVICE_ATTACHED_TO_DESKTOP) {
            continue;
        }
        let name = wide(&from_wide(&device.DeviceName));
        let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
        let ok = unsafe {
            EnumDisplaySettingsW(PCWSTR(name.as_ptr()), ENUM_CURRENT_SETTINGS, &mut mode)
        };
        if ok.as_bool() {
            found.push(Mode {
                width: mode.dmPelsWidth,
                height: mode.dmPelsHeight,
                hertz: mode.dmDisplayFrequency,
            });
        }
    }
    found
}

/// Memory is sold in powers of two, and Windows reports slightly less than is fitted.
pub fn ram_size(bytes: u64) -> String {
    format!("{:.0} GB", bytes as f64 / (1u64 << 30) as f64)
}

impl Specs {
    pub fn title(&self) -> String {
        format!("{} {}", self.maker, self.model).trim().to_owned()
    }

    pub fn fitted_ram(&self) -> u64 {
        let sticks: u64 = self.ram_sticks.iter().map(|s| s.bytes).sum();
        if sticks > 0 { sticks } else { self.ram_bytes }
    }

    pub fn rows(&self) -> Vec<(&'static str, String)> {
        let mut rows = vec![
            ("Model", self.title()),
            ("Serial number", blank(&self.serial)),
            ("Processor", format!("{}, {} cores, {} threads", self.cpu, self.cores, self.threads)),
            ("Memory", ram_size(self.fitted_ram())),
        ];
        for s in &self.ram_sticks {
            rows.push((
                "Memory stick",
                format!("{}: {} {} {} MT/s {} {}", s.slot, ram_size(s.bytes), s.kind, s.mts, s.maker, s.part)
                    .trim()
                    .to_owned(),
            ));
        }
        if self.ram_slots > 0 {
            rows.push(("Memory slots", format!("{} of {} used", self.ram_sticks.len(), self.ram_slots)));
        }
        for g in &self.gpus {
            let text = if g.vram_bytes > 0 {
                format!("{}, {} video memory", g.name, ram_size(g.vram_bytes))
            } else {
                g.name.clone()
            };
            rows.push(("Graphics", text));
        }
        for p in &self.panels {
            let place = if p.built_in { "built in" } else { "external" };
            let size = if p.inches > 1.0 { format!(" {:.1}\"", p.inches) } else { String::new() };
            let name = format!("{}{size}", p.name);
            rows.push(("Screen", format!("{name}, {place}, made in {}", p.year)));
        }
        for m in &self.modes {
            rows.push(("Resolution", format!("{} × {} at {} Hz", m.width, m.height, m.hertz)));
        }
        rows.push(("Windows", self.windows.clone()));
        rows.push(("Windows installed", self.windows_installed.clone()));
        rows.push(("BIOS", format!("{} from {}", self.bios, self.bios_date)));
        rows
    }

    pub fn outcome(&self) -> Outcome {
        let mut findings = Findings::default();
        if !self.faulty_devices.is_empty() {
            // 28 is "no driver installed", normal after a fresh Windows install.
            let missing = self.faulty_devices.iter().filter(|(_, code)| *code == 28).count();
            let mut broken: Vec<_> = self
                .faulty_devices
                .iter()
                .filter(|(_, code)| *code != 28)
                .map(|(name, _)| name.as_str())
                .collect();
            broken.dedup();
            if !broken.is_empty() {
                findings.warn(format!("Windows reports a fault in: {}.", broken.join(", ")));
            }
            if missing > 0 {
                findings.warn(if missing == 1 {
                    "1 part has no driver, so it cannot be tested yet.".to_owned()
                } else {
                    format!("{missing} parts have no driver, so they cannot be tested yet.")
                });
            }
        }
        if self.ram_bytes > 0 && self.fitted_ram() < 7 << 30 {
            findings.warn("Less than 8 GB of memory is tight for Windows.");
        }
        let mut outcome = findings.outcome(format!(
            "{} with {} of memory. Compare this with the advert.",
            self.cpu,
            ram_size(self.fitted_ram())
        ));
        for (k, v) in self.rows() {
            outcome = outcome.detail(k, v);
        }
        for (name, code) in &self.faulty_devices {
            outcome = outcome.detail("Device problem", format!("{name} (code {code})"));
        }
        outcome
    }
}

fn blank(s: &str) -> String {
    if s.is_empty() { "not set".into() } else { s.to_owned() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_from_either_format() {
        assert_eq!(cim_date("20240131000000.000000+000"), "2024-01-31");
        assert_eq!(cim_date("2024-01-31T00:00:00Z"), "2024-01-31");
        assert_eq!(cim_date(""), "");
    }
}
