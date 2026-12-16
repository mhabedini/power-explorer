//! Checksums of files, also of those inside an archive without unpacking them.

use super::open::Archive;
use super::stream::lock;
use super::unpack::{Reader, find_password, read_all};
use super::{Keys, Result, Talk, Trouble};
use crate::downloads::sums::{Counter, Sum};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sums {
    pub name: String,
    pub size: u64,
    pub crc: String,
    pub md5: String,
    pub sha1: String,
    pub sha256: String,
}

pub struct Crc(u32);

impl Crc {
    pub fn new() -> Self {
        Self(!0)
    }

    pub fn add(&mut self, bytes: &[u8]) {
        static TABLE: OnceLock<[[u32; 256]; 8]> = OnceLock::new();
        let table = TABLE.get_or_init(|| {
            let mut table = [[0; 256]; 8];
            for i in 0..256 {
                table[0][i] = (0..8).fold(i as u32, |c, _| if c & 1 == 1 { c >> 1 ^ 0xEDB8_8320 } else { c >> 1 });
            }
            for i in 0..256 {
                for k in 1..8 {
                    let before = table[k - 1][i];
                    table[k][i] = table[0][(before & 255) as usize] ^ before >> 8;
                }
            }
            table
        });
        let mut pieces = bytes.chunks_exact(8);
        for p in &mut pieces {
            let low = self.0 ^ u32::from_le_bytes([p[0], p[1], p[2], p[3]]);
            let first = low.to_le_bytes();
            self.0 = (0..4).fold(0, |c, i| c ^ table[7 - i][first[i] as usize] ^ table[3 - i][p[4 + i] as usize]);
        }
        for b in pieces.remainder() {
            self.0 = table[0][((self.0 ^ u32::from(*b)) & 255) as usize] ^ self.0 >> 8;
        }
    }

    pub fn end(&self) -> u32 {
        !self.0
    }
}

struct Counting {
    size: u64,
    crc: Crc,
    others: [Option<Counter>; 3],
}

impl Counting {
    fn new() -> Self {
        Self { size: 0, crc: Crc::new(), others: [Sum::Md5, Sum::Sha1, Sum::Sha256].map(Counter::new) }
    }

    fn add(&mut self, bytes: &[u8]) {
        self.size += bytes.len() as u64;
        self.crc.add(bytes);
        for one in self.others.iter_mut().flatten() {
            one.add(bytes);
        }
    }

    fn end(self, name: String) -> Sums {
        let [md5, sha1, sha256] = self.others.map(|o| o.and_then(Counter::end).unwrap_or_default());
        Sums { name, size: self.size, crc: format!("{:08x}", self.crc.end()), md5, sha1, sha256 }
    }
}

/// Of files on the drive.
pub fn of_files(files: &[PathBuf], talk: &Arc<dyn Talk>) -> Result<Vec<Sums>> {
    let all: u64 = files.iter().filter_map(|f| f.metadata().ok()).map(|m| m.len()).sum();
    let (mut done, mut piece, mut sums) = (0, vec![0; 1 << 20], Vec::new());
    for path in files.iter().filter(|f| f.is_file()) {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        talk.at(&name);
        let (mut file, mut counting) = (std::fs::File::open(path)?, Counting::new());
        loop {
            if !talk.goes_on() {
                return Err(Trouble::Stopped);
            }
            let n = file.read(&mut piece)?;
            if n == 0 {
                break;
            }
            counting.add(&piece[..n]);
            done += n as u64;
            talk.progress(done, all);
        }
        sums.push(counting.end(name));
    }
    Ok(sums)
}

/// Of files in an archive.
pub fn inside(archive: &std::path::Path, items: Option<&[u32]>, keys: &Keys, talk: &Arc<dyn Talk>) -> Result<Vec<Sums>> {
    let mut archive = Archive::open(archive, keys, talk)?;
    let mut entries = archive.entries()?;
    entries.retain(|e| !e.dir && e.link.is_none() && items.is_none_or(|i| i.contains(&e.index)));
    entries.sort_by_key(|e| e.index);
    find_password(&mut archive, &entries, keys, talk)?;
    let counting: Vec<(u32, Arc<Mutex<Counting>>)> = entries.iter().map(|e| (e.index, Arc::new(Mutex::new(Counting::new())))).collect();
    let numbers: Vec<u32> = entries.iter().map(|e| e.index).collect();
    let wants = |index: u32| {
        let at = counting.binary_search_by_key(&index, |(i, _)| *i).ok()?;
        let to = counting[at].1.clone();
        Some(Box::new(move |bytes: &[u8]| lock(&to).add(bytes)) as Reader)
    };
    let (report, _) = read_all(&archive, &entries, Some(&numbers), talk, &wants)?;
    if let Some((_, trouble)) = report.bad.into_iter().next() {
        return Err(trouble);
    }
    let end = |(entry, (_, counting)): (super::Entry, (u32, Arc<Mutex<Counting>>))| std::mem::replace(&mut *lock(&counting), Counting::new()).end(entry.path);
    Ok(entries.into_iter().zip(counting).map(end).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_is_right_for_every_length() {
        let bytes: Vec<u8> = (0..100u8).map(|b| b.wrapping_mul(37)).collect();
        for n in 0..bytes.len() {
            let slow = !bytes[..n].iter().fold(!0u32, |crc, b| (0..8).fold(crc ^ u32::from(*b), |c, _| if c & 1 == 1 { c >> 1 ^ 0xEDB8_8320 } else { c >> 1 }));
            let mut crc = Crc::new();
            crc.add(&bytes[..n / 3]);
            crc.add(&bytes[n / 3..n]);
            assert_eq!(crc.end(), slow, "{n}");
        }
        let mut crc = Crc::new();
        crc.add(b"123456789");
        assert_eq!(crc.end(), 0xCBF4_3926);
    }
}
