//! Drives of other kinds, such as exFAT, which have no journal: every folder is listed once, and
//! Windows then tells of changes. Files get numbers of our own.

use super::names::{Names, TOP};
use crate::win::{Handle, wide};
use std::collections::HashMap;
use std::path::Path;
use windows::Win32::Foundation::{ERROR_IO_INCOMPLETE, HANDLE};
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Threading::CreateEventW;
use windows::core::{Owned, PCWSTR, Result};
use xxhash_rust::xxh3::xxh3_64_with_seed;

/// The folders and files of a tree, with their numbers.
pub struct Tree {
    root: String,
    /// From a folder and a name in it to the number.
    known: HashMap<u64, u32>,
    next: u32,
    /// What gets another name: Windows tells the old one first, then the new.
    moving: Option<u32>,
}

fn key(folder: u32, name: &str) -> u64 {
    // Windows does not tell capitals apart.
    xxh3_64_with_seed(name.to_lowercase().as_bytes(), folder as u64)
}

impl Tree {
    /// `root` ends in a backslash.
    pub fn new(root: &str) -> Self {
        Self { root: root.to_owned(), known: HashMap::new(), next: TOP + 1, moving: None }
    }

    /// Lists everything. `go_on` hears how many there are so far, and may stop it.
    pub fn list(&mut self, go_on: impl FnMut(usize) -> bool) -> std::io::Result<Option<Names>> {
        std::fs::read_dir(&self.root)?;
        let mut names = Names::default();
        self.known.clear();
        self.next = TOP + 1;
        let done = self.enter(&mut names, TOP, self.root.clone(), go_on);
        names.settle();
        names.trim();
        Ok(done.then_some(names))
    }

    /// Adds what is in a folder, and below it. Links to other places are not followed.
    fn enter(&mut self, names: &mut Names, folder: u32, path: String, mut go_on: impl FnMut(usize) -> bool) -> bool {
        let mut left = vec![(folder, path)];
        while let Some((folder, path)) = left.pop() {
            for entry in std::fs::read_dir(&path).into_iter().flatten().flatten() {
                let Ok(kind) = entry.file_type() else { continue };
                let name = entry.file_name().to_string_lossy().into_owned();
                let number = self.add(names, folder, &name, kind.is_dir());
                if kind.is_dir() {
                    left.push((number, format!("{path}{name}\\")));
                }
            }
            if !go_on(names.len()) {
                return false;
            }
        }
        true
    }

    fn add(&mut self, names: &mut Names, folder: u32, name: &str, is_folder: bool) -> u32 {
        let number = *self.known.entry(key(folder, name)).or_insert_with(|| {
            self.next += 1;
            self.next - 1
        });
        names.add(number as u64, folder as u64, name, is_folder);
        number
    }

    /// The number of the folder a path is in, and the last part of the path.
    fn place<'a>(&self, path: &'a str) -> Option<(u32, &'a str)> {
        let (above, name) = path.rsplit_once('\\').unwrap_or(("", path));
        let mut at = TOP;
        for part in above.split('\\').filter(|p| !p.is_empty()) {
            at = *self.known.get(&key(at, part))?;
        }
        Some((at, name))
    }

    fn apply(&mut self, names: &mut Names, change: FILE_ACTION, path: &str) {
        let Some((folder, name)) = self.place(path) else { return };
        match change {
            FILE_ACTION_RENAMED_OLD_NAME => self.moving = self.known.remove(&key(folder, name)),
            // It keeps its number, and so what is in it.
            FILE_ACTION_RENAMED_NEW_NAME if self.moving.is_some_and(|n| names.has(n)) => {
                let number = self.moving.take().unwrap_or_default();
                self.known.insert(key(folder, name), number);
                names.add(number as u64, folder as u64, name, names.is_folder(number));
            }
            FILE_ACTION_REMOVED => {
                if let Some(number) = self.known.remove(&key(folder, name)) {
                    names.remove(number as u64);
                }
            }
            FILE_ACTION_ADDED | FILE_ACTION_RENAMED_NEW_NAME => {
                let whole = format!("{}{path}", self.root);
                // It may be gone again already.
                let Ok(about) = std::fs::symlink_metadata(&whole) else { return };
                let number = self.add(names, folder, name, about.is_dir());
                if about.is_dir() {
                    // A folder that moved in brings along what is in it, and nothing tells of that.
                    self.enter(names, number, whole + "\\", |_| true);
                }
            }
            _ => {}
        }
    }
}

/// Hears of changes below a folder. Windows notes them down between two questions.
pub struct Watch {
    folder: Handle,
    ready: Owned<HANDLE>,
    state: Box<OVERLAPPED>,
    /// Numbers of four bytes, as Windows wants them to start at such places.
    buffer: Box<[u32]>,
    waits: bool,
}

// It is used by one thread at a time, and Windows writes only to what is in the boxes.
unsafe impl Send for Watch {}

