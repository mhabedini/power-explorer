//! The part of the search that runs in the service: it keeps the names of all drives, and answers
//! with those that match. It runs with the rights of Windows itself, so it does as little as
//! possible: it reads names, never what is in a file, and it is given words, never a path. Each
//! user only gets the names in folders that this user could list as well.

use super::folder::{Tree, Watch};
use super::journal;
use super::names::{Hit, Mark, Names};
use super::text::Query;
use super::{DriveState, File, Found};
use crate::files::Volume;
use crate::win::{Handle, wide};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, RwLock};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HANDLE, HLOCAL, LocalFree, WIN32_ERROR};
use windows::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo, SDDL_REVISION_1, SE_FILE_OBJECT};
use windows::Win32::Security::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Pipes::ImpersonateNamedPipeClient;
use windows::Win32::System::Threading::{GetCurrentThread, OpenThreadToken, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN, THREAD_MODE_BACKGROUND_END};
use windows::core::{BOOL, Owned, PCWSTR, Result};

/// The journal is looked at this often while someone searches, and otherwise. It costs next to
/// nothing, and what changed last is still in memory then.
const SOON: Duration = Duration::from_millis(700);
const LATER: Duration = Duration::from_secs(60);
/// How long after a question it counts as being searched.
const WARM: Duration = Duration::from_secs(15);
/// The names are written to disk again when the journal went on this far: rarely, for the sake of
/// the drive, but before the journal forgets what the saved names lack.
const SAVE_AFTER: i64 = 12 << 20;
/// For looking up who may see what. The rest comes with the next question.
const PATIENCE: Duration = Duration::from_millis(120);

#[derive(Default)]
struct About {
    reading: bool,
    count: usize,
    problem: Option<u32>,
}

struct Drive {
    /// "C:\", or a folder in a test.
    root: String,
    letter: char,
    serial: u32,
    /// It knows rights at all. exFAT does not.
    rights: bool,
    names: RwLock<Names>,
    about: Mutex<About>,
}

/// Who asks.
pub struct Caller {
    token: Owned<HANDLE>,
    /// The same for the same sign-in with the same rights.
    id: (u64, u64),
}

/// The file system knows who may do what (FILE_PERSISTENT_ACLS).
const RIGHTS_ARE_KEPT: u32 = 8;

type Rights = HashMap<((u64, u64), char, u32), bool>;

pub struct Keeper {
    /// Where the names are saved. Nobody but Windows and administrators may read it.
    place: PathBuf,
    on: AtomicBool,
    drives: RwLock<Vec<Arc<Drive>>>,
    /// When something was last asked, and whether the keeper is to end.
    asked: Mutex<(Option<Instant>, bool)>,
    wake: Condvar,
    /// Which folders each user may list, as found out before.
    seen: Mutex<Rights>,
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

impl Keeper {
    pub fn new(place: PathBuf) -> Self {
        let on = AtomicBool::new(place.join("on").exists());
        Self { place, on, drives: RwLock::default(), asked: Mutex::default(), wake: Condvar::new(), seen: Mutex::default() }
    }

