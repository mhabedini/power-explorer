//! Files that are cut or copied, to paste them here or in Explorer.

use super::{What, hand, items, lock};
use std::collections::HashSet;
use std::sync::Mutex;
use windows::Win32::Foundation::GlobalFree;
use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL};
use windows::Win32::System::DataExchange::{GetClipboardSequenceNumber, IsClipboardFormatAvailable, RegisterClipboardFormatW};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::{CF_HDROP, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, OleFlushClipboard, OleSetClipboard, ReleaseStgMedium};
use windows::Win32::UI::Shell::{BHID_DataObject, CFSTR_PREFERREDDROPEFFECT, CFSTR_SHELLIDLIST, DragQueryFileW, HDROP};
use windows::core::{PCWSTR, Result};

pub(super) fn format(name: PCWSTR) -> u16 {
    unsafe { RegisterClipboardFormatW(name) as u16 }
}

pub(super) fn in_memory(format: u16) -> FORMATETC {
    FORMATETC { cfFormat: format, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 }
}

/// Adds some bytes to an object that is dragged or copied.
pub(super) fn add(data: &IDataObject, format: u16, bytes: &[u8]) -> Result<()> {
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len())?;
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), GlobalLock(memory).cast(), bytes.len());
        let _ = GlobalUnlock(memory);
        let medium = STGMEDIUM { tymed: TYMED_HGLOBAL.0 as u32, u: STGMEDIUM_0 { hGlobal: memory }, pUnkForRelease: std::mem::ManuallyDrop::new(None) };
        let done = data.SetData(&in_memory(format), &medium, true);
        if done.is_err() {
            let _ = GlobalFree(Some(memory));
        }
        done
    }
}

/// The object of the shell for files, as every program understands it.
pub fn data_of(all: &[What]) -> Result<IDataObject> {
    unsafe { items(all)?.BindToHandler(None, &BHID_DataObject) }
}

pub fn files_in(data: &IDataObject) -> Vec<String> {
    unsafe {
        let Ok(mut medium) = data.GetData(&in_memory(CF_HDROP.0)) else { return Vec::new() };
        let list = HDROP(medium.u.hGlobal.0);
        let count = DragQueryFileW(list, u32::MAX, None);
        let files = (0..count)
            .map(|i| {
                let mut name = vec![0u16; DragQueryFileW(list, i, None) as usize + 1];
                let len = DragQueryFileW(list, i, Some(&mut name)) as usize;
                String::from_utf16_lossy(&name[..len])
            })
            .collect();
        ReleaseStgMedium(&mut medium);
        files
    }
}

/// Whether the files are to be moved.
pub fn is_cut(data: &IDataObject) -> bool {
    unsafe {
        let Ok(mut medium) = data.GetData(&in_memory(format(CFSTR_PREFERREDDROPEFFECT))) else { return false };
        let at = GlobalLock(medium.u.hGlobal).cast::<u32>();
        let effect = if at.is_null() { 0 } else { at.read_unaligned() };
        let _ = GlobalUnlock(medium.u.hGlobal);
        ReleaseStgMedium(&mut medium);
        effect & DROPEFFECT_MOVE.0 != 0 && effect & DROPEFFECT_COPY.0 == 0
    }
}

/// The files that were cut here, for as long as they are.
static CUT: Mutex<(u32, Option<HashSet<String>>)> = Mutex::new((0, None));

pub fn put(all: Vec<What>, cut: bool) {
    hand::run(move || {
        let done = data_of(&all).and_then(|data| unsafe {
            let effect = if cut { DROPEFFECT_MOVE } else { DROPEFFECT_COPY | DROPEFFECT_LINK };
            add(&data, format(CFSTR_PREFERREDDROPEFFECT), &effect.0.to_le_bytes())?;
            OleSetClipboard(&data)?;
            // So that they can still be pasted when this program has ended.
            OleFlushClipboard()
        });
        let paths = (cut && done.is_ok()).then(|| all.into_iter().map(|w| w.path).collect());
        *lock(&CUT) = (unsafe { GetClipboardSequenceNumber() }, paths);
        crate::tray::wake();
    });
}

/// Shown paler than the others.
pub fn cut_ones() -> HashSet<String> {
    let cut = lock(&CUT);
    match &cut.1 {
        Some(paths) if cut.0 == unsafe { GetClipboardSequenceNumber() } => paths.clone(),
        _ => HashSet::new(),
    }
}

/// Whether there are files to paste.
pub fn has_files() -> bool {
    [CF_HDROP.0, format(CFSTR_SHELLIDLIST)].iter().any(|f| unsafe { IsClipboardFormatAvailable(u32::from(*f)) }.is_ok())
}

/// Whether there is something else that Windows can make a file of, as from a mail.
pub fn has_contents() -> bool {
    unsafe { IsClipboardFormatAvailable(u32::from(format(windows::Win32::UI::Shell::CFSTR_FILEDESCRIPTORW))) }.is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    /// Without the clipboard, which belongs to the user.
    #[test]
    fn files_travel_in_an_object_of_the_shell() {
        let folder = Scratch::new("explorer clip");
        let files: Vec<String> = ["a.txt", "نامه.txt"].iter().map(|n| folder.join(n).to_string_lossy().into_owned()).collect();
        files.iter().for_each(|f| std::fs::write(f, "x").unwrap());
        crate::win::with_shell(|| {
            let all: Vec<What> = files.iter().map(What::file).collect();
            let data = data_of(&all).unwrap();
            assert_eq!(files_in(&data), files);
            assert!(!is_cut(&data));
            add(&data, format(CFSTR_PREFERREDDROPEFFECT), &DROPEFFECT_MOVE.0.to_le_bytes()).unwrap();
            assert!(is_cut(&data));
        });
    }
}
