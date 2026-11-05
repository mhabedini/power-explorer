//! Drive identity and SMART health.

use crate::model::{Findings, Outcome, Status};
use crate::win::{GENERIC_READ, GENERIC_WRITE, Handle};
use serde::Serialize;
use windows::Win32::System::Ioctl::{
    IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, IOCTL_STORAGE_PREDICT_FAILURE, IOCTL_STORAGE_QUERY_PROPERTY,
    SMART_RCV_DRIVE_DATA,
};

const BUS_USB: u32 = 7;
const BUS_SD: u32 = 12;
const BUS_MMC: u32 = 13;
const BUS_VIRTUAL: u32 = 14;
const BUS_FILE_BACKED: u32 = 15;
const BUS_NVME: u32 = 17;

#[derive(Clone, Debug, Default, Serialize)]
pub struct Drive {
    pub index: u32,
    pub model: String,
    pub serial: String,
    pub bytes: u64,
    pub bus: &'static str,
    pub external: bool,
    pub spinning: bool,
    pub health: Option<Health>,
    pub needs_admin: bool,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Health {
    /// The drive itself says it is failing.
    pub failing: bool,
    /// Percent of rated write life used up. Can pass 100.
    pub wear: Option<u32>,
    pub hours: Option<u64>,
    pub power_cycles: Option<u64>,
    pub written_bytes: Option<u64>,
    pub celsius: Option<i32>,
    /// Sectors already swapped for spares.
    pub reallocated: Option<u64>,
    /// Sectors the drive can no longer read.
    pub unreadable: Option<u64>,
    /// NVMe: errors that reached the data.
    pub media_errors: Option<u64>,
    /// NVMe: spare blocks left, and the level at which the maker says to worry.
    pub spare: Option<(u32, u32)>,
}

pub fn read() -> Vec<Drive> {
    (0..16).filter_map(read_one).collect()
}

fn read_one(index: u32) -> Option<Drive> {
    let path = format!(r"\\.\PhysicalDrive{index}");
    // Asking for no access rights works without admin and is enough for identity.
    let plain = Handle::open(&path, 0).ok()?;

    let mut buf = [0u8; 1024];
    plain.ioctl(IOCTL_STORAGE_QUERY_PROPERTY, &property_query(0), &mut buf).ok()?;
    let text = |offset_at: usize| {
        let offset = u32_at(&buf, offset_at) as usize;
        if offset == 0 || offset >= buf.len() {
            return String::new();
        }
        let end = buf[offset..].iter().position(|&b| b == 0).map_or(buf.len(), |n| offset + n);
        String::from_utf8_lossy(&buf[offset..end]).trim().to_owned()
    };
    // STORAGE_DEVICE_DESCRIPTOR field offsets.
    let (vendor, product, serial) = (text(12), text(16), text(24));
    let bus = u32_at(&buf, 28);
    if matches!(bus, BUS_VIRTUAL | BUS_FILE_BACKED) {
        return None;
    }

    let mut geometry = [0u8; 256];
    let bytes = match plain.ioctl(IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, &[], &mut geometry) {
        Ok(_) => u64_at(&geometry, 24),
        Err(_) => 0, // Card reader with no card in it.
    };
    let mut seek = [0u8; 16];
    let spinning = plain.ioctl(IOCTL_STORAGE_QUERY_PROPERTY, &property_query(7), &mut seek).is_ok()
        && seek[8] != 0;

    let external = matches!(bus, BUS_USB | BUS_SD);
    let raw = Handle::open(&path, GENERIC_READ | GENERIC_WRITE).ok();
    let health = if external {
        None
    } else if bus == BUS_NVME {
        raw.as_ref().and_then(nvme_health).or_else(|| nvme_health(&plain))
    } else {
        raw.as_ref().and_then(ata_smart).or_else(|| predict_failure(&plain))
    };

    Some(Drive {
        index,
        model: format!("{vendor} {product}").trim().to_owned(),
        serial,
        bytes,
        bus: match bus {
            3 => "ATA",
            8 => "RAID",
            11 => "SATA",
            BUS_USB => "USB",
            BUS_SD => "SD card",
            BUS_MMC => "eMMC",
            BUS_NVME => "NVMe",
            _ => "Other",
        },
        external,
        spinning,
        needs_admin: health.is_none() && raw.is_none() && !external,
        health,
    })
}

fn property_query(id: u32) -> [u8; 12] {
    let mut q = [0u8; 12];
    q[..4].copy_from_slice(&id.to_le_bytes());
    q
}

/// NVMe SMART / Health Information, log page 2.
fn nvme_health(drive: &Handle) -> Option<Health> {
    const HEADER: usize = 8;
    const PROTOCOL: usize = 40;
    const LOG: usize = 512;
    let mut buf = [0u8; HEADER + PROTOCOL + LOG];
    let request: [u32; 8] = [
        50, // StorageDeviceProtocolSpecificProperty
        0,  // PropertyStandardQuery
        3,  // ProtocolTypeNvme
        2,  // NVMeDataTypeLogPage
        2,  // Health information log
        0,
        PROTOCOL as u32,
        LOG as u32,
    ];
    buf[..32].copy_from_slice(bytemuck::cast_slice(&request));
    let input = buf;
    drive.ioctl(IOCTL_STORAGE_QUERY_PROPERTY, &input, &mut buf).ok()?;
    let start = HEADER + u32_at(&buf, HEADER + 16) as usize;
    parse_nvme(buf.get(start..start + LOG)?)
}

fn parse_nvme(log: &[u8]) -> Option<Health> {
    let kelvin = u16::from_le_bytes([log[1], log[2]]) as i32;
    // A driver that does not support the query can return success with an empty page.
    if kelvin == 0 && log[3] == 0 {
        return None;
    }
    Some(Health {
        failing: log[0] & 0b1_1101 != 0, // Every warning bit but temperature.
        wear: Some(log[5] as u32),
        spare: Some((log[3] as u32, log[4] as u32)),
        celsius: (kelvin > 0).then_some(kelvin - 273),
        written_bytes: Some(u64_at(log, 48).saturating_mul(512_000)),
        power_cycles: Some(u64_at(log, 112)),
        hours: Some(u64_at(log, 128)),
        media_errors: Some(u64_at(log, 160)),
        ..Default::default()
    })
}

/// Classic ATA SMART READ DATA. Needs admin.
fn ata_smart(drive: &Handle) -> Option<Health> {
    let mut request = [0u8; 33]; // SENDCMDINPARAMS
    request[..4].copy_from_slice(&512u32.to_le_bytes());
    // Features 0xD0 (read data), count, sector, cylinder signature 4F/C2, head, command 0xB0.
    request[4..11].copy_from_slice(&[0xD0, 1, 1, 0x4F, 0xC2, 0xA0, 0xB0]);
    let mut out = [0u8; 16 + 512]; // SENDCMDOUTPARAMS header, then the sector.
    drive.ioctl(SMART_RCV_DRIVE_DATA, &request, &mut out).ok()?;
    parse_ata(&out[16..], false)
}

/// The same table, through a query that some drivers allow without admin.
fn predict_failure(drive: &Handle) -> Option<Health> {
    let mut out = [0u8; 516];
    drive.ioctl(IOCTL_STORAGE_PREDICT_FAILURE, &[], &mut out).ok()?;
    parse_ata(&out[4..], u32_at(&out, 0) != 0)
}

fn parse_ata(sector: &[u8], failing: bool) -> Option<Health> {
    let mut h = Health { failing, ..Default::default() };
    let mut found = false;
    for entry in sector.get(2..362)?.chunks_exact(12) {
        let (id, value) = (entry[0], entry[3] as u32);
        if id == 0 {
            continue;
        }
        found = true;
        let mut raw = [0u8; 8];
        raw[..6].copy_from_slice(&entry[5..11]);
        let raw = u64::from_le_bytes(raw);
        let low = raw & 0xFFFF_FFFF;
        match id {
            5 => h.reallocated = Some(low),
            9 => h.hours = Some(low & 0xFF_FFFF), // Top bytes hold minutes on some makes.
            12 => h.power_cycles = Some(low),
            194 => h.celsius = Some((raw & 0xFF) as i32),
            197 | 198 => h.unreadable = Some(h.unreadable.unwrap_or(0).max(low)),
            // Normalised "life left" counters; which one exists depends on the maker.
            177 | 202 | 231 | 233 if (1..=100).contains(&value) => {
                h.wear = Some(h.wear.unwrap_or(0).max(100 - value));
            }
            241 => h.written_bytes = Some(raw.saturating_mul(512)),
            _ => {}
        }
    }
    found.then_some(h)
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}
fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}

