//! NTFS drives: the names out of the drive's own table of files, read once from its start to its
//! end, and then what changed since, out of the journal that Windows keeps anyway. Only an
//! administrator or Windows itself may read either.

use super::names::Names;
use crate::win::Handle;
use windows::Win32::Foundation::{ERROR_HANDLE_EOF, ERROR_JOURNAL_NOT_ACTIVE};
use windows::Win32::Storage::FileSystem::{CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
use windows::Win32::System::Ioctl::{FSCTL_CREATE_USN_JOURNAL, FSCTL_ENUM_USN_DATA, FSCTL_QUERY_USN_JOURNAL, FSCTL_READ_USN_JOURNAL};
use windows::core::{PCWSTR, Result};

const FOLDER: u32 = 0x10;
const CREATED: u32 = 0x100;
const DELETED: u32 = 0x200;
const RIGHTS: u32 = 0x800;
const RENAMED: u32 = 0x2000;
/// What is asked for. Writing into a file is not.
const REASONS: u32 = CREATED | DELETED | RIGHTS | RENAMED;

/// The number of a file without the count of how often it was used.
const NUMBER: u64 = 0xFFFF_FFFF_FFFF;

/// Opens the drive itself. Not kept open longer than needed, or it could not be taken out safely.
pub fn open(letter: char) -> Result<Handle> {
    let path = crate::win::wide(&format!(r"\\.\{letter}:"));
    let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
    unsafe {
        CreateFileW(PCWSTR(path.as_ptr()), crate::win::GENERIC_READ, share, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None).map(Handle)
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Journal {
    pub id: u64,
    /// The oldest change that it still has, and where the next one will be.
    pub first: i64,
    pub next: i64,
}

/// Where the journal stands. It is begun when the drive has none, as Windows does it for its own.
pub fn journal(drive: &Handle) -> Result<Journal> {
    let mut out = [0u8; 80];
    let mut asked = drive.ioctl(FSCTL_QUERY_USN_JOURNAL, &[], &mut out);
    if asked.as_ref().is_err_and(|e| e.code() == ERROR_JOURNAL_NOT_ACTIVE.to_hresult()) {
        // 32 MB, and what it may grow beyond that before Windows cuts it.
        let size = [(32u64 << 20).to_le_bytes(), (4u64 << 20).to_le_bytes()].concat();
        drive.ioctl(FSCTL_CREATE_USN_JOURNAL, &size, &mut [])?;
        asked = drive.ioctl(FSCTL_QUERY_USN_JOURNAL, &[], &mut out);
    }
    asked?;
    let number = |at: usize| i64::from_le_bytes(out[at..at + 8].try_into().unwrap());
    Ok(Journal { id: number(0) as u64, first: number(8), next: number(16) })
}

/// Every name on the drive. `go_on` hears how many there are so far, and may stop it.
pub fn list(drive: &Handle, mut go_on: impl FnMut(usize) -> bool) -> Result<Option<Names>> {
    let mut names = Names::default();
    let mut buffer = vec![0u8; 1 << 20];
    let mut from = 0u64;
    loop {
        let ask = [from.to_le_bytes(), 0i64.to_le_bytes(), i64::MAX.to_le_bytes()].concat();
        let n = match drive.ioctl(FSCTL_ENUM_USN_DATA, &ask, &mut buffer) {
            Err(e) if e.code() == ERROR_HANDLE_EOF.to_hresult() => break,
            n => n? as usize,
        };
        let Some(next) = head(&buffer[..n]) else { break };
        for c in changes_in(&buffer[8..n]) {
            names.add(c.number, c.folder, &c.name, c.is_folder);
        }
        // It must move on, whatever the drive says.
        if next <= from {
            break;
        }
        from = next;
        if !go_on(names.len()) {
            return Ok(None);
        }
    }
    names.settle();
    names.trim();
    Ok(Some(names))
}

/// Brings the names up to date from `from` on. Returns where to go on.
pub fn follow(drive: &Handle, id: u64, mut from: i64, names: &mut impl FnMut(&Change)) -> Result<i64> {
    let mut buffer = vec![0u8; 1 << 16];
    loop {
        let mut ask = Vec::with_capacity(40);
        ask.extend(from.to_le_bytes());
        ask.extend(REASONS.to_le_bytes());
        // At once, not when the file is closed. Do not wait for more.
        ask.extend([0u8; 4 + 8 + 8]);
        ask.extend(id.to_le_bytes());
        let n = drive.ioctl(FSCTL_READ_USN_JOURNAL, &ask, &mut buffer)? as usize;
        let Some(next) = head(&buffer[..n]) else { return Ok(from) };
        let next = next as i64;
        changes_in(&buffer[8..n]).for_each(|c| names(&c));
        if next <= from {
            return Ok(from);
        }
        from = next;
        if n <= 8 {
            return Ok(from);
        }
    }
}

fn head(answer: &[u8]) -> Option<u64> {
    answer.get(..8).map(|b| u64::from_le_bytes(b.try_into().unwrap()))
}

/// A file as the drive tells of it.
#[derive(Clone, PartialEq, Debug)]
pub struct Change {
    pub number: u64,
    pub folder: u64,
    pub reason: u32,
    pub is_folder: bool,
    pub name: String,
}

impl Change {
    /// Puts it into the names.
    pub fn apply(&self, names: &mut Names) {
        if self.reason & DELETED != 0 {
            names.remove(self.number);
        } else if self.reason & (CREATED | RENAMED) != 0 {
            names.add(self.number, self.folder, &self.name, self.is_folder);
        }
    }

    pub fn changes_rights(&self) -> bool {
        self.reason & (RIGHTS | DELETED) != 0
    }
}

/// The entries of an answer, in either of the two forms that Windows has for them. One that does
/// not fit its own lengths ends the list.
pub fn changes_in(mut left: &[u8]) -> impl Iterator<Item = Change> + '_ {
    std::iter::from_fn(move || {
        loop {
            let short = |b: &[u8], at: usize| Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().unwrap()));
            let long = |b: &[u8], at: usize| Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().unwrap()));
            let whole = |b: &[u8], at: usize| Some(u64::from_le_bytes(b.get(at..at + 8)?.try_into().unwrap()));
            let length = long(left, 0)? as usize;
            if length < 60 || length > left.len() {
                return None;
            }
            let (entry, rest) = left.split_at(length);
            left = rest;
            // The third form has numbers of twice the length, of which NTFS uses the lower half.
            let (folder, reason, kind, size) = match short(entry, 4)? {
                2 => (16, 40, 52, 56),
                3 => (24, 56, 68, 72),
                _ => continue,
            };
            let (bytes, start) = (short(entry, size)? as usize, short(entry, size + 2)? as usize);
            let name: Vec<u16> = entry.get(start..start + bytes)?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            return Some(Change {
                number: whole(entry, 8)? & NUMBER,
                folder: whole(entry, folder)? & NUMBER,
                reason: long(entry, reason)?,
                is_folder: long(entry, kind)? & FOLDER != 0,
                name: String::from_utf16_lossy(&name),
            });
        }
    })
}


