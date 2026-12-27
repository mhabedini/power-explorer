//! The files of Office before 2007: each is a container in which its parts lie like files.

use super::{Office, book::Book, doc, ppt};
use crate::viewer::{Result, Trouble};
use encoding_rs::WINDOWS_1252;
use std::io::{Cursor, Read};

/// Of one part.
const MOST: u64 = 512 << 20;

pub struct Old(cfb::CompoundFile<Cursor<Vec<u8>>>);

impl Old {
    pub fn part(&mut self, name: &str) -> Option<Vec<u8>> {
        let mut stream = self.0.open_stream(name).ok()?;
        if stream.len() > MOST {
            return None;
        }
        let mut out = Vec::new();
        // What can still be read of a damaged one is better than nothing.
        let _ = stream.read_to_end(&mut out);
        Some(out)
    }

    /// Its title, and who wrote it.
    pub fn title(&mut self) -> (String, String) {
        self.part("\u{5}SummaryInformation").and_then(|b| facts(&b)).unwrap_or_default()
    }
}

pub fn two(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at.checked_add(2)?)?.try_into().ok()?))
}

pub fn four(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

fn facts(bytes: &[u8]) -> Option<(String, String)> {
    let all = bytes.get(four(bytes, 44)? as usize..)?;
    let of = |id: u32| {
        let count = four(all, 4)?.min(100) as usize;
        (0..count).find(|n| four(all, 8 + n * 8) == Some(id)).and_then(|n| four(all, 12 + n * 8)).map(|at| at as usize)
    };
    let page = of(1).and_then(|at| two(all, at + 4)).unwrap_or(1252);
    let text = |id: u32| {
        let at = of(id)?;
        let long = four(all, at + 4)? as usize;
        let from = all.get(at + 8..)?;
        Some(match four(all, at)? {
            31 => encoding_rs::UTF_16LE.decode_without_bom_handling(from.get(..long.checked_mul(2)?)?).0.into_owned(),
            30 if page == 1200 => encoding_rs::UTF_16LE.decode_without_bom_handling(from.get(..long)?).0.into_owned(),
            30 => codepage::to_encoding(page).unwrap_or(WINDOWS_1252).decode_without_bom_handling(from.get(..long)?).0.into_owned(),
            _ => return None,
        }.trim_end_matches('\0').trim().to_owned())
    };
    Some((text(2).unwrap_or_default(), text(4).unwrap_or_default()))
}

pub fn open(bytes: Vec<u8>, sheet: Option<u32>) -> Result<Office> {
    let book = |bytes| Book::old(bytes, sheet).map(|b| Office::Book(Box::new(b)));
    if cfb::CompoundFile::open(Cursor::new(&bytes)).is_err() {
        // The reader of tables is content with less.
        return book(bytes);
    }
    let mut old = Old(cfb::CompoundFile::open(Cursor::new(bytes)).map_err(|_| Trouble::Damaged)?);
    match () {
        _ if old.0.is_stream("WordDocument") => doc::read(&mut old),
        _ if old.0.is_stream("PowerPoint Document") => ppt::read(&mut old),
        // PowerPoint 95 and before had a format of its own.
        _ if old.0.is_stream("PP40") => Err(Trouble::Unknown),
        _ => book(old.0.into_inner().into_inner()),
    }
}