/// Drive makers count in powers of ten, and so do the labels buyers compare against.
pub fn size(bytes: u64) -> String {
    match bytes as f64 {
        0.0 => "empty".into(),
        b if b >= 1e12 => format!("{:.1} TB", b / 1e12),
        b => format!("{:.0} GB", b / 1e9),
    }
}

pub fn outcome(drives: &[Drive]) -> Outcome {
    let internal: Vec<_> = drives.iter().filter(|d| !d.external).collect();
    if internal.is_empty() {
        return Outcome::new(Status::Fail, "No internal drive found.");
    }
    let has_ssd = internal.iter().any(|d| !d.spinning);
    let mut findings = Findings::default();
    let mut good = Vec::new();
    for d in &internal {
        let name = &d.model;
        let Some(h) = &d.health else {
            findings.warn(if d.needs_admin {
                format!("Health of {name} is locked. Restart Power Explorer as administrator to read it.")
            } else {
                format!("{name} does not report its health.")
            });
            continue;
        };
        let unreadable = h.unreadable.unwrap_or(0);
        let data_errors = h.media_errors.unwrap_or(0);
        let reallocated = h.reallocated.unwrap_or(0);
        let wear = h.wear.unwrap_or(0);
        let before = findings.len();
        if h.failing {
            findings.fail(format!("{name} reports that it is failing. Replace it."));
        }
        if unreadable > 0 {
            findings.fail(format!("{name} has {unreadable} sectors it cannot read. Replace it."));
        }
        // NVMe drives never reset this count, so a handful can be old and harmless.
        if data_errors >= 10 {
            findings.fail(format!("{name} has logged {data_errors} data errors. Replace it."));
        } else if data_errors > 0 {
            findings.warn(if data_errors == 1 {
                format!("{name} has logged 1 data error. That is a small mark against it, so keep backups.")
            } else {
                format!("{name} has logged {data_errors} data errors. That is a small mark against it, so keep backups.")
            });
        }
        if reallocated > 0 {
            findings.warn(format!("{name} has already replaced {reallocated} bad sectors."));
        }
        if wear >= 90 {
            findings.fail(format!("{name} has used {wear}% of its rated life."));
        } else if wear >= 60 {
            findings.warn(format!("{name} has used {wear}% of its rated life."));
        }
        if let Some(hours) = h.hours.filter(|&h| h > 25_000) {
            findings.warn(format!("{name} has run for {hours} hours, about {:.0} years of office use.", hours as f32 / 2500.0));
        }
        if d.spinning && !has_ssd {
            findings.warn(format!("{name} is a hard disk. Windows will feel slow until it is swapped for an SSD."));
        }
        if findings.len() == before {
            good.push(match h.wear {
                Some(w) => format!("{name} is healthy with {}% of its life left.", 100 - w.min(100)),
                None => format!("{name} is healthy."),
            });
        }
    }
    let mut outcome = findings.outcome(good.join(" "));
    for d in &internal {
        outcome = outcome.detail("Drive", format!("{} ({} {})", d.model, size(d.bytes), d.bus));
        for (k, v) in health_rows(d) {
            outcome = outcome.detail(k, v);
        }
    }
    outcome
}