    fn all(&self) -> Vec<Arc<Drive>> {
        self.drives.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Someone is about to search: look at the journal at once.
    pub fn nudge(&self) {
        let mut asked = lock(&self.asked);
        let cold = asked.0.is_none_or(|t| t.elapsed() > SOON);
        asked.0 = Some(Instant::now());
        if cold {
            self.wake.notify_all();
        }
    }

    /// Reads the drives from now on, or forgets all names.
    pub fn set(&self, on: bool) -> std::io::Result<()> {
        if on {
            make_private(&self.place)?;
            std::fs::write(self.place.join("on"), b"")?;
        } else {
            forget(&self.place)?;
        }
        self.on.store(on, Relaxed);
        self.nudge();
        self.wake.notify_all();
        Ok(())
    }

    pub fn end(&self) {
        lock(&self.asked).1 = true;
        self.wake.notify_all();
    }

    fn ends(&self) -> bool {
        lock(&self.asked).1
    }

    /// Keeps the names until [`Self::end`]. Sleeps nearly all the time.
    pub fn run(&self, drives: impl Fn() -> Vec<Volume>) {
        let mut followers: Vec<Follower> = Vec::new();
        let mut looked: Option<Instant> = None;
        while !self.ends() {
            let on = self.on.load(Relaxed);
            if !on {
                followers.clear();
                self.drives.write().unwrap_or_else(|e| e.into_inner()).clear();
                lock(&self.seen).clear();
                looked = None;
            } else if looked.is_none_or(|t| t.elapsed() > LATER - SOON) {
                looked = Some(Instant::now());
                self.look_at_drives(&mut followers, drives());
            }
            for f in &mut followers {
                if self.ends() || !self.on.load(Relaxed) {
                    break;
                }
                f.step(self);
            }
            let asked = lock(&self.asked);
            // It may have been switched meanwhile.
            if asked.1 || self.on.load(Relaxed) != on {
                continue;
            }
            let warm = asked.0.is_some_and(|t| t.elapsed() < WARM);
            let pause = if !on { Duration::from_secs(3600) } else if warm { SOON } else { LATER };
            drop(self.wake.wait_timeout(asked, pause));
        }
        for f in &mut followers {
            f.save(self, 0);
        }
    }

    fn look_at_drives(&self, followers: &mut Vec<Follower>, volumes: Vec<Volume>) {
        let there: Vec<(Volume, u32, u32)> = volumes.into_iter().filter(|v| !v.removable).filter_map(|v| serial(&v.root()).map(|(s, f)| (v, s, f))).collect();
        followers.retain(|f| there.iter().any(|(v, s, _)| v.letter == f.drive.letter && *s == f.drive.serial));
        for (volume, serial, features) in there {
            if followers.iter().any(|f| f.drive.letter == volume.letter) {
                continue;
            }
            let drive = Drive::new(volume.root(), volume.letter, serial, features & RIGHTS_ARE_KEPT != 0);
            followers.push(Follower::new(drive, volume.file_system == "NTFS", !is_external(volume.letter)));
        }
        *self.drives.write().unwrap_or_else(|e| e.into_inner()) = followers.iter().map(|f| f.drive.clone()).collect();
    }

    pub fn state(&self) -> super::State {
        let all = self.all();
        let drives = all.iter().map(|d| {
            let about = lock(&d.about);
            DriveState { letter: d.letter, names: about.count as u64, reading: about.reading, problem: about.problem }
        });
        super::State { on: self.on.load(Relaxed), drives: drives.collect() }
    }

    /// The best names that `caller` may see.
    pub fn find(&self, typed: &str, most: usize, caller: &Caller) -> Found {
        self.nudge();
        let state = self.state();
        let query = Query::new(typed);
        let most = most.min(100);
        let threads = std::thread::available_parallelism().map_or(2, |t| t.get()).min(8);
        let since = Instant::now();
        let drives = self.all();
        let mut deep = most * 8;
        loop {
            let mut all: Vec<(Hit, usize)> = Vec::new();
            for (i, d) in drives.iter().enumerate() {
                let names = d.names.read().unwrap_or_else(|e| e.into_inner());
                all.extend(names.find(&query, deep, threads).into_iter().map(|h| (h, i)));
            }
            let cut = all.len() >= deep;
            all.sort_unstable();
            let (mut files, mut more) = (Vec::new(), false);
            for (hit, i) in all {
                let drive = &drives[i];
                let shown = drive.names.read().unwrap_or_else(|e| e.into_inner()).show(hit);
                let Some((name, folder, number, is_folder)) = shown else { continue };
                let folder = format!("{}{folder}", drive.root);
                let Some(may) = self.may_list(caller, drive, number, &folder, since) else {
                    more = true;
                    continue;
                };
                if may {
                    files.push(File { name, folder, is_folder, score: hit.score });
                    if files.len() == most {
                        break;
                    }
                }
            }
            // The best ones may all belong to someone else.
            if files.len() >= most || !cut || more || deep > 5000 {
                return Found { files, more, state };
            }
            deep *= 8;
        }
    }

    /// Whether this user could list a folder, and so see the names in it. `None` when there is no
    /// time left to find out.
    fn may_list(&self, caller: &Caller, drive: &Drive, number: u32, folder: &str, since: Instant) -> Option<bool> {
        if !drive.rights {
            return Some(true);
        }
        let key = (caller.id, drive.letter, number);
        if let Some(known) = lock(&self.seen).get(&key) {
            return Some(*known);
        }
        if since.elapsed() > PATIENCE {
            return None;
        }
        let may = caller.may_list(folder).unwrap_or(false);
        let mut seen = lock(&self.seen);
        if seen.len() > 200_000 {
            seen.clear();
        }
        seen.insert(key, may);
        Some(may)
    }
}

impl Drive {
    fn new(root: String, letter: char, serial: u32, rights: bool) -> Arc<Self> {
        Arc::new(Self { root, letter, serial, rights, names: RwLock::default(), about: Mutex::new(About { reading: true, ..Default::default() }) })
    }
}

/// How the names of a drive are kept up to date.
enum Source {
    Journal,
    /// With what tells of changes, unless that would keep a drive from being taken out.
    Folder(Tree, Option<Watch>),
}

pub struct Follower {
    drive: Arc<Drive>,
    source: Source,
    watched: bool,
    /// Up to where it was read, and saved.
    mark: Mark,
    saved: i64,
    ready: bool,
}

impl Follower {
    fn new(drive: Arc<Drive>, ntfs: bool, watched: bool) -> Self {
        let source = if ntfs { Source::Journal } else { Source::Folder(Tree::new(&drive.root), None) };
        Self { drive, source, watched, mark: Mark::default(), saved: 0, ready: false }
    }

