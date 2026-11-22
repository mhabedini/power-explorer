//! Lists every file under a folder, several folders at a time. Sizes and file IDs come from the
//! folder index itself, so no file is opened here.

use super::{BigFile, KEEP, Live, Options};
use crate::job::Progress;
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::sync::{Condvar, Mutex};
use crate::win::Handle;
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_LIST_DIRECTORY, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, FILE_WRITE_ATTRIBUTES, FileIdBothDirectoryInfo, GetFileInformationByHandleEx, OPEN_EXISTING,
};
use windows::core::PCWSTR;

const DIRECTORY: u32 = 0x10;
const SYSTEM: u32 = 0x4;
const REPARSE: u32 = 0x400;
const OFFLINE: u32 = 0x1000;
const RECALL_ON_OPEN: u32 = 0x40000;
const RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;
/// Junctions, links and mount points carry this bit. Cloud folders do not.
const NAME_SURROGATE: u32 = 0x2000_0000;

/// At the top of a drive: folders of Windows and of programs. Their files are listed, never offered
/// for deleting, and not compared.
const OWNED: &[&str] = &[
    "windows", "program files", "program files (x86)", "programdata", "recovery",
    "$windows.~bt", "$windows.~ws", "$winreagent", "boot", "efi",
];
/// Not looked into at all: the Recycle Bin and what Windows keeps for itself.
const SKIPPED: &[&str] = &["$recycle.bin", "system volume information"];

#[derive(Default)]
pub struct Listing {
    pub big: Vec<BigFile>,
    /// Files that may have a copy.
    pub candidates: Vec<Candidate>,
    pub files: u64,
    pub folders: u64,
    pub bytes: u64,
    pub closed_folders: u64,
    pub cloud_files: u64,
}

pub struct Candidate {
    pub size: u64,
    /// The same for every name (hard link) of one file on this drive.
    pub id: u64,
    pub path: String,
}

struct Dir {
    /// Folders are visited in the order of their IDs, which is the order of their records in the
    /// file table. On a spinning disk that makes the arm sweep the table instead of jumping in it.
    id: u64,
    path: String,
    protected: bool,
    depth: u32,
}

impl PartialEq for Dir {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}
impl Eq for Dir {}
impl PartialOrd for Dir {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Dir {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.id.cmp(&other.id)
    }
}

struct Queue {
    /// The lowest ID first.
    dirs: BinaryHeap<Reverse<Dir>>,
    working: usize,
}

pub fn list(root: &str, options: Options, threads: usize, keep_stamp: bool, progress: &Progress<Live>) -> Listing {
    let top = Dir { id: 0, path: root.to_owned(), protected: false, depth: 0 };
    let queue = Mutex::new(Queue { dirs: BinaryHeap::from([Reverse(top)]), working: 0 });
    let wake = Condvar::new();
    let parts: Vec<Listing> = std::thread::scope(|s| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                s.spawn(|| {
                    super::lower_priority();
                    worker(&queue, &wake, options, keep_stamp, progress)
                })
            })
            .collect();
        workers.into_iter().map(|w| w.join().unwrap_or_default()).collect()
    });
    let mut all = Listing::default();
    for part in parts {
        all.big.extend(part.big);
        all.candidates.extend(part.candidates);
        all.files += part.files;
        all.folders += part.folders;
        all.bytes += part.bytes;
        all.closed_folders += part.closed_folders;
        all.cloud_files += part.cloud_files;
    }
    all.big.sort_by_key(|b| Reverse(b.size));
    all.big.truncate(KEEP);
    all
}

fn worker(queue: &Mutex<Queue>, wake: &Condvar, options: Options, keep_stamp: bool, progress: &Progress<Live>) -> Listing {
    let mut mine = Listing::default();
    // 64 KB of entries per call.
    let mut buf = vec![0u64; 8192];
    let mut heap = BinaryHeap::new();
    let mut found = Vec::new();
    let (mut told_files, mut told_bytes) = (0, 0);
    loop {
        let dir = {
            let mut q = queue.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if progress.stopped() {
                    q.dirs.clear();
                }
                if let Some(Reverse(d)) = q.dirs.pop() {
                    q.working += 1;
                    break Some(d);
                }
                if q.working == 0 {
                    break None;
                }
                q = wake.wait(q).unwrap_or_else(|e| e.into_inner());
            }
        };
        let Some(dir) = dir else { break };
        read_dir(&dir, options, keep_stamp, &mut buf, &mut mine, &mut heap, &mut found);
        {
            let mut q = queue.lock().unwrap_or_else(|e| e.into_inner());
            q.dirs.extend(found.drain(..).map(Reverse));
            q.working -= 1;
        }
        wake.notify_all();
        if mine.files - told_files >= 500 {
            let (files, bytes) = (mine.files - told_files, mine.bytes - told_bytes);
            progress.update(|l| {
                l.files += files;
                l.bytes += bytes;
            });
            (told_files, told_bytes) = (mine.files, mine.bytes);
        }
    }
    wake.notify_all();
    let (files, bytes) = (mine.files - told_files, mine.bytes - told_bytes);
    progress.update(|l| {
        l.files += files;
        l.bytes += bytes;
    });
    mine.big = heap.into_iter().map(|Reverse(b)| b).collect();
    mine
}