#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::search::names::TOP;
    use crate::search::text::Query;

    /// An entry as Windows writes it, in form 2 or 3.
    pub fn entry(form: u16, number: u64, folder: u64, reason: u32, attributes: u32, name: &str) -> Vec<u8> {
        let name: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let head = if form == 2 { 60 } else { 76 };
        let length = (head + name.len()).next_multiple_of(8);
        let mut e = vec![0u8; length];
        let mut put = |at: usize, bytes: &[u8]| e[at..at + bytes.len()].copy_from_slice(bytes);
        put(0, &(length as u32).to_le_bytes());
        put(4, &form.to_le_bytes());
        // The upper part counts how often the number was used.
        put(8, &(number | 3 << 48).to_le_bytes());
        let (f, r, a, s) = if form == 2 { (16, 40, 52, 56) } else { (24, 56, 68, 72) };
        put(f, &(folder | 9 << 48).to_le_bytes());
        put(r, &reason.to_le_bytes());
        put(a, &attributes.to_le_bytes());
        put(s, &(name.len() as u16).to_le_bytes());
        put(s + 2, &(head as u16).to_le_bytes());
        put(head, &name);
        e
    }

    #[test]
    fn both_forms_are_read() {
        for form in [2, 3] {
            let all = [entry(form, 100, 5, CREATED, FOLDER, "Films"), entry(9, 1, 1, 0, 0, "unknown form"), entry(form, 101, 100, CREATED, 0, "فیلم 1.mkv")].concat();
            let read: Vec<_> = changes_in(&all).collect();
            assert_eq!(read.len(), 2, "form {form}");
            assert_eq!((read[0].number, read[0].folder, read[0].is_folder), (100, 5, true));
            assert_eq!((read[1].number, read[1].folder, read[1].name.as_str()), (101, 100, "فیلم 1.mkv"));
        }
    }

    #[test]
    fn a_damaged_answer_ends_the_list() {
        let good = entry(2, 100, 5, CREATED, 0, "a.txt");
        let count = |bytes: &[u8]| changes_in(bytes).count();
        assert_eq!(count(&good[..good.len() - 1]), 0);
        // No length at all would go on for ever.
        assert_eq!(count(&[&good[..], &[0; 64]].concat()), 1);
        let mut far = good.clone();
        far[56..58].copy_from_slice(&u16::MAX.to_le_bytes());
        assert_eq!(count(&far), 0);
    }

    #[test]
    fn the_journal_is_followed() {
        let mut names = Names::default();
        let mut tell = |entries: &[Vec<u8>]| {
            changes_in(&entries.concat()).for_each(|c| c.apply(&mut names));
            names.settle();
            let q = Query::new("plan");
            names.find(&q, 9, 1).into_iter().filter_map(|h| names.show(h)).map(|(n, f, ..)| format!("{f}/{n}")).collect::<Vec<_>>()
        };
        let top = TOP as u64;
        assert_eq!(tell(&[entry(2, 50, top, CREATED, FOLDER, "Work"), entry(2, 60, 50, CREATED, 0, "plan.tmp")]), ["Work/plan.tmp"]);
        // As a program saves a file: under another name first. The reasons add up until it is closed.
        let renamed = [entry(2, 60, 50, CREATED | 0x1000, 0, "plan.tmp"), entry(2, 60, 50, CREATED | RENAMED | 0x8000_0000, 0, "Plan.docx")];
        assert_eq!(tell(&renamed), ["Work/Plan.docx"]);
        assert_eq!(tell(&[entry(2, 50, top, RENAMED, FOLDER, "Archive")]), ["Archive/Plan.docx"]);
        assert!(tell(&[entry(2, 60, 50, DELETED | 0x8000_0000, 0, "Plan.docx")]).is_empty());
        assert!(tell(&[entry(2, 61, 50, CREATED | DELETED, 0, "plan 2.tmp")]).is_empty());
    }

    /// Without rights Windows refuses, and that is told as such.
    #[test]
    fn an_ordinary_user_is_refused() {
        if !crate::win::is_admin() {
            let e = open('C').err().expect("an ordinary user may not open a drive");
            assert_eq!(e.code(), windows::Win32::Foundation::ERROR_ACCESS_DENIED.to_hresult());
        }
    }
}