    fn file(&self, keeper: &Keeper) -> PathBuf {
        keeper.place.join(format!("{:08x}.names", self.drive.serial))
    }

    fn step(&mut self, keeper: &Keeper) {
        let done = match &self.source {
            Source::Journal => self.step_journal(keeper),
            Source::Folder(..) => self.step_folder(keeper),
        };
        let mut about = lock(&self.drive.about);
        about.reading = !self.ready && done.is_ok();
        about.problem = done.as_ref().err().map(|e| WIN32_ERROR::from_error(e).map_or(e.code().0 as u32, |w| w.0));
        drop(about);
        // Going through the folders is slower, but asks for no more than reading them.
        if done.is_err() && !self.ready && matches!(self.source, Source::Journal) {
            self.source = Source::Folder(Tree::new(&self.drive.root), None);
            lock(&self.drive.about).reading = true;
            let _ = self.step_folder(keeper);
        }
    }

    fn step_journal(&mut self, keeper: &Keeper) -> Result<()> {
        let drive = journal::open(self.drive.letter)?;
        let now = journal::journal(&drive)?;
        if !self.ready {
            if let Some((names, mark)) = Names::load(&self.file(keeper))
                && mark.serial == self.drive.serial
                && mark.journal == now.id
                && (now.first..=now.next).contains(&mark.next)
            {
                self.put(names);
                (self.mark, self.saved) = (mark, mark.next);
            }
        }
        // Too much happened since, or the journal was begun anew.
        if !self.ready || now.id != self.mark.journal || self.mark.next < now.first || self.mark.next > now.next {
            let about = &self.drive.about;
            let list = gently(|| {
                journal::list(&drive, |n| {
                    lock(about).count = n;
                    !keeper.ends() && keeper.on.load(Relaxed)
                })
            })?;
            let Some(names) = list else { return Ok(()) };
            self.put(names);
            // From before the list was begun, so that nothing is missed.
            self.mark = Mark { serial: self.drive.serial, journal: now.id, next: now.next };
            self.save(keeper, 0);
        }
        if self.mark.next == now.next {
            return Ok(());
        }
        let mut changes = Vec::new();
        self.mark.next = journal::follow(&drive, now.id, self.mark.next, &mut |c| changes.push(c.clone()))?;
        drop(drive);
        if changes.iter().any(|c| c.changes_rights() && c.is_folder) {
            let folders: std::collections::HashSet<u32> = changes.iter().filter(|c| c.is_folder && c.changes_rights()).map(|c| c.number as u32).collect();
            lock(&keeper.seen).retain(|(_, letter, folder), _| *letter != self.drive.letter || !folders.contains(folder));
        }
        self.change(|names| {
            changes.iter().for_each(|c| c.apply(names));
            names.settle();
        });
        self.save(keeper, SAVE_AFTER);
        Ok(())
    }