pub fn health_rows(d: &Drive) -> Vec<(&'static str, String)> {
    let Some(h) = &d.health else { return Vec::new() };
    let mut rows = Vec::new();
    let mut add = |k, v: Option<String>| {
        if let Some(v) = v {
            rows.push((k, v));
        }
    };
    add("Rated life used", h.wear.map(|w| format!("{w}%")));
    add("Powered on", h.hours.map(|n| format!("{n} hours")));
    add("Times switched on", h.power_cycles.map(|n| n.to_string()));
    add("Data written", h.written_bytes.map(size));
    add("Temperature", h.celsius.map(|c| format!("{c} °C")));
    add("Replaced sectors", h.reallocated.map(|n| n.to_string()));
    add("Unreadable sectors", h.unreadable.map(|n| n.to_string()));
    add("Data errors", h.media_errors.map(|n| n.to_string()));
    add("Spare blocks left", h.spare.map(|(s, t)| format!("{s}% (alarm at {t}%)")));
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attribute(id: u8, value: u8, raw: u64) -> [u8; 12] {
        let mut e = [0u8; 12];
        e[0] = id;
        e[3] = value;
        e[5..11].copy_from_slice(&raw.to_le_bytes()[..6]);
        e
    }

    fn sector(entries: &[[u8; 12]]) -> Vec<u8> {
        let mut s = vec![0u8; 512];
        for (i, e) in entries.iter().enumerate() {
            s[2 + i * 12..14 + i * 12].copy_from_slice(e);
        }
        s
    }

    fn drive(health: Health) -> Drive {
        Drive { model: "Disk".into(), health: Some(health), ..Default::default() }
    }

    #[test]
    fn reads_ata_attributes() {
        let h = parse_ata(
            &sector(&[
                attribute(5, 100, 8),
                attribute(9, 90, 12_345),
                attribute(194, 64, 0x0030_0012_0024),
                attribute(197, 100, 3),
                attribute(202, 88, 12),
            ]),
            false,
        )
        .unwrap();
        assert_eq!(h.reallocated, Some(8));
        assert_eq!(h.hours, Some(12_345));
        assert_eq!(h.celsius, Some(36));
        assert_eq!(h.unreadable, Some(3));
        assert_eq!(h.wear, Some(12));
        assert_eq!(outcome(&[drive(h)]).status, Status::Fail);
    }

    #[test]
    fn empty_tables_are_not_health() {
        assert_eq!(parse_ata(&[0u8; 512], false), None);
        assert_eq!(parse_nvme(&[0u8; 512]), None);
    }

    #[test]
    fn reads_the_nvme_log() {
        let mut log = [0u8; 512];
        log[1..3].copy_from_slice(&313u16.to_le_bytes());
        (log[3], log[4], log[5]) = (100, 10, 4);
        log[48..56].copy_from_slice(&2_000_000u64.to_le_bytes());
        log[128..136].copy_from_slice(&900u64.to_le_bytes());
        let h = parse_nvme(&log).unwrap();
        assert_eq!((h.celsius, h.wear, h.hours), (Some(40), Some(4), Some(900)));
        assert_eq!(size(h.written_bytes.unwrap()), "1.0 TB");
        let o = outcome(&[drive(h)]);
        assert_eq!(o.status, Status::Pass);
        assert!(o.summary.contains("96%"));
    }

    #[test]
    fn one_old_data_error_is_a_warning() {
        let with = |n| outcome(&[drive(Health { media_errors: Some(n), ..Default::default() })]).status;
        assert_eq!((with(0), with(1), with(50)), (Status::Pass, Status::Warn, Status::Fail));
    }

    #[test]
    fn external_drives_are_not_judged() {
        let usb = Drive { external: true, ..Default::default() };
        assert_eq!(outcome(&[usb]).status, Status::Fail); // No internal drive at all.
    }
}
