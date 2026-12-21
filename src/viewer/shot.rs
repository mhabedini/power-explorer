//! What a camera wrote into a picture: how it was held, what it is, and how, when and where the picture
//! was taken. Read here for all kinds of files, as each codec knows only some of them.

use super::kind::Kind;
use memchr::memmem;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Shot {
    /// 1 to 8 as in the file, or 0 when it does not say.
    pub held: u16,
    pub camera: String,
    pub lens: String,
    /// "2026-05-01 14:03"
    pub taken: String,
    /// In seconds.
    pub exposure: Option<f64>,
    pub aperture: Option<f64>,
    pub iso: Option<u32>,
    /// In millimetres.
    pub focal: Option<f64>,
    /// North and east, in degrees.
    pub place: Option<(f64, f64)>,
}

impl Shot {
    pub fn read(bytes: &[u8], kind: Kind) -> Self {
        let mut shot = Self::default();
        for block in blocks(bytes, kind) {
            shot.add(block);
        }
        shot
    }

    /// "1/250 s", as one is used to.
    pub fn exposure_text(&self) -> Option<String> {
        let s = self.exposure.filter(|s| *s > 0.0 && s.is_finite())?;
        Some(if s < 0.3 { format!("1/{} s", (1.0 / s).round()) } else { format!("{} s", (s * 10.0).round() / 10.0) })
    }

    fn add(&mut self, block: &[u8]) {
        let Some(tiff) = Tiff::of(block) else { return };
        let Some(first) = tiff.u32(4) else { return };
        let (mut make, mut model) = (String::new(), String::new());
        // The parts of it that point to others, each looked at once.
        let mut lists = vec![(first, false)];
        for (list, is_place) in std::mem::take(&mut lists) {
            self.list(&tiff, list, is_place, &mut lists, &mut make, &mut model);
        }
        for (list, is_place) in std::mem::take(&mut lists) {
            self.list(&tiff, list, is_place, &mut lists, &mut make, &mut model);
        }
        if self.camera.is_empty() && !(make.is_empty() && model.is_empty()) {
            // Most say their maker twice.
            let first = make.split(' ').next().unwrap_or_default().to_lowercase();
            self.camera = if model.to_lowercase().starts_with(&first) { model } else { format!("{make} {model}").trim().to_owned() };
        }
    }

    fn list(&mut self, tiff: &Tiff, at: u32, is_place: bool, more: &mut Vec<(u32, bool)>, make: &mut String, model: &mut String) {
        let mut place = Place::default();
        for tag in tiff.tags(at) {
            if is_place {
                match tag.id {
                    1 => place.south = tiff.text(&tag).starts_with('S'),
                    2 => place.north = tiff.degrees(&tag),
                    3 => place.west = tiff.text(&tag).starts_with('W'),
                    4 => place.east = tiff.degrees(&tag),
                    _ => {}
                }
                continue;
            }
            match tag.id {
                0x0112 if self.held == 0 => self.held = tiff.number(&tag, 0).filter(|n| (1.0..=8.0).contains(n)).unwrap_or(0.0) as u16,
                0x010F => *make = tiff.text(&tag),
                0x0110 => *model = tiff.text(&tag),
                0x8769 => more.extend(tiff.number(&tag, 0).map(|n| (n as u32, false))),
                0x8825 => more.extend(tiff.number(&tag, 0).map(|n| (n as u32, true))),
                0x9003 => self.taken = date(&tiff.text(&tag)).unwrap_or(std::mem::take(&mut self.taken)),
                0x829A => self.exposure = tiff.number(&tag, 0),
                0x829D => self.aperture = tiff.number(&tag, 0).filter(|n| *n > 0.0),
                0x8827 => self.iso = tiff.number(&tag, 0).map(|n| n as u32).filter(|n| *n > 0),
                0x920A => self.focal = tiff.number(&tag, 0).filter(|n| *n > 0.0),
                0xA434 => self.lens = tiff.text(&tag),
                _ => {}
            }
        }
        if let Some(found) = place.whole() {
            self.place = Some(found);
        }
    }
}

#[derive(Default)]
struct Place {
    north: Option<f64>,
    east: Option<f64>,
    south: bool,
    west: bool,
}

impl Place {
    fn whole(&self) -> Option<(f64, f64)> {
        let sign = |minus: bool| if minus { -1.0 } else { 1.0 };
        let (north, east) = (self.north? * sign(self.south), self.east? * sign(self.west));
        // Cameras without a signal write zeros.
        (north.abs() <= 90.0 && east.abs() <= 180.0 && (north, east) != (0.0, 0.0)).then_some((north, east))
    }
}

