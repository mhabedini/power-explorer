//! Files and links that are dragged onto the Island, and files that are dragged off it.

use super::face;
use super::state::Target;
use super::window::{self, Event};
use crate::media::{library, links};
use std::cell::RefCell;
use std::path::PathBuf;
use windows::Win32::Foundation::{HWND, POINTL};
use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, STGMEDIUM, TYMED_HGLOBAL};
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{BHID_DataObject, DragQueryFileW, HDROP, ILCreateFromPathW, ILFree, SHCreateShellItemArrayFromIDLists, SHDoDragDrop};
use windows::core::{HSTRING, Ref, implement, w};

/// What is dragged.
#[derive(Clone, Debug, PartialEq)]
pub enum Thing {
    Files(Vec<PathBuf>),
    Link(String),
}

/// What can be done with it.
pub fn offers(what: &Thing) -> Vec<Target> {
    match what {
        Thing::Files(files) => {
            let all = |is: fn(&str) -> bool| !files.is_empty() && files.iter().all(|f| is(&f.to_string_lossy()));
            match () {
                _ if all(links::is_torrent_file) => vec![Target::Play, Target::Download, Target::Keep],
                _ if all(library::is_media) => vec![Target::Play, Target::Keep],
                _ => vec![Target::Keep],
            }
        }
        Thing::Link(_) => vec![Target::Play, Target::Download],
    }
}

/// The bytes of one kind of data, when there is some.
fn bytes(of: &IDataObject, format: u16) -> Option<Vec<u8>> {
    unsafe { with_medium(of, format, |medium| {
        let memory = medium.u.hGlobal;
        let start = GlobalLock(memory) as *const u8;
        if start.is_null() {
            return None;
        }
        // No name or link is longer.
        let bytes = std::slice::from_raw_parts(start, GlobalSize(memory).min(1 << 16)).to_vec();
        let _ = GlobalUnlock(memory);
        Some(bytes)
    }) }
}

/// The medium must not be used after `read` has ended.
unsafe fn with_medium<T>(of: &IDataObject, format: u16, read: impl FnOnce(&STGMEDIUM) -> Option<T>) -> Option<T> {
    let wanted = FORMATETC { cfFormat: format, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };
    unsafe {
        let mut medium = of.GetData(&wanted).ok()?;
        let read = read(&medium);
        ReleaseStgMedium(&mut medium);
        read
    }
}

fn text(of: &IDataObject, format: u16) -> Option<String> {
    let units: Vec<u16> = bytes(of, format)?.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).take_while(|c| *c != 0).collect();
    Some(String::from_utf16_lossy(&units))
}

fn read(of: &IDataObject) -> Option<Thing> {
    let files: Vec<PathBuf> = unsafe {
        with_medium(of, CF_HDROP.0, |medium| {
            let list = HDROP(medium.u.hGlobal.0);
            let count = DragQueryFileW(list, u32::MAX, None).min(500);
            let one = |i| {
                let mut name = vec![0u16; DragQueryFileW(list, i, None) as usize + 1];
                let len = DragQueryFileW(list, i, Some(&mut name)) as usize;
                PathBuf::from(String::from_utf16_lossy(&name[..len]))
            };
            Some((0..count).map(one).collect())
        })
    }
    .unwrap_or_default();
    if !files.is_empty() {
        return Some(Thing::Files(files));
    }
    let link = unsafe { RegisterClipboardFormatW(w!("UniformResourceLocatorW")) } as u16;
    [link, CF_UNICODETEXT.0].into_iter().find_map(|f| match links::read(&text(of, f)?)? {
        links::Link::Web(link) | links::Link::Torrent(link) => Some(Thing::Link(link)),
    })
}

/// Hears what is dragged over the window.
#[implement(IDropTarget)]
pub struct Gate {
    thing: RefCell<Option<Thing>>,
}

impl Gate {
    pub fn open(at: HWND) {
        let gate: IDropTarget = Gate { thing: RefCell::new(None) }.into();
        let _ = unsafe { RegisterDragDrop(at, &gate) };
    }

    fn aim(&self, at: &POINTL, effect: *mut DROPEFFECT) -> Option<Target> {
        let thing = self.thing.borrow();
        let what = thing.as_ref().map(offers).unwrap_or_default();
        let over = face::target(&what, window::on_stage(at.x, at.y), window::stand());
        // The file itself stays where it is.
        let shown = match over {
            Some(_) => DROPEFFECT_LINK,
            None => DROPEFFECT_NONE,
        };
        // Some programs allow only a copy, as browsers do for a link.
        unsafe { *effect = if shown == DROPEFFECT_LINK && (*effect).0 & DROPEFFECT_LINK.0 == 0 { *effect & DROPEFFECT_COPY } else { shown } };
        window::hear(Event::Dragged(thing.is_some().then_some((what, over))));
        over
    }
}

impl IDropTarget_Impl for Gate_Impl {
    fn DragEnter(&self, data: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> windows::core::Result<()> {
        // What comes from the Island itself does not go back into it.
        *self.thing.borrow_mut() = if window::gives() { None } else { data.as_ref().and_then(read) };
        self.aim(at, effect);
        Ok(())
    }

    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> windows::core::Result<()> {
        self.aim(at, effect);
        Ok(())
    }

    fn DragLeave(&self) -> windows::core::Result<()> {
        *self.thing.borrow_mut() = None;
        window::hear(Event::Dragged(None));
        Ok(())
    }

    fn Drop(&self, _: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> windows::core::Result<()> {
        let target = self.aim(at, effect);
        let thing = self.thing.borrow_mut().take();
        window::hear(Event::Dragged(None));
        if let (Some(thing), Some(target)) = (thing, target) {
            window::hear(Event::Dropped(thing, target));
        }
        Ok(())
    }
}

/// Lets the user drag these files to where they want them. Returns once they are let go, and whether
/// some program took them.
pub fn give(from: HWND, files: &[PathBuf]) -> bool {
    unsafe {
        let lists: Vec<*const ITEMIDLIST> =
            files.iter().map(|f| ILCreateFromPathW(&HSTRING::from(f.as_os_str())) as *const _).filter(|l: &*const ITEMIDLIST| !l.is_null()).collect();
        if lists.is_empty() {
            return false;
        }
        let done = SHCreateShellItemArrayFromIDLists(&lists)
            .and_then(|all| all.BindToHandler::<_, IDataObject>(None, &BHID_DataObject))
            .and_then(|data| SHDoDragDrop(Some(from), &data, None, DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK));
        lists.iter().for_each(|l| ILFree(Some(*l)));
        done.is_ok_and(|effect| effect != DROPEFFECT_NONE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_thing_has_its_choices() {
        let files = |names: &[&str]| offers(&Thing::Files(names.iter().map(PathBuf::from).collect()));
        assert_eq!(files(&["a.mkv", "b.mp3"]), [Target::Play, Target::Keep]);
        assert_eq!(files(&["a.mkv", "b.pdf"]), [Target::Keep]);
        assert_eq!(files(&["a.torrent"]), [Target::Play, Target::Download, Target::Keep]);
        assert_eq!(offers(&Thing::Link("https://example.com/a.zip".into())), [Target::Play, Target::Download]);
    }
}