fn read_dir(
    dir: &Dir,
    options: Options,
    keep_stamp: bool,
    buf: &mut [u64],
    out: &mut Listing,
    heap: &mut BinaryHeap<Reverse<BigFile>>,
    subdirs: &mut Vec<Dir>,
) {
    // "\\?\C:" alone would open the drive itself, not its top folder.
    let path = if dir.path.ends_with(':') { format!("{}\\", dir.path) } else { dir.path.clone() };
    let path = crate::win::wide(&path);
    let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
    let open = |access: u32| unsafe {
        CreateFileW(PCWSTR(path.as_ptr()), access, share, None, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, None).ok().map(Handle)
    };
    // Listing a folder would otherwise write down when it was last opened.
    let stamped = keep_stamp.then(|| open(FILE_LIST_DIRECTORY.0 | FILE_WRITE_ATTRIBUTES.0)).flatten();
    if let Some(h) = &stamped {
        super::read::keep_access_time(h);
    }
    let Some(handle) = stamped.or_else(|| open(FILE_LIST_DIRECTORY.0)) else {
        out.closed_folders += 1;
        return;
    };
    super::read::low_priority(&handle);
    // Each entry has the file's ID, so hard links are known without opening them.
    let bytes = buf.len() * 8;
    loop {
        let filled = unsafe {
            GetFileInformationByHandleEx(handle.0, FileIdBothDirectoryInfo, buf.as_mut_ptr().cast(), bytes as u32)
        };
        if filled.is_err() {
            break;
        }
        let raw: &[u8] = unsafe { std::slice::from_raw_parts(buf.as_ptr().cast(), bytes) };
        let mut at = 0usize;
        loop {
            let Some(e) = parse(&raw[at..]) else { break };
            entry(dir, &e, options, out, heap, subdirs);
            if e.next == 0 {
                break;
            }
            at += e.next;
        }
    }
}

/// One entry of FILE_ID_BOTH_DIR_INFO.
struct Entry {
    next: usize,
    size: u64,
    attributes: u32,
    /// For links and other reparse points, their tag.
    tag: u32,
    id: u64,
    name: Vec<u16>,
}

fn parse(b: &[u8]) -> Option<Entry> {
    let u32_at = |o: usize| Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?));
    let u64_at = |o: usize| Some(u64::from_le_bytes(b.get(o..o + 8)?.try_into().ok()?));
    let length = u32_at(60)? as usize;
    let name = b.get(104..104 + length)?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    Some(Entry { next: u32_at(0)? as usize, size: u64_at(40)?, attributes: u32_at(56)?, tag: u32_at(64)?, id: u64_at(96)?, name })
}

fn entry(
    dir: &Dir,
    e: &Entry,
    options: Options,
    out: &mut Listing,
    heap: &mut BinaryHeap<Reverse<BigFile>>,
    subdirs: &mut Vec<Dir>,
) {
    let name = &e.name[..];
    if name == [b'.' as u16] || name == [b'.' as u16, b'.' as u16] {
        return;
    }
    let attributes = e.attributes;
    // Followed, a link could lead in a circle or count a folder twice.
    if attributes & REPARSE != 0 && e.tag & NAME_SURROGATE != 0 {
        return;
    }
    let name = String::from_utf16_lossy(name);
    if attributes & DIRECTORY != 0 {
        let lower = name.to_lowercase();
        let top = dir.depth == 0 && options.protect;
        if top && SKIPPED.contains(&lower.as_str()) {
            return;
        }
        let protected = dir.protected
            || options.protect && ((dir.depth == 0 && OWNED.contains(&lower.as_str())) || lower == "appdata");
        out.folders += 1;
        subdirs.push(Dir { id: super::read::record(e.id), path: format!("{}\\{name}", dir.path), protected, depth: dir.depth + 1 });
        return;
    }
    // Online-only cloud files: reading them would download them.
    if attributes & (OFFLINE | RECALL_ON_OPEN | RECALL_ON_DATA_ACCESS) != 0 {
        out.cloud_files += 1;
        return;
    }
    let size = e.size;
    out.files += 1;
    out.bytes += size;
    let protected = dir.protected || options.protect && attributes & SYSTEM != 0;
    let wanted = heap.len() < KEEP || heap.peek().is_some_and(|Reverse(least)| size > least.size);
    let may_have_copy = size >= options.smallest.max(1) && !protected;
    if !wanted && !may_have_copy {
        return;
    }
    let path = format!("{}\\{name}", dir.path);
    if may_have_copy {
        out.candidates.push(Candidate { size, id: e.id, path: path.clone() });
    }
    if wanted {
        heap.push(Reverse(BigFile { size, path, protected }));
        if heap.len() > KEEP {
            heap.pop();
        }
    }
}