/// "2026:05:01 14:03:55" as people write it.
fn date(text: &str) -> Option<String> {
    let (day, time) = text.trim().split_once(' ')?;
    let digits = |t: &str| t.chars().all(|c| c.is_ascii_digit() || c == ':');
    let time = time.get(..5)?;
    (day.len() == 10 && digits(day) && digits(time) && !day.starts_with("0000")).then(|| format!("{} {time}", day.replace(':', "-")))
}

/// The parts of a file that are written like a TIFF, where all of this stands.
fn blocks(bytes: &[u8], kind: Kind) -> Vec<&[u8]> {
    let is_tiff = |b: &[u8]| Tiff::of(b).is_some();
    match kind {
        Kind::Jpeg => in_jpeg(bytes).into_iter().collect(),
        Kind::Tiff => vec![bytes],
        Kind::Raw if is_tiff(bytes) => vec![bytes],
        Kind::Raw if bytes.starts_with(b"FUJIFILM") => {
            let at = bytes.get(84..88).map_or(0, |b| u32::from_be_bytes([b[0], b[1], b[2], b[3]])) as usize;
            bytes.get(at..).and_then(in_jpeg).into_iter().collect()
        }
        // Canon has a box for each of them.
        Kind::Raw => {
            const FAR: usize = 4 << 20;
            let head = &bytes[..bytes.len().min(FAR)];
            [b"CMT1", b"CMT2", b"CMT4"]
                .into_iter()
                .filter_map(|name| bytes.get(memmem::find(head, name)? + 4..))
                .filter(|b| is_tiff(b))
                .collect()
        }
        Kind::Png | Kind::WebP | Kind::Heif | Kind::Avif | Kind::JpegXl => {
            for name in [&b"Exif"[..], b"eXIf", b"EXIF"] {
                for at in memmem::find_iter(bytes, name).take(64) {
                    // A length or a few zeros may stand between.
                    if let Some(from) = (at + 4..at + 16).find(|n| bytes.get(*n..).is_some_and(is_tiff)) {
                        return vec![&bytes[from..]];
                    }
                }
            }
            Vec::new()
        }
        _ => Vec::new(),
    }
}

fn in_jpeg(bytes: &[u8]) -> Option<&[u8]> {
    let mut at = 2;
    loop {
        let [0xFF, mark, high, low] = *bytes.get(at..at + 4)? else { return None };
        let long = usize::from(u16::from_be_bytes([high, low]));
        let body = bytes.get(at + 4..at + 2 + long.max(2))?;
        match mark {
            0xE1 if body.starts_with(b"Exif\0\0") => return Some(&body[6..]),
            // From here on comes the picture itself.
            0xDA | 0xD9 => return None,
            _ => at += 2 + long.max(2),
        }
    }
}

struct Tag {
    id: u16,
    kind: u16,
    count: u32,
    at: usize,
}

struct Tiff<'a> {
    bytes: &'a [u8],
    little: bool,
}

impl<'a> Tiff<'a> {
    fn of(bytes: &'a [u8]) -> Option<Self> {
        let little = match bytes.get(..4)? {
            b"II*\0" | b"IIU\0" | b"IIRO" | b"IIRS" => true,
            b"MM\0*" | b"MMOR" => false,
            _ => return None,
        };
        Some(Self { bytes, little })
    }