    fn step_folder(&mut self, keeper: &Keeper) -> Result<()> {
        let drive = self.drive.clone();
        let Source::Folder(tree, watch) = &mut self.source else { return Ok(()) };
        let mut whole = !self.ready;
        if let Some(watch) = watch {
            whole |= !watch.follow(tree, |put| put(&mut drive.names.write().unwrap_or_else(|e| e.into_inner())))?;
        }
        if whole {
            if watch.is_none() && self.watched {
                *watch = Watch::new(Path::new(&drive.root)).ok();
            }
            let list = gently(|| {
                tree.list(|n| {
                    lock(&drive.about).count = n;
                    !keeper.ends() && keeper.on.load(Relaxed)
                })
            });
            if let Some(names) = list.map_err(|e| windows::core::Error::from(e))? {
                self.put(names);
            }
        } else {
            self.change(|_| {});
        }
        Ok(())
    }

    fn put(&mut self, names: Names) {
        lock(&self.drive.about).count = names.len();
        *self.drive.names.write().unwrap_or_else(|e| e.into_inner()) = names;
        self.ready = true;
    }

    fn change(&self, how: impl FnOnce(&mut Names)) {
        let mut names = self.drive.names.write().unwrap_or_else(|e| e.into_inner());
        how(&mut names);
        let (count, worn) = (names.len(), names.is_worn());
        drop(names);
        lock(&self.drive.about).count = count;
        if worn {
            // Only this thread changes them, so searches go on while this is made.
            let fresh = self.drive.names.read().unwrap_or_else(|e| e.into_inner()).fresh();
            *self.drive.names.write().unwrap_or_else(|e| e.into_inner()) = fresh;
        }
    }

    /// Writes the names down when the journal went on by more than `least` since the last time.
    fn save(&mut self, keeper: &Keeper, least: i64) {
        if !self.ready || !matches!(self.source, Source::Journal) || !keeper.on.load(Relaxed) || self.mark.next - self.saved <= least {
            return;
        }
        let names = self.drive.names.read().unwrap_or_else(|e| e.into_inner());
        if names.save(&self.file(keeper), self.mark).is_ok() {
            self.saved = self.mark.next;
        }
    }
}

/// Runs something that reads much, after everything else that wants the drive or the processor.
fn gently<R>(what: impl FnOnce() -> R) -> R {
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN) };
    let done = what();
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_END) };
    done
}

/// The number a drive got when it was formatted, and what its file system can do.
fn serial(root: &str) -> Option<(u32, u32)> {
    let (root, mut serial, mut features) = (wide(root), 0, 0);
    unsafe { GetVolumeInformationW(PCWSTR(root.as_ptr()), None, Some(&mut serial), None, Some(&mut features), None).ok()? };
    Some((serial, features))
}

/// Whether the drive hangs on a cable that may be pulled out.
fn is_external(letter: char) -> bool {
    const FIREWIRE: u8 = 4;
    const USB: u8 = 7;
    let Ok(drive) = Handle::open(&format!(r"\\.\{letter}:"), 0) else { return true };
    let mut answer = [0u8; 1024];
    // The device itself, standard query. Its connection is a number at byte 28.
    let asked = drive.ioctl(windows::Win32::System::Ioctl::IOCTL_STORAGE_QUERY_PROPERTY, &[0; 12], &mut answer);
    asked.is_err() || matches!(answer[28], FIREWIRE | USB)
}

// --- Rights ---

impl Caller {
    /// The user at the other end of a pipe, after the first read from it.
    pub fn on(pipe: HANDLE) -> Result<Self> {
        unsafe {
            ImpersonateNamedPipeClient(pipe)?;
            let caller = Self::of_thread();
            back_to_self();
            caller
        }
    }

