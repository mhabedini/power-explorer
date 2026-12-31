//! Big and repeated files on one drive. It only reads, and as little as it can: the cheap tests
//! come first, so that most files are never opened. docs/design/overview.md gives the reasons.

mod read;
mod walk;

use crate::job::{Job, Progress};
use crate::win::{Handle, from_wide, wide};
use read::{COVERED, Reader};
use walk::Candidate;
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Instant;
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW};
use windows::Win32::System::Ioctl::IOCTL_STORAGE_QUERY_PROPERTY;
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
use windows::core::PCWSTR;

/// How many of the biggest files are kept.
pub const KEEP: usize = 200;

const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;

#[derive(Clone, Debug)]
pub struct Volume {
    pub letter: char,
    pub label: String,
    pub file_system: String,
    pub total: u64,
    pub free: u64,
    pub removable: bool,
    /// Windows runs from it.
    pub windows: bool,
}

impl Volume {
    /// How much of it is taken, from 0 to 1.
    pub fn full(&self) -> f32 {
        1.0 - self.free as f32 / self.total.max(1) as f32
    }

    pub fn root(&self) -> String {
        format!("{}:\\", self.letter)
    }
}

/// Drives with a letter that hold files here: not network or optical drives, nor an empty card reader.
pub fn volumes() -> Vec<Volume> {
    let mask = unsafe { GetLogicalDrives() };
    let windows = std::env::var("SystemDrive").ok().and_then(|s| s.chars().next()).map(|c| c.to_ascii_uppercase());
    (0..26u8)
        .filter(|i| mask & (1 << i) != 0)
        .filter_map(|i| {
            let letter = (b'A' + i) as char;
            let root = wide(&format!("{letter}:\\"));
            let kind = unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) };
            if kind != DRIVE_FIXED && kind != DRIVE_REMOVABLE {
                return None;
            }
            let (mut total, mut free) = (0u64, 0u64);
            unsafe { GetDiskFreeSpaceExW(PCWSTR(root.as_ptr()), None, Some(&mut total), Some(&mut free)) }.ok()?;
            let (mut label, mut fs) = ([0u16; 261], [0u16; 261]);
            unsafe {
                let _ = GetVolumeInformationW(PCWSTR(root.as_ptr()), Some(&mut label), None, None, None, Some(&mut fs));
            }
            Some(Volume {
                letter,
                label: from_wide(&label),
                file_system: from_wide(&fs),
                total,
                free,
                removable: kind == DRIVE_REMOVABLE,
                windows: Some(letter) == windows,
            })
        })
        .collect()
}

/// A spinning disk pays for every jump of its arm, so it gets one reader instead of several.
/// Some USB cases do not pass the question on. Then a drive without TRIM counts as spinning, since
/// reading an SSD the careful way only costs time, and the other way round costs the disk.
fn spinning(letter: char) -> bool {
    let Ok(volume) = Handle::open(&format!(r"\\.\{letter}:"), 0) else { return true };
    // StorageDeviceSeekPenaltyProperty (7) and StorageDeviceTrimProperty (8), standard query.
    let ask = |property: u32| {
        let mut query = [0u8; 12];
        query[..4].copy_from_slice(&property.to_le_bytes());
        let mut answer = [0u8; 16];
        volume.ioctl(IOCTL_STORAGE_QUERY_PROPERTY, &query, &mut answer).ok().map(|_| answer[8] != 0)
    };
    ask(7).unwrap_or_else(|| ask(8) != Some(true))
}

/// Whether Windows writes down when each file was last opened, which a read would cause.
fn stamps_access(letter: char) -> bool {
    let root = wide(&format!("{letter}:\\"));
    let mut fs = [0u16; 64];
    unsafe {
        let _ = GetVolumeInformationW(PCWSTR(root.as_ptr()), None, None, None, None, Some(&mut fs));
    }
    if from_wide(&fs) != "NTFS" {
        return true;
    }
    let setting = crate::win::reg_u64(r"SYSTEM\CurrentControlSet\Control\FileSystem", "NtfsDisableLastAccessUpdate");
    setting.is_none_or(|v| v & 1 == 0)
}

/// Lets every other program go first for the processor. Disk reads get low priority per file.
pub(crate) fn lower_priority() {
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
}

/// What to look for.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Find {
    #[default]
    Both,
    Big,
    Repeated,
}

/// How sure a match of copies is, from a likely guess to proof. Each is also a way to search, and
/// each needs more reading than the one before.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default, Hash)]
pub enum Check {
    /// The same name and size. Reads nothing.
    #[default]
    Names,
    /// The same size, and the same first and last 4 KB.
    Ends,
    /// Also the same in 16 pieces spread over the file.
    Spots,
    /// The same in every byte.
    Bytes,
}