    fn u16(&self, at: usize) -> Option<u16> {
        let b = self.bytes.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if self.little { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) })
    }

    fn u32(&self, at: usize) -> Option<u32> {
        let b = self.bytes.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(if self.little { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) })
    }

    fn tags(&self, list: u32) -> Vec<Tag> {
        const MOST: usize = 1000;
        let list = list as usize;
        let count = usize::from(self.u16(list).unwrap_or(0)).min(MOST);
        let read = |n: usize| {
            let at = list + 2 + n * 12;
            let (id, kind, count) = (self.u16(at)?, self.u16(at + 2)?, self.u32(at + 4)?);
            // What is short stands right there, and the rest elsewhere.
            let long = size(kind) as u64 * u64::from(count);
            let at = if long <= 4 { at + 8 } else { self.u32(at + 8)? as usize };
            Some(Tag { id, kind, count, at })
        };
        (0..count).map_while(read).collect()
    }

    fn text(&self, tag: &Tag) -> String {
        const MOST: usize = 200;
        if tag.kind != 2 {
            return String::new();
        }
        let end = tag.at.saturating_add((tag.count as usize).min(MOST)).min(self.bytes.len());
        let bytes = self.bytes.get(tag.at..end).unwrap_or_default();
        let bytes = bytes.split(|b| *b == 0).next().unwrap_or_default();
        String::from_utf8_lossy(bytes).chars().filter(|c| !c.is_control()).collect::<String>().trim().to_owned()
    }

    fn number(&self, tag: &Tag, n: usize) -> Option<f64> {
        if n >= tag.count as usize {
            return None;
        }
        let at = tag.at.checked_add(n * size(tag.kind))?;
        let part = |a: f64, b: f64| (b != 0.0).then(|| a / b);
        match tag.kind {
            1 | 7 => self.bytes.get(at).map(|b| f64::from(*b)),
            3 => self.u16(at).map(f64::from),
            4 | 13 => self.u32(at).map(f64::from),
            5 => part(f64::from(self.u32(at)?), f64::from(self.u32(at.checked_add(4)?)?)),
            10 => part(f64::from(self.u32(at)? as i32), f64::from(self.u32(at.checked_add(4)?)? as i32)),
            _ => None,
        }
    }

    /// Degrees, minutes and seconds.
    fn degrees(&self, tag: &Tag) -> Option<f64> {
        let part = |n| self.number(tag, n);
        Some(part(0)? + part(1).unwrap_or(0.0) / 60.0 + part(2).unwrap_or(0.0) / 3600.0)
    }
}

fn size(kind: u16) -> usize {
    match kind {
        3 | 8 => 2,
        4 | 9 | 11 | 13 => 4,
        5 | 10 | 12 => 8,
        _ => 1,
    }
}

// --- The JPG inside ---

/// The largest JPG that a camera put beside what the sensor saw, and its size.
pub fn jpg_inside(bytes: &[u8]) -> Option<(&[u8], [u32; 2])> {
    const MOST: usize = 5000;
    let mut best: Option<(&[u8], [u32; 2])> = None;
    let mut from = 0;
    for _ in 0..MOST {
        let Some(at) = memmem::find(bytes.get(from..)?, &[0xFF, 0xD8, 0xFF]).map(|n| n + from) else { break };
        from = at + 3;
        if let Some(size) = size_of_jpg(&bytes[at..])
            && best.is_none_or(|(_, b)| u64::from(b[0]) * u64::from(b[1]) < u64::from(size[0]) * u64::from(size[1]))
        {
            best = Some((&bytes[at..], size));
        }
    }
    best
}