    unsafe fn of_thread() -> Result<Self> {
        unsafe {
            let mut token = HANDLE::default();
            OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, true, &mut token)?;
            let token = Owned::new(token);
            let mut about = TOKEN_STATISTICS::default();
            let size = size_of::<TOKEN_STATISTICS>() as u32;
            GetTokenInformation(*token, TokenStatistics, Some((&raw mut about).cast()), size, &mut 0)?;
            let whole = |id: windows::Win32::Foundation::LUID| (id.HighPart as u64) << 32 | id.LowPart as u64;
            Ok(Self { token, id: (whole(about.AuthenticationId), whole(about.ModifiedId)) })
        }
    }

    /// Whether this user may list the folder. Only its rights are read.
    fn may_list(&self, folder: &str) -> Result<bool> {
        let path = wide(&format!(r"\\?\{folder}"));
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
        let how = FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT;
        unsafe {
            let folder = Handle(CreateFileW(PCWSTR(path.as_ptr()), READ_CONTROL.0, share, None, OPEN_EXISTING, how, None)?);
            let mut rights = PSECURITY_DESCRIPTOR::default();
            let what = OWNER_SECURITY_INFORMATION | GROUP_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
            GetSecurityInfo(folder.0, SE_FILE_OBJECT, what, None, None, None, None, Some(&mut rights)).ok()?;
            let map = GENERIC_MAPPING {
                GenericRead: FILE_GENERIC_READ.0,
                GenericWrite: FILE_GENERIC_WRITE.0,
                GenericExecute: FILE_GENERIC_EXECUTE.0,
                GenericAll: FILE_ALL_ACCESS.0,
            };
            let (mut used, mut size) = (PRIVILEGE_SET::default(), size_of::<PRIVILEGE_SET>() as u32);
            let (mut granted, mut may) = (0, BOOL(0));
            let asked = AccessCheck(rights, *self.token, FILE_LIST_DIRECTORY.0, &map, Some(&mut used), &mut size, &mut granted, &mut may);
            LocalFree(Some(HLOCAL(rights.0)));
            asked?;
            Ok(may.as_bool())
        }
    }
}

/// Goes on as the service. It must never go on as someone else by mistake.
fn back_to_self() {
    if unsafe { RevertToSelf() }.is_err() {
        std::process::abort();
    }
}

/// Makes the folder for the names, which only Windows and administrators may open.
fn make_private(folder: &Path) -> std::io::Result<()> {
    if folder.is_dir() {
        return Ok(());
    }
    let rules = wide("D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)");
    let path = wide(&folder.to_string_lossy());
    unsafe {
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        ConvertStringSecurityDescriptorToSecurityDescriptorW(PCWSTR(rules.as_ptr()), SDDL_REVISION_1, &mut descriptor, None)?;
        let security = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: descriptor.0, bInheritHandle: false.into() };
        let made = CreateDirectoryW(PCWSTR(path.as_ptr()), Some(&security));
        LocalFree(Some(HLOCAL(descriptor.0)));
        Ok(made?)
    }
}

/// Deletes the saved names, and nothing else that may be there.
pub fn forget(place: &Path) -> std::io::Result<()> {
    let ours = |name: &str| name == "on" || name.ends_with(".names") || name.ends_with(".names.new");
    for file in std::fs::read_dir(place).into_iter().flatten().flatten() {
        if ours(&file.file_name().to_string_lossy()) {
            std::fs::remove_file(file.path())?;
        }
    }
    let _ = std::fs::remove_dir(place);
    Ok(())
}

#[cfg(test)]
pub mod tests {
    use super::*;

    impl Caller {
        /// Whoever runs the test, as a pipe would show it.
        pub fn me() -> Self {
            unsafe {
                ImpersonateSelf(SecurityIdentification).unwrap();
                let me = Self::of_thread();
                back_to_self();
                me.unwrap()
            }
        }
    }

