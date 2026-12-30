//! What stands at the side: the folders that the user pinned in Windows, and the drives.

use super::list::{Entry, entry_of};
use super::menu::{self, Of};
use super::{What, name_of};
use crate::win;
use std::path::Path;
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW};
use windows::Win32::UI::Shell::PropertiesSystem::PSGetPropertyKeyFromName;
use windows::Win32::UI::Shell::*;
use windows::core::{Interface, PCWSTR, w};

/// Where Windows keeps the pinned folders, and the files that were opened last. Without the first word newer ones do not
/// find it.
const QUICK: &str = "shell:::{679F85CB-0220-4080-B29B-5540CC05AAB6}";

#[derive(Clone, Debug, PartialEq)]
pub struct Pin {
    pub name: String,
    pub path: String,
    /// By the user. The others are there from the start.
    pub pinned: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Quick {
    pub pins: Vec<Pin>,
    /// Files that were opened last.
    pub recent: Vec<Entry>,
}

const MOST_RECENT: usize = 20;

pub fn quick() -> Quick {
    win::with_shell(|| {
        let mut found = Quick::default();
        let _ = read(&mut found);
        if found.pins.is_empty() {
            found.pins = usual();
        }
        found
    })
}

fn read(found: &mut Quick) -> windows::core::Result<()> {
    unsafe {
        let mut pinned = Default::default();
        PSGetPropertyKeyFromName(w!("System.Home.IsPinned"), &mut pinned)?;
        let list: IEnumShellItems = What::file(QUICK).item()?.BindToHandler(None, &BHID_EnumItems)?;
        loop {
            let mut one = [None];
            if list.Next(&mut one, None).is_err() {
                return Ok(());
            }
            let Some(item) = one[0].take() else { return Ok(()) };
            let Some(path) = name_of(&item, SIGDN_FILESYSPATH) else { continue };
            let is_pinned = item.cast::<IShellItem2>().and_then(|i| i.GetBool(&pinned)).is_ok_and(|b| b.as_bool());
            // One that is gone stays in the list of Windows for a while.
            match entry_of(Path::new(&path)) {
                Some(e) if e.dir && is_pinned => found.pins.push(Pin { name: name_of(&item, SIGDN_NORMALDISPLAY).unwrap_or(e.name), path, pinned: true }),
                Some(e) if !e.dir && found.recent.len() < MOST_RECENT => {
                    let from = super::folder_of(&path).unwrap_or_default();
                    found.recent.push(Entry { from, ..e });
                }
                _ => {}
            }
        }
    }
}

fn usual() -> Vec<Pin> {
    [FOLDERID_Desktop, FOLDERID_Downloads, FOLDERID_Documents, FOLDERID_Pictures, FOLDERID_Music, FOLDERID_Videos]
        .iter()
        .filter_map(win::known_folder)
        .map(|f| Pin { name: super::last_name(&f.to_string_lossy()).to_owned(), path: f.to_string_lossy().into_owned(), pinned: false })
        .collect()
}

pub fn pin(path: &str) {
    menu::verb(Of::Things(vec![What::file(path)]), "pintohome");
}

pub fn unpin(path: &str) {
    menu::verb(Of::Things(vec![What::file(path)]), "unpinfromhome");
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Fixed,
    Removable,
    Net,
    Disc,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Drive {
    pub letter: char,
    pub label: String,
    pub kind: Kind,
    /// Zero without a disk in it.
    pub total: u64,
    pub free: u64,
}

impl Drive {
    pub fn root(&self) -> String {
        format!("{}:\\", self.letter)
    }

    /// "Local disk (C:)".
    pub fn name(&self) -> crate::fluent::Words {
        use crate::fluent::Words;
        let kind = match self.kind {
            _ if !self.label.is_empty() => return Words::Name(crate::i18n::whole(&format!("{} ({}:)", self.label, self.letter))),
            Kind::Fixed => "Local disk",
            Kind::Removable => "USB drive",
            Kind::Net => "Network drive",
            Kind::Disc => "Disc drive",
        };
        Words::Ours(format!("{kind} ({}:)", self.letter))
    }
}

/// All that have a letter. A drive of another computer may take a while to answer.
pub fn drives() -> Vec<Drive> {
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| mask & (1 << i) != 0)
        .filter_map(|i| {
            let letter = (b'A' + i) as char;
            let root = win::wide(&format!("{letter}:\\"));
            let root = PCWSTR(root.as_ptr());
            let kind = match unsafe { GetDriveTypeW(root) } {
                2 => Kind::Removable,
                4 => Kind::Net,
                5 => Kind::Disc,
                3 | 6 => Kind::Fixed,
                _ => return None,
            };
            let (mut total, mut free, mut label) = (0, 0, [0u16; 261]);
            unsafe {
                let _ = GetDiskFreeSpaceExW(root, None, Some(&mut total), Some(&mut free));
                let _ = GetVolumeInformationW(root, Some(&mut label), None, None, None, None);
            }
            Some(Drive { letter, label: win::from_wide(&label), kind, total, free })
        })
        .collect()
}

/// The folders right below one, for the tree.
pub fn folders_in(path: &str, hidden: bool) -> Vec<(String, String)> {
    let mut all: Vec<(String, String)> = std::fs::read_dir(path)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|f| entry_of(&f.path()))
        .filter(|e| e.dir && (hidden || !e.hidden))
        .map(|e| (e.name, e.path))
        .collect();
    all.sort_by(|a, b| crate::media::library::natural(&a.0, &b.0));
    all
}

/// Whether the folders of Linux can be shown.
pub fn has_linux() -> bool {
    win::own_string(r"Microsoft\Windows\CurrentVersion\Lxss", "DefaultDistribution").is_some()
}

pub const LINUX: &str = r"\\wsl.localhost";

#[cfg(test)]
mod tests {
    use super::*;

    /// Only reads.
    #[test]
    fn there_are_drives_and_folders_at_the_side() {
        let drives = drives();
        assert!(drives.iter().any(|d| d.letter == 'C' && d.total > d.free && d.kind == Kind::Fixed));
        // Without this the usual folders would hide that nothing was read.
        win::with_shell(|| read(&mut Quick::default())).unwrap();
        let quick = quick();
        assert!(!quick.pins.is_empty() && quick.pins.iter().all(|p| Path::new(&p.path).is_dir()));
        assert!(quick.recent.iter().all(|r| !r.dir));
        assert!(folders_in(r"C:\", false).iter().any(|f| f.0 == "Windows"));
    }
}