impl Watch {
    pub fn new(root: &Path) -> Result<Self> {
        let path = wide(&root.to_string_lossy());
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
        let folder = unsafe {
            Handle(CreateFileW(PCWSTR(path.as_ptr()), FILE_LIST_DIRECTORY.0, share, None, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED, None)?)
        };
        let ready = unsafe { Owned::new(CreateEventW(None, true, false, None)?) };
        let mut watch = Self { folder, ready, state: Box::default(), buffer: vec![0; 16 << 10].into(), waits: false };
        watch.ask()?;
        Ok(watch)
    }

    fn ask(&mut self) -> Result<()> {
        *self.state = OVERLAPPED { hEvent: *self.ready, ..Default::default() };
        let what = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME;
        let size = size_of_val(&*self.buffer) as u32;
        unsafe { ReadDirectoryChangesW(self.folder.0, self.buffer.as_mut_ptr().cast(), size, true, what, None, Some(&mut *self.state), None)? };
        self.waits = true;
        Ok(())
    }

    /// Puts what changed into the names. False when so much did that Windows lost count, and
    /// everything has to be listed again.
    pub fn follow(&mut self, tree: &mut Tree, names: impl FnOnce(&mut dyn FnMut(&mut Names))) -> Result<bool> {
        let mut heard: Vec<(FILE_ACTION, String)> = Vec::new();
        loop {
            let mut bytes = 0;
            match unsafe { GetOverlappedResult(self.folder.0, &*self.state, &mut bytes, false) } {
                Err(e) if e.code() == ERROR_IO_INCOMPLETE.to_hresult() => break,
                done => {
                    self.waits = false;
                    done?;
                }
            }
            if bytes == 0 {
                self.ask()?;
                return Ok(false);
            }
            heard.extend(entries(&bytemuck::cast_slice(&self.buffer)[..bytes as usize]));
            self.ask()?;
        }
        if !heard.is_empty() {
            names(&mut |names| {
                for (change, path) in &heard {
                    tree.apply(names, *change, path);
                }
                names.settle();
            });
        }
        Ok(true)
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        if self.waits {
            unsafe {
                let _ = CancelIoEx(self.folder.0, Some(&*self.state));
                // Until this has ended, Windows may write to the buffer.
                let _ = GetOverlappedResult(self.folder.0, &*self.state, &mut 0, true);
            }
        }
    }
}

fn entries(mut left: &[u8]) -> Vec<(FILE_ACTION, String)> {
    let mut all = Vec::new();
    while let Some(head) = left.get(..12) {
        let number = |at: usize| u32::from_le_bytes(head[at..at + 4].try_into().unwrap());
        let Some(name) = left.get(12..12 + number(8) as usize) else { break };
        let name: Vec<u16> = name.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        all.push((FILE_ACTION(number(4)), String::from_utf16_lossy(&name)));
        match number(0) as usize {
            0 => break,
            next => left = left.get(next..).unwrap_or(&[]),
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::text::Query;
    use std::time::{Duration, Instant};

    #[test]
    fn a_folder_is_listed_and_followed() {
        let folder = crate::scratch::Scratch::new("search");
        let root = folder.join("root");
        std::fs::create_dir_all(root.join("Films/Old")).unwrap();
        std::fs::write(root.join("Films/Old/Holiday 1.mkv"), "x").unwrap();
        let mut watch = Watch::new(&root).unwrap();
        let mut tree = Tree::new(&format!("{}\\", root.display()));
        let mut names = tree.list(|_| true).unwrap().unwrap();
        let found = |names: &Names, typed: &str| -> Vec<String> {
            let mut all: Vec<_> = names.find(&Query::new(typed), 9, 1).into_iter().filter_map(|h| names.show(h)).map(|(n, f, ..)| format!("{f}\\{n}")).collect();
            all.sort();
            all
        };
        assert_eq!(found(&names, "holiday"), [r"Films\Old\Holiday 1.mkv"]);
        let mut wait = |names: &mut Names, wanted: &[&str]| {
            let since = Instant::now();
            while found(names, "holiday") != wanted {
                assert!(since.elapsed() < Duration::from_secs(5), "{:?}", found(names, "holiday"));
                std::thread::sleep(Duration::from_millis(20));
                assert!(watch.follow(&mut tree, |put| put(names)).unwrap());
            }
        };
        std::fs::write(root.join("Films/Holiday 2.mkv"), "x").unwrap();
        wait(&mut names, &[r"Films\Holiday 2.mkv", r"Films\Old\Holiday 1.mkv"]);
        // A folder with another name keeps what is in it.
        std::fs::rename(root.join("Films/Old"), root.join("Films/New")).unwrap();
        wait(&mut names, &[r"Films\Holiday 2.mkv", r"Films\New\Holiday 1.mkv"]);
        // As does one that moves in from elsewhere.
        let other = folder.join("other");
        std::fs::create_dir_all(other.join("deep")).unwrap();
        std::fs::write(other.join("deep/Holiday 3.mkv"), "x").unwrap();
        std::fs::remove_file(root.join("Films/Holiday 2.mkv")).unwrap();
        std::fs::rename(&other, root.join("In")).unwrap();
        wait(&mut names, &[r"Films\New\Holiday 1.mkv", r"In\deep\Holiday 3.mkv"]);
    }
}