    pub fn keeper_of(root: &Path) -> (Keeper, Follower) {
        let keeper = Keeper::new(root.with_extension("place"));
        keeper.on.store(true, Relaxed);
        let drive = Drive::new(format!("{}\\", root.display()), 'T', 1, true);
        *keeper.drives.write().unwrap() = vec![drive.clone()];
        (keeper, Follower::new(drive, false, true))
    }

    fn private(folder: &Path, rules: &str) {
        let done = std::process::Command::new("icacls").arg(folder).args(rules.split(' ')).output().unwrap();
        assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
    }

    #[test]
    fn each_user_gets_only_what_they_may_list() {
        let root = crate::scratch::Scratch::new("keeper");
        for name in ["mine", "theirs/deep"] {
            std::fs::create_dir_all(root.join(name)).unwrap();
            std::fs::write(root.join(name).join("diary.txt"), "x").unwrap();
        }
        std::fs::write(root.join("theirs/diary 2.txt"), "x").unwrap();
        let (keeper, mut follower) = keeper_of(&root);
        follower.step(&keeper);
        assert!(follower.ready && lock(&follower.drive.about).problem.is_none());
        let me = Caller::me();
        let found = |keeper: &Keeper| -> Vec<String> {
            // On a busy computer the rights take several looks, as in the window of the search.
            let answer = std::iter::repeat_with(|| keeper.find("diary", 20, &me)).take(50).find(|f| !f.more).unwrap();
            let mut all: Vec<_> = answer.files.iter().map(|f| f.path().strip_prefix(&root.to_string_lossy().into_owned()).unwrap().to_owned()).collect();
            all.sort();
            all
        };
        assert_eq!(found(&keeper), [r"\mine\diary.txt", r"\theirs\deep\diary.txt", r"\theirs\diary 2.txt"]);
        // As the folder of another user: this one may read its rights, but not list it.
        let me_name = std::env::var("USERNAME").unwrap();
        private(&root.join("theirs"), &format!("/inheritance:r /grant:r {me_name}:(OI)(CI)(RC,WDAC,DE,RA,S)"));
        lock(&keeper.seen).clear();
        assert_eq!(found(&keeper), [r"\mine\diary.txt"]);
        // Found out once, it is known until the rights change.
        assert!(lock(&keeper.seen).len() == 3);
        private(&root.join("theirs"), "/reset");
        private(&root.join("theirs"), "/reset /T");
        // What changed is there at the next look.
        std::fs::write(root.join("mine/diary 3.txt"), "x").unwrap();
        let since = Instant::now();
        while !found(&keeper).contains(&r"\mine\diary 3.txt".to_owned()) {
            assert!(since.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(20));
            follower.step(&keeper);
        }
    }

    #[test]
    fn an_unreadable_drive_tells_why() {
        let root = std::env::temp_dir().join("toolbox there is no such folder");
        let (keeper, mut follower) = keeper_of(&root);
        follower.step(&keeper);
        let state = keeper.state();
        assert!(!follower.ready && !state.drives[0].reading);
        assert_eq!(state.drives[0].problem, Some(3));
    }

    #[test]
    fn it_ends_and_forgets_when_told() {
        let folder = crate::scratch::Scratch::new("names place");
        let place = folder.join("names");
        let keeper = Arc::new(Keeper::new(place.clone()));
        let runs = std::thread::spawn({
            let keeper = keeper.clone();
            move || keeper.run(Vec::new)
        });
        // Nothing is read before someone turns it on.
        assert!(!keeper.state().on && keeper.all().is_empty());
        std::fs::create_dir_all(&place).unwrap();
        std::fs::write(place.join("on"), "").unwrap();
        std::fs::write(place.join("0000.names"), "").unwrap();
        std::fs::write(place.join("other.txt"), "").unwrap();
        assert!(Keeper::new(place.clone()).state().on);
        forget(&place).unwrap();
        assert!(!place.join("on").exists() && !place.join("0000.names").exists() && place.join("other.txt").exists());
        let since = Instant::now();
        keeper.end();
        runs.join().unwrap();
        assert!(since.elapsed() < Duration::from_secs(1));
    }
}