impl Check {
    pub const ALL: [Check; 4] = [Check::Names, Check::Ends, Check::Spots, Check::Bytes];

    pub fn name(self) -> &'static str {
        match self {
            Check::Names => "Name and size",
            Check::Ends => "Start and end",
            Check::Spots => "Spot checks",
            Check::Bytes => "Every byte",
        }
    }

    /// What the search does while it runs this check.
    pub fn doing(self) -> &'static str {
        match self {
            Check::Names => "Matching names and sizes",
            Check::Ends => "Comparing the start and end of files",
            Check::Spots => "Checking pieces spread over each file",
            Check::Bytes => "Reading every byte",
        }
    }

    pub fn next(self) -> Option<Check> {
        Check::ALL.into_iter().find(|c| *c > self)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// Smaller files are not compared: their copies take little room.
    pub smallest: u64,
    /// Keep the folders of Windows and programs out of the comparison, and from deleting.
    pub protect: bool,
    pub find: Find,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct BigFile {
    pub size: u64,
    pub path: String,
    /// Belongs to Windows or a program, so it is not offered for deleting.
    pub protected: bool,
}

#[derive(Clone, Debug)]
pub struct Group {
    pub size: u64,
    pub paths: Vec<String>,
    /// How sure it is that these are copies.
    pub check: Check,
}

impl Group {
    /// The room that all copies but one take.
    pub fn extra(&self) -> u64 {
        self.size * (self.paths.len() as u64).saturating_sub(1)
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Stage {
    #[default]
    Listing,
    Check(Check),
}

/// What the page shows while the search goes on. Cheap to copy each frame.
#[derive(Clone, Default)]
pub struct Live {
    pub stage: Stage,
    pub files: u64,
    pub bytes: u64,
    /// Files, for the checks that read pieces of each.
    pub to_compare: u64,
    pub compared: u64,
    /// On a spinning disk, before the first reading: how many files it knows the place of.
    pub locating: bool,
    pub located: u64,
    /// Bytes, for reading every byte.
    pub to_read: u64,
    pub read: u64,
    /// When the stage began.
    pub since: Option<Instant>,
    /// Known once the listing is done.
    pub big: Arc<Vec<BigFile>>,
    /// The sets of copies as they stand. A set that a surer check has gone through is replaced
    /// by what that check found.
    pub groups: Vec<Arc<Group>>,
}

/// The next, surer check, and what it would read.
#[derive(Clone, Debug)]
pub struct Next {
    pub check: Check,
    pub files: u64,
    pub bytes: u64,
    /// A rough guess.
    pub seconds: f32,
}

#[derive(Clone, Default)]
pub struct Found {
    pub big: Vec<BigFile>,
    pub groups: Vec<Arc<Group>>,
    pub files: u64,
    pub folders: u64,
    pub bytes: u64,
    pub closed_folders: u64,
    pub cloud_files: u64,
    /// Files that could not be opened for comparing, mostly because another program holds them.
    pub unread: u64,
    pub seconds: f32,
    pub stopped: bool,
    pub spinning: bool,
    /// The surest check done so far, for all sets that are not proven yet.
    pub check: Option<Check>,
    pub next: Option<Next>,
    /// What [`resume`] needs to go on to the next check.
    pub carry: Option<Arc<Carry>>,
}

/// Lists the drive, then runs `checks` in turn. With no checks it only finds the biggest files.
pub fn start(root: String, options: Options, checks: Vec<Check>) -> Job<Live, Found> {
    start_as(root, options, checks, None)
}

/// `as_spinning` forces the way a spinning disk is read, for the tests.
fn start_as(root: String, options: Options, checks: Vec<Check>, as_spinning: Option<bool>) -> Job<Live, Found> {
    Job::start(move |progress| {
        let carry = list(&root, options, progress, as_spinning);
        let checks = if options.find == Find::Big { Vec::new() } else { checks };
        run(carry, &checks, progress)
    })
}

/// Goes on from where a search stopped, with surer checks. `gone` holds the files deleted since.
pub fn resume(carry: Arc<Carry>, checks: Vec<Check>, gone: HashSet<String>) -> Job<Live, Found> {
    Job::start(move |progress| {
        let mut carry = Arc::unwrap_or_clone(carry);
        carry.forget(&gone);
        run(carry, &checks, progress)
    })
}

/// A path without the prefix that lets Windows take long paths.
fn plain(path: &str) -> String {
    path.strip_prefix(r"\\?\").unwrap_or(path).to_owned()
}

/// How the drive is read.
#[derive(Clone, Copy)]
struct Disk {
    spinning: bool,
    removable: bool,
    threads: usize,
    keep_stamp: bool,
}

impl Disk {
    /// A rough time for a check, from what such disks do: a hard disk spends about 12 ms on each
    /// jump of its arm and streams 120 MB/s, a USB stick is slow at both, an SSD fast at both.
    fn guess(self, check: Check, files: u64, bytes: u64, located: bool) -> f32 {
        let (jump, rate) = if self.spinning {
            (0.012, 120e6)
        } else if self.removable {
            (0.002, 60e6)
        } else {
            (0.0002 / self.threads as f64, 1e9)
        };
        let files = files as f64;
        let seconds = match check {
            Check::Names => 0.0,
            // A trip to each head, a second one to the tails that still match, and on a hard disk
            // first a look in the file table for where each file lies.
            Check::Ends => files * jump * 1.5 + if self.spinning && !located { files * 0.0015 } else { 0.0 },
            Check::Spots => files * jump * read::PIECES as f64 + bytes as f64 / rate,
            Check::Bytes => files * jump + bytes as f64 / rate,
        };
        seconds as f32
    }
}

/// A search between its checks: what the next one starts from.
#[derive(Clone)]
pub struct Carry {
    /// Every file that shares its size with another one.
    items: Vec<Item>,
    disk: Disk,
    /// Where on the disk each file lies is known.
    located: bool,
    /// Still alike after the last check, with the set as shown.
    sets: Vec<(Vec<usize>, Arc<Group>)>,
    /// Read whole already, so proven.
    proven: Vec<Arc<Group>>,
    check: Option<Check>,
    unread: u64,
    seconds: f32,
    /// What the listing found.
    found: Found,
}

impl Carry {
    fn shown(&self) -> Vec<Arc<Group>> {
        self.proven.iter().cloned().chain(self.sets.iter().map(|(_, g)| g.clone())).collect()
    }

    fn forget(&mut self, gone: &HashSet<String>) {
        for item in &mut self.items {
            item.gone = gone.contains(&plain(&item.path));
        }
        let items = &self.items;
        for (members, _) in &mut self.sets {
            members.retain(|&i| !items[i].gone);
        }
        self.sets.retain(|(m, _)| m.len() > 1);
    }

    fn next(&self) -> Option<Next> {
        let check = self.check?.next()?;
        let (files, bytes) = if check == Check::Ends {
            let files = self.items.iter().filter(|i| !i.gone).count() as u64;
            (files, files * COVERED)
        } else {
            let members = self.sets.iter().flat_map(|(m, _)| m);
            let limit = if check == Check::Spots { read::SPOTS_WHOLE } else { u64::MAX };
            members.fold((0, 0), |(f, b), &i| (f + 1, b + self.items[i].size.min(limit)))
        };
        let seconds = self.disk.guess(check, files, bytes, self.located);
        (files > 0).then_some(Next { check, files, bytes, seconds })
    }

    /// Files of the same size and name, with nothing read.
    fn names(&mut self, progress: &Progress<Live>) {
        let mut by: HashMap<(u64, String), Vec<usize>> = HashMap::new();
        for (i, item) in self.items.iter().enumerate().filter(|(_, i)| !i.gone) {
            let name = item.path.rsplit('\\').next().unwrap_or_default().to_lowercase();
            by.entry((item.size, name)).or_default().push(i);
        }
        progress.update(|l| l.to_compare = self.items.len() as u64);
        self.proven.clear();
        self.sets = by.into_values().filter(|m| m.len() > 1).map(|m| (m.clone(), group_of(&self.items, &m, Check::Names))).collect();
        progress.update(|l| {
            l.compared = l.to_compare;
            l.groups = self.shown();
        });
    }

    /// The first and last 4 KB of every file that shares its size, whatever its name.
    fn ends(&mut self, progress: &Progress<Live>) {
        let Disk { spinning, threads, keep_stamp, .. } = self.disk;
        let mut order: Vec<usize> = (0..self.items.len()).filter(|&i| !self.items[i].gone).collect();
        progress.update(|l| l.to_compare = order.len() as u64);
        if spinning && !self.located {
            // Where each file begins on the disk, asked in the order of the file table, which lies
            // in one place. Then every read below goes the same way across the disk, never back.
            order.sort_by_key(|&i| read::record(self.items[i].id));
            progress.update(|l| l.locating = true);
            for (n, &i) in order.iter().enumerate() {
                if progress.stopped() {
                    return;
                }
                self.items[i].place = read::place(&self.items[i].path);
                if n % 64 == 63 {
                    progress.update(|l| l.located = n as u64 + 1);
                }
            }
            self.located = true;
            progress.update(|l| {
                l.locating = false;
                l.since = Some(Instant::now());
            });
        }
        let items = &self.items;
        if spinning {
            order.sort_by_key(|&i| items[i].place);
        }
        // A spinning disk reads all heads in one sweep, and the tails in a second one below.
        let looks = parallel(&order, threads, keep_stamp, progress, |reader, &i| {
            let look = reader.quick(&items[i].path, items[i].size, !spinning);
            progress.update(|l| l.compared += 1);
            look
        });
        let mut alike: HashMap<(u64, u128), Vec<usize>> = HashMap::new();
        for (&i, look) in order.iter().zip(looks) {
            match look.flatten() {
                Some(hash) => alike.entry((items[i].size, hash)).or_default().push(i),
                None if !progress.stopped() => self.unread += 1,
                None => {}
            }
        }
        let mut sets: Vec<Vec<usize>> = alike.into_values().filter(|m| m.len() > 1).collect();
        if spinning {
            // A second sweep, again in order of place: one short trip to the tail of each file
            // still alike. It spares reading whole files that only begin the same way.
            let mut order: Vec<(usize, usize)> =
                sets.iter().enumerate().flat_map(|(s, m)| m.iter().map(move |&i| (s, i))).collect();
            order.sort_by_key(|&(_, i)| items[i].place);
            progress.update(|l| l.to_compare += order.len() as u64);
            let tails = parallel(&order, threads, keep_stamp, progress, |reader, &(_, i)| {
                let tail = reader.tail(&items[i].path, items[i].size);
                progress.update(|l| l.compared += 1);
                tail
            });
            let mut split: HashMap<(usize, u128), Vec<usize>> = HashMap::new();
            for (&(s, i), tail) in order.iter().zip(tails) {
                match tail.flatten() {
                    Some(hash) => split.entry((s, hash)).or_default().push(i),
                    None if !progress.stopped() => self.unread += 1,
                    None => {}
                }
            }
            sets = split.into_values().filter(|m| m.len() > 1).collect();
        }
        // Files no bigger than both ends together have been read whole.
        self.proven.clear();
        self.sets.clear();
        for members in sets {
            if items[members[0]].size <= COVERED {
                self.proven.push(group_of(items, &members, Check::Bytes));
            } else {
                let group = group_of(items, &members, Check::Ends);
                self.sets.push((members, group));
            }
        }
        progress.update(|l| l.groups = self.shown());
    }

    /// Spot checks or every byte, of the files in each set still alike. Each set is replaced by
    /// what it splits into as soon as all of its files have been read.
    fn confirm(&mut self, check: Check, progress: &Progress<Live>) {
        let Disk { spinning, threads, keep_stamp, .. } = self.disk;
        let items = &self.items;
        let sets = std::mem::take(&mut self.sets);
        let files: u64 = sets.iter().map(|(m, _)| m.len() as u64).sum();
        let bytes: u64 = sets.iter().map(|(m, _)| items[m[0]].size * m.len() as u64).sum();
        progress.update(|l| {
            l.to_compare = files;
            l.to_read = bytes;
        });
        let unread = AtomicUsize::new(0);
        let hash = |reader: &mut Reader, i: usize| -> Option<u128> {
            let item = &items[i];
            let hash = if check == Check::Spots {
                reader.spots(&item.path, item.size)
            } else {
                let mut done = 0;
                let hash = reader.full(&item.path, |n| {
                    done += n;
                    progress.update(|l| l.read += n);
                    !progress.stopped()
                });
                if hash.is_none() {
                    // What it will not read comes off the total, so the bar stays true.
                    progress.update(|l| l.to_read = l.to_read.saturating_sub(item.size.saturating_sub(done)));
                }
                hash
            };
            progress.update(|l| l.compared += 1);
            if hash.is_none() && !progress.stopped() {
                unread.fetch_add(1, Relaxed);
            }
            hash
        };
        let split = |old: &Arc<Group>, hashes: HashMap<u128, Vec<usize>>| -> Vec<(Vec<usize>, Arc<Group>)> {
            // Spot checks read small files whole.
            let sure = if check == Check::Spots && old.size > read::SPOTS_WHOLE { Check::Spots } else { Check::Bytes };
            let new: Vec<_> =
                hashes.into_values().filter(|m| m.len() > 1).map(|m| (m.clone(), group_of(items, &m, sure))).collect();
            progress.update(|l| {
                l.groups.retain(|g| !Arc::ptr_eq(g, old));
                l.groups.extend(new.iter().map(|(_, g)| g.clone()));
            });
            new
        };
        let outcome: Vec<Option<Vec<(Vec<usize>, Arc<Group>)>>> = if spinning {
            // One file after the other in the order they lie on the disk.
            let mut order: Vec<(usize, usize)> =
                sets.iter().enumerate().flat_map(|(s, (m, _))| m.iter().map(move |&i| (s, i))).collect();
            order.sort_by_key(|&(_, i)| items[i].place);
            let mut left: Vec<usize> = sets.iter().map(|(m, _)| m.len()).collect();
            let mut hashes: Vec<HashMap<u128, Vec<usize>>> = vec![HashMap::new(); sets.len()];
            let mut out = vec![None; sets.len()];
            let mut reader = Reader::new(keep_stamp);
            for (s, i) in order {
                if progress.stopped() {
                    break;
                }
                let hash = hash(&mut reader, i);
                if progress.stopped() {
                    break;
                }
                if let Some(hash) = hash {
                    hashes[s].entry(hash).or_default().push(i);
                }
                left[s] -= 1;
                if left[s] == 0 {
                    out[s] = Some(split(&sets[s].1, std::mem::take(&mut hashes[s])));
                }
            }
            out
        } else {
            // Several sets at once, the most room first, so it shows first.
            let mut by_room: Vec<usize> = (0..sets.len()).collect();
            by_room.sort_by_key(|&s| Reverse(sets[s].1.extra()));
            let results = parallel(&by_room, threads, keep_stamp, progress, |reader, &s| {
                let mut hashes: HashMap<u128, Vec<usize>> = HashMap::new();
                for &i in &sets[s].0 {
                    if let Some(hash) = hash(reader, i) {
                        hashes.entry(hash).or_default().push(i);
                    }
                }
                (!progress.stopped()).then(|| split(&sets[s].1, hashes))
            });
            let mut out = vec![None; sets.len()];
            for (&s, result) in by_room.iter().zip(results) {
                out[s] = result.flatten();
            }
            out
        };
        // A set not finished stays as it was.
        for ((members, group), result) in sets.into_iter().zip(outcome) {
            match result {
                Some(new) => {
                    for (m, g) in new {
                        if g.check == Check::Bytes {
                            self.proven.push(g);
                        } else {
                            self.sets.push((m, g));
                        }
                    }
                }
                None => self.sets.push((members, group)),
            }
        }
        self.unread += unread.into_inner() as u64;
    }
}

/// Every file, with its size, from the folder listings.
fn list(root: &str, options: Options, progress: &Progress<Live>, as_spinning: Option<bool>) -> Carry {
    let began = Instant::now();
    lower_priority();
    let root = root.trim_end_matches('\\');
    let letter = root.chars().next().filter(|_| root.as_bytes().get(1) == Some(&b':'));
    let long = if letter.is_some() { format!(r"\\?\{root}") } else { root.to_owned() };
    let spinning = as_spinning.unwrap_or_else(|| letter.is_some_and(spinning));
    let removable = letter.is_some_and(|l| {
        let root = wide(&format!("{l}:\\"));
        unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) == DRIVE_REMOVABLE }
    });
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
    let threads = if spinning { 1 } else if removable { 2 } else { cores.clamp(2, 8) };
    let keep_stamp = letter.is_none_or(stamps_access);

    let listing = walk::list(&long, options, threads, keep_stamp, progress);
    let big: Vec<BigFile> = listing.big.into_iter().map(|b| BigFile { path: plain(&b.path), ..b }).collect();
    progress.update(|l| l.big = Arc::new(big.clone()));
    let found = Found {
        big,
        files: listing.files,
        folders: listing.folders,
        bytes: listing.bytes,
        closed_folders: listing.closed_folders,
        cloud_files: listing.cloud_files,
        spinning,
        ..Found::default()
    };

    // A file whose size nobody else has cannot have a copy. Hard links are one file under several
    // names, and deleting one name frees nothing, so each file counts once.
    let mut by_size: HashMap<u64, Vec<Candidate>> = HashMap::new();
    for c in listing.candidates {
        by_size.entry(c.size).or_default().push(c);
    }
    let mut items: Vec<Item> = Vec::new();
    for (size, mut files) in by_size.into_iter().filter(|(_, f)| f.len() > 1) {
        files.sort_by_key(|f| f.id);
        files.dedup_by_key(|f| f.id);
        if files.len() > 1 {
            items.extend(files.into_iter().map(|f| Item { size, id: f.id, path: f.path, place: u64::MAX, gone: false }));
        }
    }
    Carry {
        items,
        disk: Disk { spinning, removable, threads, keep_stamp },
        located: false,
        sets: Vec::new(),
        proven: Vec::new(),
        check: None,
        unread: 0,
        seconds: began.elapsed().as_secs_f32(),
        found,
    }
}

/// Runs `checks` in turn, each on what the one before left alike.
fn run(mut carry: Carry, checks: &[Check], progress: &Progress<Live>) -> Found {
    let began = Instant::now();
    lower_priority();
    progress.update(|l| {
        if let Some(&first) = checks.first() {
            l.stage = Stage::Check(first);
        }
        l.files = carry.found.files;
        l.bytes = carry.found.bytes;
        l.big = Arc::new(carry.found.big.clone());
        l.groups = carry.shown();
    });
    for &check in checks {
        if progress.stopped() {
            break;
        }
        progress.update(|l| {
            l.stage = Stage::Check(check);
            l.since = Some(Instant::now());
            (l.to_compare, l.compared, l.to_read, l.read, l.located) = (0, 0, 0, 0, 0);
        });
        match check {
            Check::Names => carry.names(progress),
            Check::Ends => carry.ends(progress),
            Check::Spots | Check::Bytes => carry.confirm(check, progress),
        }
        if !progress.stopped() {
            carry.check = Some(check);
        }
    }
    carry.seconds += began.elapsed().as_secs_f32();
    let mut found = carry.found.clone();
    found.groups = carry.shown();
    found.groups.sort_by_key(|g| Reverse(g.extra()));
    found.unread = carry.unread;
    found.check = carry.check;
    found.stopped = progress.stopped();
    found.seconds = carry.seconds;
    found.next = carry.next();
    if found.next.is_some() && !found.stopped {
        found.carry = Some(Arc::new(carry));
    }
    found
}

/// A file that has others of its size.
#[derive(Clone)]
struct Item {
    size: u64,
    id: u64,
    path: String,
    /// Where it begins on a spinning disk.
    place: u64,
    /// Deleted from the page since.
    gone: bool,
}

fn group_of(items: &[Item], members: &[usize], check: Check) -> Arc<Group> {
    let mut paths: Vec<String> = members.iter().map(|&i| plain(&items[i].path)).collect();
    paths.sort();
    Arc::new(Group { size: items[members[0]].size, paths, check })
}

/// Runs `work` on every item, on `threads` threads with a reader each. `None` for items not reached.
fn parallel<T: Sync, R: Send>(
    items: &[T],
    threads: usize,
    keep_stamp: bool,
    progress: &Progress<Live>,
    work: impl Fn(&mut Reader, &T) -> R + Sync,
) -> Vec<Option<R>> {
    let next = AtomicUsize::new(0);
    let parts: Vec<Vec<(usize, R)>> = std::thread::scope(|s| {
        let workers: Vec<_> = (0..threads.min(items.len()))
            .map(|_| {
                s.spawn(|| {
                    lower_priority();
                    let mut reader = Reader::new(keep_stamp);
                    let mut mine = Vec::new();
                    while !progress.stopped() {
                        let i = next.fetch_add(1, Relaxed);
                        let Some(item) = items.get(i) else { break };
                        mine.push((i, work(&mut reader, item)));
                    }
                    mine
                })
            })
            .collect();
        workers.into_iter().map(|w| w.join().unwrap_or_default()).collect()
    });
    let mut out: Vec<Option<R>> = (0..items.len()).map(|_| None).collect();
    for (i, r) in parts.into_iter().flatten() {
        out[i] = Some(r);
    }
    out
}

/// "1.4 GB", "820 MB", "12 KB".
pub fn size_text(bytes: u64) -> String {
    let b = bytes as f64;
    const K: f64 = 1024.0;
    if b >= K * K * K * K {
        format!("{:.1} TB", b / (K * K * K * K))
    } else if b >= K * K * K {
        format!("{:.1} GB", b / (K * K * K))
    } else if b >= K * K {
        format!("{:.0} MB", b / (K * K))
    } else {
        format!("{:.0} KB", (b / K).ceil())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn write(folder: &Path, name: &str, bytes: &[u8]) {
        std::fs::write(folder.join(name), bytes).unwrap();
    }

    fn names(g: &Group) -> Vec<String> {
        let mut n: Vec<_> = g.paths.iter().map(|p| Path::new(p).file_name().unwrap().to_string_lossy().into_owned()).collect();
        n.sort();
        n
    }

    fn sets(found: &Found) -> Vec<(Vec<String>, Check)> {
        let mut sets: Vec<_> = found.groups.iter().map(|g| (names(g), g.check)).collect();
        sets.sort();
        sets
    }

    #[test]
    fn finds_copies_but_not_look_alikes_or_hard_links() {
        let folder = crate::scratch::Scratch::new("files");
        std::fs::create_dir_all(folder.join("deeper")).unwrap();
        let big: Vec<u8> = (0..3_000_000u32).map(|i| (i * 7 % 251) as u8).collect();
        let mut middle = big.clone();
        middle[1_500_000] ^= 1;
        write(&folder, "a.bin", &big);
        write(&folder.join("deeper"), "copy of a.bin", &big);
        // Same size, same start and end, different middle: only the full read tells.
        write(&folder, "almost a.bin", &middle);
        std::fs::hard_link(folder.join("a.bin"), folder.join("link to a.bin")).unwrap();
        let small = vec![5u8; 5000];
        write(&folder, "s1", &small);
        write(&folder, "s2", &small);
        write(&folder, "tiny1", b"x");
        write(&folder, "tiny2", b"x");

        let root = folder.to_string_lossy().into_owned();
        let options = Options { smallest: 1000, protect: false, find: Find::Both };
        let both = [false, true]
            .map(|spin| start_as(root.clone(), options, vec![Check::Ends, Check::Bytes], Some(spin)).wait().unwrap());

        for mut found in both {
            found.groups.sort_by_key(|g| Reverse(g.size));
            assert_eq!(found.groups.len(), 2, "spinning {}: {:?}", found.spinning, found.groups);
            assert_eq!(found.groups[0].size, 3_000_000);
            let first = names(&found.groups[0]);
            assert_eq!(first.len(), 2);
            assert!(first.contains(&"copy of a.bin".to_owned()), "{first:?}");
            assert_eq!(names(&found.groups[1]), ["s1", "s2"]);
            assert!(found.groups.iter().all(|g| g.check == Check::Bytes));
            assert_eq!(found.files, 8);
            assert_eq!(found.big[0].size, 3_000_000);
            assert_eq!(found.check, Some(Check::Bytes));
            assert!(found.next.is_none() && !found.stopped);
        }
    }

    /// Step by step, each check on files made to fool the one before it.
    #[test]
    fn each_check_is_surer_than_the_last() {
        let folder = crate::scratch::Scratch::new("steps");
        for sub in ["one", "two"] {
            std::fs::create_dir_all(folder.join(sub)).unwrap();
        }
        // Each pair has its own content, of the same size as the others, and differs from its
        // partner, if at all, in one byte.
        let made = |seed: u32, at: Option<usize>| {
            let mut b: Vec<u8> = (0..3_000_000u32).map(|i| (i.wrapping_mul(seed) % 241) as u8).collect();
            if let Some(at) = at {
                b[at] ^= 1;
            }
            b
        };
        // Real copies under the same name.
        write(&folder.join("one"), "same.bin", &made(13, None));
        write(&folder.join("two"), "same.bin", &made(13, None));
        // Same name and size, different start: name and size alone is fooled.
        write(&folder.join("one"), "named.bin", &made(17, None));
        write(&folder.join("two"), "named.bin", &made(17, Some(20)));
        // A renamed copy, which name and size misses.
        write(&folder.join("one"), "renamed.bin", &made(19, None));
        write(&folder.join("two"), "other name.bin", &made(19, None));
        // Different in the middle, inside the ninth piece that a spot check reads.
        write(&folder.join("one"), "spot a.bin", &made(23, None));
        write(&folder.join("two"), "spot b.bin", &made(23, Some(1_600_000)));
        // Different between two pieces: only every byte tells.
        write(&folder.join("one"), "gap a.bin", &made(29, None));
        write(&folder.join("two"), "gap b.bin", &made(29, Some(1_500_000)));

        let root = folder.to_string_lossy().into_owned();
        let options = Options { smallest: 1000, protect: false, find: Find::Repeated };
        for spin in [false, true] {
            let mut found = start_as(root.clone(), options, vec![Check::Names], Some(spin)).wait().unwrap();
            let mut steps = vec![sets(&found)];
            while let Some(next) = found.next.clone() {
                let carry = found.carry.take().unwrap();
                found = resume(carry, vec![next.check], HashSet::new()).wait().unwrap();
                assert_eq!(found.check, Some(next.check));
                steps.push(sets(&found));
            }
            let pair = |a: &str, b: &str, c: Check| (vec![a.to_owned(), b.to_owned()], c);
            let ends = vec![
                pair("gap a.bin", "gap b.bin", Check::Ends),
                pair("other name.bin", "renamed.bin", Check::Ends),
                pair("same.bin", "same.bin", Check::Ends),
                pair("spot a.bin", "spot b.bin", Check::Ends),
            ];
            assert_eq!(steps[0], [pair("named.bin", "named.bin", Check::Names), pair("same.bin", "same.bin", Check::Names)]);
            assert_eq!(steps[1], ends, "spinning {spin}");
            assert_eq!(
                steps[2],
                [
                    pair("gap a.bin", "gap b.bin", Check::Spots),
                    pair("other name.bin", "renamed.bin", Check::Spots),
                    pair("same.bin", "same.bin", Check::Spots)
                ]
            );
            assert_eq!(steps[3], [pair("other name.bin", "renamed.bin", Check::Bytes), pair("same.bin", "same.bin", Check::Bytes)]);
            assert_eq!(steps.len(), 4);
        }
        // A file deleted between steps is not read again.
        let mut found = start_as(root.clone(), options, vec![Check::Ends], Some(false)).wait().unwrap();
        let gone = HashSet::from([plain(&folder.join("two").join("same.bin").to_string_lossy())]);
        found = resume(found.carry.take().unwrap(), vec![Check::Bytes], gone).wait().unwrap();
        assert_eq!(sets(&found), [(vec!["other name.bin".to_owned(), "renamed.bin".to_owned()], Check::Bytes)]);
    }

    /// Every file of the test folder has a place on the disk, so the arm's way can be planned.
    #[test]
    fn files_have_a_place_on_the_disk() {
        let folder = crate::scratch::Scratch::new("place");
        let file = folder.join("file");
        std::fs::write(&file, vec![1u8; 200_000]).unwrap();
        let place = read::place(&file.to_string_lossy());
        assert_ne!(place, u64::MAX);
    }

    #[test]
    fn sizes_read_well() {
        assert_eq!(size_text(1), "1 KB");
        assert_eq!(size_text(5 << 20), "5 MB");
        assert_eq!(size_text(3 << 30), "3.0 GB");
    }

    /// `TOOLBOX_DRIVE=F cargo test --release spinning_disk -- --ignored --nocapture`: watches a search
    /// of that drive for up to twenty minutes, then stops it.
    #[test]
    #[ignore = "reads a drive named in TOOLBOX_DRIVE"]
    fn spinning_disk() {
        let letter = std::env::var("TOOLBOX_DRIVE").unwrap_or_else(|_| "F".into()).chars().next().unwrap();
        eprintln!("{letter}: spinning {}, stamps access {}", spinning(letter), stamps_access(letter));
        let job = start(format!("{letter}:\\"), Options { smallest: 1 << 20, protect: true, find: Find::Both }, vec![Check::Ends, Check::Bytes]);
        let began = Instant::now();
        let mut stage = Stage::Listing;
        while job.poll().is_none() {
            let l = job.live();
            if l.stage != stage {
                eprintln!("{:>5.1} s: {:?} done, {} files, {}", began.elapsed().as_secs_f32(), stage, l.files, size_text(l.bytes));
                stage = l.stage;
            }
            if began.elapsed().as_millis() % 10_000 < 100 {
                eprintln!(
                    "{:>5.1} s: {:?}, {} files, {}, located {}, compared {} of {}, read {} of {}, {} sets",
                    began.elapsed().as_secs_f32(),
                    l.stage,
                    l.files,
                    size_text(l.bytes),
                    l.located,
                    l.compared,
                    l.to_compare,
                    size_text(l.read),
                    size_text(l.to_read),
                    l.groups.len()
                );
            }
            let measure = std::env::var("TOOLBOX_UNTIL_READING").is_ok();
            if began.elapsed().as_secs() > 1200 || measure && l.stage == Stage::Check(Check::Bytes) {
                job.stop();
                eprintln!("stopped at {:?}: {} of {} read", l.stage, size_text(l.read), size_text(l.to_read));
                let _ = job.wait();
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let l = job.live();
        eprintln!("{:>5.1} s: done, {} sets, {} read", began.elapsed().as_secs_f32(), l.groups.len(), size_text(l.read));
    }

    #[test]
    #[ignore = "reads the whole Windows drive"]
    fn scans_the_windows_drive() {
        let job = start("C:\\".into(), Options { smallest: 1 << 20, protect: true, find: Find::Both }, vec![Check::Ends, Check::Bytes]);
        let found = job.wait().unwrap();
        eprintln!(
            "{} files, {} folders, {} in {:.1} s, {} groups, {} extra, {} closed, {} unread, spinning {}",
            found.files,
            found.folders,
            size_text(found.bytes),
            found.seconds,
            found.groups.len(),
            size_text(found.groups.iter().map(|g| g.extra()).sum()),
            found.closed_folders,
            found.unread,
            found.spinning
        );
        for b in found.big.iter().take(5) {
            eprintln!("big {} {}", size_text(b.size), b.path);
        }
    }
}
