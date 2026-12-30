//! Phones and cameras. Windows shows them beside the drives, but without a letter. It finds only the device itself by its
//! name: for the storage and the folders in it, it wants the ID that it gave with them. So these are kept here.

use super::place::{PC, Place};
use super::{id_of, lock, name_of};
use crate::win;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use windows::Win32::UI::Shell::{BHID_EnumItems, IEnumShellItems, IShellItem, SHCreateItemFromIDList, SHCreateItemFromParsingName, SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_NORMALDISPLAY};
use windows::core::{HSTRING, Result};

struct Known {
    name: String,
    id: Arc<Vec<u8>>,
}

static KNOWN: LazyLock<Mutex<HashMap<String, Known>>> = LazyLock::new(Mutex::default);

/// The part after the name of This PC, such as "usb#…" and the folders after it.
fn inside(path: &str) -> Option<&str> {
    path.strip_prefix(PC)?.strip_prefix(r"\\\?\")
}

/// A device, or something in it.
pub fn is_inside(path: &str) -> bool {
    inside(path).is_some()
}

/// The device itself.
pub fn is_one(path: &str) -> bool {
    inside(path).is_some_and(|rest| !rest.contains('\\'))
}

/// The path without the free space of the storage, which Windows puts in its name, as in "SID-{10001,,112416600064}". With
/// it, the path of everything in a phone would be another one after each photo.
pub fn steady(path: String) -> String {
    let Some(rest) = inside(&path) else { return path };
    let parts: Vec<&str> = rest.split('\\').collect();
    let Some(storage) = parts.get(1).filter(|s| s.starts_with("SID-{")) else { return path };
    let Some((kept, free)) = storage.strip_suffix('}').and_then(|s| s.rsplit_once(',')) else { return path };
    if free.is_empty() || !free.bytes().all(|b| b.is_ascii_digit()) {
        return path;
    }
    let start = path.len() - rest.len() + parts[0].len() + 1;
    format!("{}{kept},}}{}", &path[..start], &path[start + storage.len()..])
}

pub fn remember(path: &str, name: &str, id: &Arc<Vec<u8>>) {
    if is_inside(path) {
        lock(&KNOWN).insert(path.to_owned(), Known { name: name.to_owned(), id: id.clone() });
    }
}

/// How a folder of a device is called. Its path has only numbers.
pub fn called(path: &str) -> Option<String> {
    lock(&KNOWN).get(path).map(|k| k.name.clone())
}

/// Forgets all that is in the device of this path.
fn forget(path: &str) {
    let end = inside(path).and_then(|rest| rest.find('\\').map(|n| path.len() - rest.len() + n)).unwrap_or(path.len());
    lock(&KNOWN).retain(|p, _| !p.starts_with(&path[..end]));
}

/// The object of the shell for a path, or for the name that Windows gave to something.
pub fn item(path: &str) -> Result<IShellItem> {
    let path = &steady(path.to_owned());
    let why = match unsafe { SHCreateItemFromParsingName(&HSTRING::from(path), None) } {
        Ok(item) => return Ok(item),
        Err(e) => e,
    };
    if !is_inside(path) || is_one(path) {
        return Err(why);
    }
    let id = lock(&KNOWN).get(path).map(|k| k.id.clone());
    if let Some(found) = id.and_then(|id| unsafe { SHCreateItemFromIDList(id.as_ptr().cast()) }.ok()) {
        return Ok(found);
    }
    // A tab from the last time: from the device down to it.
    let Some((above, _)) = path.rsplit_once('\\') else { return Err(why) };
    let list: IEnumShellItems = unsafe { item(above)?.BindToHandler(None, &BHID_EnumItems) }?;
    each(&list).find(|(_, p)| *p == *path).map(|(item, _)| item).ok_or(why)
}

/// What is in a place.
pub fn list(path: &str) -> Result<IEnumShellItems> {
    let open = || unsafe { item(path)?.BindToHandler(None, &BHID_EnumItems) };
    open().or_else(|why| {
        // The device was unplugged meanwhile, and its IDs may be others now.
        if !is_inside(path) || is_one(path) {
            return Err(why);
        }
        forget(path);
        open()
    })
}

/// All in a list with their paths, which are kept.
fn each(list: &IEnumShellItems) -> impl Iterator<Item = (IShellItem, String)> {
    std::iter::from_fn(move || {
        loop {
            let mut one = [None];
            unsafe { list.Next(&mut one, None) }.ok()?;
            let item = one[0].take()?;
            let Some(path) = name_of(&item, SIGDN_DESKTOPABSOLUTEPARSING) else { continue };
            let path = steady(path);
            if let (true, Some(name), Some(id)) = (is_inside(&path), name_of(&item, SIGDN_NORMALDISPLAY), id_of(&item)) {
                remember(&path, &name, &id);
            }
            return Some((item, path));
        }
    })
}

/// Those that are connected now.
pub fn all() -> Vec<Place> {
    win::with_shell(|| {
        let Ok(list) = list(PC) else { return Vec::new() };
        each(&list).filter(|(_, path)| is_one(path)).map(|(_, path)| Place::Shell(path.clone(), called(&path).unwrap_or_default())).collect()
    })
}

#[cfg(test)]
mod tests {
    use super::super::list::{Entry, of_shell};
    use super::*;

    #[test]
    fn what_is_a_device() {
        let phone = format!(r"{PC}\\\?\usb#vid_1&pid_2#{{6ac27878}}");
        assert!(is_one(&phone) && is_inside(&phone));
        let storage = format!(r"{phone}\SID-{{10001,,112822583296}}");
        assert!(!is_one(&storage) && is_inside(&storage));
        assert_eq!(steady(storage.clone()), format!(r"{phone}\SID-{{10001,,}}"));
        assert_eq!(steady(format!(r"{storage}\{{0E,1}}")), format!(r"{phone}\SID-{{10001,,}}\{{0E,1}}"));
        assert_eq!(steady(steady(storage.clone())), steady(storage.clone()));
        for same in [PC, r"C:\SID-{1,,2}", &phone] {
            assert_eq!(steady(same.to_owned()), same);
        }
        assert!(!is_inside(PC) && !is_inside(r"C:\") && !is_inside(r"\\?\usb#1"));
        // One that is not there is an error, and not a search without end.
        assert!(list(&storage).is_err() && list(&format!(r"{storage}\{{0E}}")).is_err());
    }

    /// `cargo test opens_a_connected_phone -- --ignored --nocapture`, with a phone that is unlocked. Only reads, and tells
    /// no names.
    #[test]
    #[ignore = "needs a phone"]
    fn opens_a_connected_phone() {
        let read = |path: &str| -> Vec<Entry> { win::with_shell(|| of_shell(path, |_| true)).unwrap().unwrap() };
        let phones = all();
        assert!(!phones.is_empty(), "no phone");
        for phone in phones {
            let Place::Shell(path, name) = &phone else { panic!() };
            assert!(!name.is_empty() && Place::of(path, name) == phone);
            let storages = read(path);
            println!("{} storages", storages.len());
            for storage in storages.iter().filter(|s| s.dir) {
                let folders = read(&storage.path);
                println!("{} things in it", folders.len());
                let Some(folder) = folders.iter().find(|f| f.dir) else { continue };
                let place = Place::of(&folder.path, &folder.name);
                assert_eq!(place.way().iter().map(Place::name).collect::<Vec<_>>(), ["This PC", name, &storage.name, &folder.name]);
                let first = read(&folder.path).len();
                // As after a new start of the program, when nothing is known yet.
                forget(path);
                assert_eq!(read(&folder.path).len(), first);
                assert_eq!(called(&storage.path).as_ref(), Some(&storage.name));
            }
        }
    }
}
