//! The file explorer, without what is seen of it: reading folders, the work on files, and the menus
//! of Windows. The windows are in `pages/explorer`. See `EXPLORER-PLAN.md`.

pub mod clip;
pub mod columns;
pub mod drag;
pub mod hand;
pub mod list;
pub mod menu;
pub mod pictures;
pub mod pins;
pub mod place;
pub mod settings;
pub mod in_windows;
pub mod stand_in;
pub mod work;

use std::ffi::c_void;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    ILFree, ILGetSize, IShellItem, IShellItemArray, SHCreateItemFromIDList, SHCreateItemFromParsingName, SHCreateShellItemArrayFromIDLists, SHGetIDListFromObject, SIGDN,
};
use windows::core::{HSTRING, PWSTR, Result};

pub(crate) fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

/// A file, a folder, or something else that Windows shows in a folder.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct What {
    /// Its path, or the name that Windows finds it by.
    pub path: String,
    /// How Windows keeps it, for things that are no files on a drive.
    pub id: Option<Arc<Vec<u8>>>,
}

impl What {
    pub fn file(path: impl Into<String>) -> Self {
        Self { path: path.into(), id: None }
    }

    /// The object of the shell for it.
    pub fn item(&self) -> Result<IShellItem> {
        unsafe {
            match &self.id {
                Some(id) => SHCreateItemFromIDList(id.as_ptr().cast()),
                None => SHCreateItemFromParsingName(&HSTRING::from(self.path.as_str()), None),
            }
        }
    }
}

/// Many of them as one object of the shell.
pub fn items(all: &[What]) -> Result<IShellItemArray> {
    unsafe {
        let mut lists: Vec<*mut ITEMIDLIST> = Vec::new();
        for what in all {
            if let Ok(list) = what.item().and_then(|i| SHGetIDListFromObject(&i)) {
                lists.push(list);
            }
        }
        let as_const: Vec<*const ITEMIDLIST> = lists.iter().map(|l| l.cast_const()).collect();
        let made = if as_const.is_empty() { Err(windows::Win32::Foundation::E_INVALIDARG.into()) } else { SHCreateShellItemArrayFromIDLists(&as_const) };
        lists.iter().for_each(|l| ILFree(Some(l.cast_const())));
        made
    }
}

pub(crate) fn id_of(item: &IShellItem) -> Option<Arc<Vec<u8>>> {
    unsafe {
        let list = SHGetIDListFromObject(item).ok()?;
        let size = ILGetSize(Some(list)) as usize;
        let bytes = std::slice::from_raw_parts(list.cast::<u8>(), size).to_vec();
        ILFree(Some(list));
        Some(Arc::new(bytes))
    }
}

pub(crate) fn name_of(item: &IShellItem, how: SIGDN) -> Option<String> {
    taken(unsafe { item.GetDisplayName(how) }.ok()?)
}

/// A text that Windows gave away.
pub(crate) fn taken(text: PWSTR) -> Option<String> {
    let read = unsafe { text.to_string() }.ok();
    unsafe { CoTaskMemFree(Some(text.0 as *const c_void)) };
    read
}

/// The last part of a path, or all of it for a drive.
pub fn last_name(path: &str) -> &str {
    let short = path.trim_end_matches('\\');
    short.rsplit('\\').next().filter(|n| !n.is_empty() && !short.ends_with(':')).unwrap_or(path)
}

/// The folder that something lies in. `None` for a drive, or a folder shared by another computer.
pub fn folder_of(path: &str) -> Option<String> {
    let above = Path::new(path).parent()?;
    (!above.as_os_str().is_empty()).then(|| above.to_string_lossy().into_owned())
}

pub use crate::files::size_text as size_of;

/// Whether this is the window with the tabs, and not one of the smaller ones.
pub static HAS_TABS: AtomicBool = AtomicBool::new(false);

/// Opens a folder, or that of a file with the file chosen, where the user looks at folders: in a tab
/// here, or from the smaller windows wherever folders open.
pub fn reveal(path: &str) -> std::result::Result<(), String> {
    use crate::tray::{self, Ask};
    let folder = Path::new(path).is_dir();
    if HAS_TABS.load(Relaxed) {
        tray::ask(Ask::Folder(path.to_owned(), !folder));
        return Ok(());
    }
    if stand_in::is_on() {
        return crate::search::things::own(&[if folder { "--folder" } else { "--select" }, path]);
    }
    if folder { crate::win::shell_open(path) } else { crate::win::show_in_folder(path) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_folders_of_paths() {
        assert_eq!(last_name(r"C:\a\b.txt"), "b.txt");
        assert_eq!(last_name(r"C:\a\"), "a");
        assert_eq!(last_name(r"C:\"), r"C:\");
        assert_eq!(folder_of(r"C:\a\b.txt").as_deref(), Some(r"C:\a"));
        assert_eq!(folder_of(r"C:\a").as_deref(), Some(r"C:\"));
        assert_eq!(folder_of(r"C:\"), None);
        assert_eq!(folder_of(r"\\pc\share\a").as_deref(), Some(r"\\pc\share\"));
    }
}