/// `None` for the kind without loss, in which some cameras keep what the sensor saw.
fn size_of_jpg(bytes: &[u8]) -> Option<[u32; 2]> {
    const MOST: usize = 400;
    let mut at = 2;
    for _ in 0..MOST {
        let [0xFF, mark, high, low] = *bytes.get(at..at + 4)? else { return None };
        match mark {
            0xC0..=0xC2 => {
                let b = bytes.get(at + 4..at + 10)?;
                // Eight bits, and one or three colours.
                let (h, w) = (u16::from_be_bytes([b[1], b[2]]), u16::from_be_bytes([b[3], b[4]]));
                return (b[0] == 8 && matches!(b[5], 1 | 3) && w > 0 && h > 0).then_some([w.into(), h.into()]);
            }
            0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF | 0xD8..=0xDA => return None,
            _ => at += 2 + usize::from(u16::from_be_bytes([high, low])).max(2),
        }
    }
    None
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A block as a camera writes it, held so.
    pub fn block(held: u16) -> Vec<u8> {
        let mut b = b"MM\0*\0\0\0\x08".to_vec();
        let tag = |b: &mut Vec<u8>, id: u16, kind: u16, count: u32, value: [u8; 4]| {
            b.extend(id.to_be_bytes());
            b.extend(kind.to_be_bytes());
            b.extend(count.to_be_bytes());
            b.extend(value);
        };
        // The first list has five, that of the picture four, and that of the place four. What they point to follows.
        let (shot, place) = (8 + 2 + 5 * 12 + 4, 8 + 2 + 5 * 12 + 4 + 2 + 4 * 12 + 4);
        let data = place + 2 + 4 * 12 + 4;
        b.extend(5u16.to_be_bytes());
        tag(&mut b, 0x010F, 2, 6, (data as u32).to_be_bytes());
        tag(&mut b, 0x0110, 2, 9, (data as u32 + 6).to_be_bytes());
        let h = held.to_be_bytes();
        tag(&mut b, 0x0112, 3, 1, [h[0], h[1], 0, 0]);
        tag(&mut b, 0x8769, 4, 1, (shot as u32).to_be_bytes());
        tag(&mut b, 0x8825, 4, 1, (place as u32).to_be_bytes());
        b.extend([0; 4]);
        b.extend(4u16.to_be_bytes());
        tag(&mut b, 0x829A, 5, 1, (data as u32 + 15).to_be_bytes());
        tag(&mut b, 0x829D, 5, 1, (data as u32 + 23).to_be_bytes());
        tag(&mut b, 0x8827, 3, 1, [0, 200, 0, 0]);
        tag(&mut b, 0x9003, 2, 20, (data as u32 + 31).to_be_bytes());
        b.extend([0; 4]);
        b.extend(4u16.to_be_bytes());
        tag(&mut b, 1, 2, 2, *b"N\0\0\0");
        tag(&mut b, 2, 5, 3, (data as u32 + 51).to_be_bytes());
        tag(&mut b, 3, 2, 2, *b"W\0\0\0");
        tag(&mut b, 4, 5, 3, (data as u32 + 75).to_be_bytes());
        b.extend([0; 4]);
        assert_eq!(b.len(), data);
        b.extend(b"Canon\0Canon X1\0"[..15].iter());
        for n in [1u32, 250, 28, 10] {
            b.extend(n.to_be_bytes());
        }
        b.extend(b"2026:05:01 14:03:55\0");
        for n in [35u32, 1, 30, 1, 0, 1, 51, 1, 15, 1, 0, 1] {
            b.extend(n.to_be_bytes());
        }
        b
    }

    /// The same as part of a JPG.
    pub fn with_block(jpg: &[u8], held: u16) -> Vec<u8> {
        let block = block(held);
        let mut out = jpg[..2].to_vec();
        out.extend([0xFF, 0xE1]);
        out.extend((block.len() as u16 + 8).to_be_bytes());
        out.extend(b"Exif\0\0");
        out.extend(block);
        out.extend(&jpg[2..]);
        out
    }

    #[test]
    fn the_notes_of_a_camera_are_read() {
        let shot = Shot::read(&block(6), Kind::Tiff);
        assert_eq!((shot.held, shot.camera.as_str(), shot.taken.as_str(), shot.iso), (6, "Canon X1", "2026-05-01 14:03", Some(200)));
        assert_eq!((shot.exposure_text().as_deref(), shot.aperture), (Some("1/250 s"), Some(2.8)));
        assert_eq!(shot.place, Some((35.5, -51.25)));
        let inside = with_block(&[0xFF, 0xD8, 0xFF, 0xD9], 6);
        assert_eq!(Shot::read(&inside, Kind::Jpeg), shot);
        let png = [b"\x89PNG....eXIf".to_vec(), block(6)].concat();
        assert_eq!(Shot::read(&png, Kind::Png), shot);
    }

    #[test]
    fn nonsense_does_no_harm() {
        let whole = block(3);
        for n in 0..whole.len() {
            Shot::read(&whole[..n], Kind::Tiff);
            // Each byte once as large as it gets.
            let mut wrong = whole.clone();
            wrong[n] = 0xFF;
            Shot::read(&wrong, Kind::Tiff);
            Shot::read(&with_block(&[0xFF, 0xD8, 0xFF, 0xD9], 1)[..n], Kind::Jpeg);
        }
        assert_eq!(Shot::read(b"FUJIFILMCCD-RAW", Kind::Raw), Shot::default());
        assert!(jpg_inside(&[0xFF, 0xD8, 0xFF, 0xD8, 0xFF, 0xD8, 0xFF]).is_none());
    }

    #[test]
    fn the_largest_jpg_is_found() {
        let jpg = |mark: u8, w: u16, h: u16| {
            let mut b = vec![0xFF, 0xD8, 0xFF, mark, 0, 11, 8];
            b.extend(h.to_be_bytes());
            b.extend(w.to_be_bytes());
            b.extend([3, 0, 0, 0]);
            b
        };
        let file = [b"II*\0....".to_vec(), jpg(0xC0, 160, 120), jpg(0xC2, 1600, 1200), jpg(0xC3, 6000, 4000), jpg(0xC0, 800, 600)].concat();
        let (from, size) = jpg_inside(&file).unwrap();
        assert_eq!((size, from.len()), ([1600, 1200], 15 * 3));
    }
}
