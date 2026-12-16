//! The entries of the right-click menu of Windows 11. Explorer starts this program with
//! `--menu-server` and asks it for them. It ends by itself when nobody has asked for a while.

use super::make::Kind;
use super::shell::{Act, start_apart};
use super::unpack::own_name;
use crate::i18n::{self, tr};
use crate::prefs::{Language, Prefs};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CLASS_E_NOAGGREGATION, E_NOTIMPL, S_FALSE, S_OK};
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::*;
use windows::core::{BOOL, GUID, HRESULT, HSTRING, IUnknown, Interface, PWSTR, Ref, Result, implement};

/// The same as in `assets/menu/AppxManifest.xml`.
pub const CLASS: GUID = GUID::from_u128(0x6d0c1f5a_3b0e_4c57_9f0b_7a1c52e4d8b3);

/// When somebody asked last, in seconds since the start.
static LAST: AtomicU32 = AtomicU32::new(0);
/// Entries that Explorer holds.
static HELD: AtomicUsize = AtomicUsize::new(0);

fn now() -> u32 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs() as u32
}

/// `--menu-server`.
pub fn serve() {
    i18n::set_farsi(Prefs::load().language == Language::Farsi);
    unsafe {
        if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
            return;
        }
        let door: IClassFactory = Door.into();
        let Ok(cookie) = CoRegisterClassObject(&CLASS, &door, CLSCTX_LOCAL_SERVER, REGCLS_MULTIPLEUSE) else { return };
        now();
        // Starting it takes longer than keeping it for the next click.
        while now() < LAST.load(Relaxed) + if HELD.load(Relaxed) > 0 { 600 } else { 45 } {
            std::thread::sleep(Duration::from_secs(1));
        }
        let _ = CoRevokeClassObject(cookie);
        CoUninitialize();
    }
}

#[implement(IClassFactory)]
struct Door;

impl IClassFactory_Impl for Door_Impl {
    fn CreateInstance(&self, outer: Ref<IUnknown>, id: *const GUID, to: *mut *mut core::ffi::c_void) -> Result<()> {
        if outer.is_some() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        let entry: IExplorerCommand = Entry::new(Which::Top).into();
        unsafe { entry.query(id, to).ok() }
    }

    fn LockServer(&self, _: BOOL) -> Result<()> {
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Which {
    /// Holds the others.
    Top,
    Open,
    Here,
    Own,
    Ask,
    Test,
    SevenZip,
    Zip,
    Pack,
}

const BELOW: [Which; 8] = [Which::Open, Which::Here, Which::Own, Which::Ask, Which::Test, Which::SevenZip, Which::Zip, Which::Pack];

/// The name of the archive to come, as the window for packing would choose it.
fn new_name(files: &[PathBuf]) -> String {
    let Some(first) = files.first() else { return String::new() };
    let name = match files.len() {
        1 if first.is_file() => first.file_stem(),
        1 => first.file_name(),
        _ => first.parent().and_then(|p| p.file_name()),
    };
    name.map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| tr("Archive"))
}

impl Which {
    /// Whether it is shown for these.
    fn fits(self, files: &[PathBuf]) -> bool {
        let archives = !files.is_empty() && files.iter().all(|f| crate::pages::archives::is_archive(&f.to_string_lossy()) && !f.is_dir());
        match self {
            Self::Open => archives && files.len() == 1,
            Self::Here | Self::Own | Self::Ask | Self::Test => archives,
            Self::Top | Self::SevenZip | Self::Zip | Self::Pack => !files.is_empty(),
        }
    }

    fn title(self, files: &[PathBuf]) -> String {
        match self {
            Self::Top => tr("Power Archives"),
            Self::Open => tr("Open"),
            Self::Here => tr("Unpack here"),
            Self::Own if files.len() == 1 => tr(&format!("Unpack to {}", i18n::whole(&own_name(&files[0])))),
            Self::Own => tr("Each into a folder of its own"),
            Self::Ask => tr("Unpack to a folder"),
            Self::Test => tr("Test the archive"),
            Self::SevenZip => tr(&format!("Pack to {}", i18n::whole(&format!("{}.7z", new_name(files))))),
            Self::Zip => tr(&format!("Pack to {}", i18n::whole(&format!("{}.zip", new_name(files))))),
            Self::Pack => tr("Pack with options"),
        }
    }

    fn act(self) -> Option<Act> {
        Some(match self {
            Self::Top => return None,
            Self::Open => Act::Open,
            Self::Here => Act::Here,
            Self::Own => Act::Own,
            Self::Ask => Act::Ask,
            Self::Test => Act::Test,
            Self::SevenZip => Act::PackAs(Kind::SevenZip),
            Self::Zip => Act::PackAs(Kind::Zip),
            Self::Pack => Act::Pack,
        })
    }
}

fn files_of(items: Ref<IShellItemArray>) -> Vec<PathBuf> {
    let Some(items) = items.as_ref() else { return Vec::new() };
    unsafe {
        let count = items.GetCount().unwrap_or(0);
        (0..count)
            .filter_map(|i| {
                let name = items.GetItemAt(i).ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
                let path = name.to_string().ok();
                CoTaskMemFree(Some(name.0 as *const _));
                path.map(PathBuf::from)
            })
            .collect()
    }
}

/// In memory that Explorer sets free.
fn given(text: &str) -> Result<PWSTR> {
    unsafe { SHStrDupW(&HSTRING::from(text)) }
}

#[implement(IExplorerCommand)]
struct Entry {
    which: Which,
}

impl Entry {
    fn new(which: Which) -> Self {
        HELD.fetch_add(1, Relaxed);
        LAST.store(now(), Relaxed);
        Self { which }
    }
}

impl Drop for Entry {
    fn drop(&mut self) {
        HELD.fetch_sub(1, Relaxed);
        LAST.store(now(), Relaxed);
    }
}

impl IExplorerCommand_Impl for Entry_Impl {
    fn GetTitle(&self, items: Ref<IShellItemArray>) -> Result<PWSTR> {
        given(&self.which.title(&files_of(items)))
    }

    fn GetIcon(&self, _: Ref<IShellItemArray>) -> Result<PWSTR> {
        if self.which != Which::Top {
            return Err(E_NOTIMPL.into());
        }
        let exe = std::env::current_exe().unwrap_or_default();
        given(&format!("{},-4", exe.display()))
    }

    fn GetToolTip(&self, _: Ref<IShellItemArray>) -> Result<PWSTR> {
        Err(E_NOTIMPL.into())
    }

    fn GetCanonicalName(&self) -> Result<GUID> {
        Ok(GUID::from_u128(CLASS.to_u128() + self.which as u128))
    }

    fn GetState(&self, items: Ref<IShellItemArray>, _: BOOL) -> Result<u32> {
        let fits = self.which.fits(&files_of(items));
        Ok(if fits { ECS_ENABLED.0 } else { ECS_HIDDEN.0 } as u32)
    }

    fn Invoke(&self, items: Ref<IShellItemArray>, _: Ref<IBindCtx>) -> Result<()> {
        let files = files_of(items);
        if let Some(act) = self.which.act().filter(|_| !files.is_empty()) {
            // Explorer waits for the answer, and a start takes a moment.
            std::thread::spawn(move || hand(&files, &act));
        }
        Ok(())
    }

    fn GetFlags(&self) -> Result<u32> {
        Ok(match self.which {
            Which::Top => ECF_HASSUBCOMMANDS,
            Which::SevenZip => ECF_SEPARATORBEFORE,
            _ => ECF_DEFAULT,
        }
        .0 as u32)
    }

    fn EnumSubCommands(&self) -> Result<IEnumExplorerCommand> {
        if self.which != Which::Top {
            return Err(E_NOTIMPL.into());
        }
        Ok(Below { at: AtomicUsize::new(0) }.into())
    }
}

/// Opens the archive in the program, or a small window for all else.
fn hand(files: &[PathBuf], act: &Act) -> bool {
    LAST.store(now(), Relaxed);
    match (act, files) {
        (Act::Open, [first, ..]) => start_apart(&["--open-archive", &first.to_string_lossy()], &[]),
        _ => serde_json::to_vec(&(act, files)).is_ok_and(|text| start_apart(&["--archive-window"], &text)),
    }
}

#[implement(IEnumExplorerCommand)]
struct Below {
    at: AtomicUsize,
}

impl IEnumExplorerCommand_Impl for Below_Impl {
    fn Next(&self, most: u32, to: *mut Option<IExplorerCommand>, given: *mut u32) -> HRESULT {
        let from = self.at.load(Relaxed);
        let some = &BELOW[from.min(BELOW.len())..(from + most as usize).min(BELOW.len())];
        for (i, which) in some.iter().enumerate() {
            unsafe { to.add(i).write(Some(Entry::new(*which).into())) };
        }
        self.at.store(from + some.len(), Relaxed);
        if !given.is_null() {
            unsafe { *given = some.len() as u32 };
        }
        if some.len() == most as usize { S_OK } else { S_FALSE }
    }

    fn Skip(&self, count: u32) -> Result<()> {
        self.at.fetch_add(count as usize, Relaxed);
        Ok(())
    }

    fn Reset(&self) -> Result<()> {
        self.at.store(0, Relaxed);
        Ok(())
    }

    fn Clone(&self) -> Result<IEnumExplorerCommand> {
        Ok(Below { at: AtomicUsize::new(self.at.load(Relaxed)) }.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Asks as Explorer does. With `TOOLBOX_MENU` through the package that Windows knows.
    #[test]
    fn explorer_gets_its_entries() {
        let folder = crate::scratch::Scratch::new("archive menu");
        std::fs::create_dir_all(&folder).unwrap();
        let (archive, text) = (folder.join("trip.zip"), folder.join("a.txt"));
        std::fs::write(&archive, "x").unwrap();
        std::fs::write(&text, "x").unwrap();
        crate::win::with_shell(|| unsafe {
            let top: IExplorerCommand = match std::env::var_os("TOOLBOX_MENU") {
                Some(_) => CoCreateInstance(&CLASS, None, CLSCTX_LOCAL_SERVER).unwrap(),
                None => Entry::new(Which::Top).into(),
            };
            let items = |file: &std::path::Path| -> IShellItemArray {
                let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(file.as_os_str()), None).unwrap();
                SHCreateShellItemArrayFromShellItem(&item).unwrap()
            };
            let names = |file: &std::path::Path| -> Vec<String> {
                let items = items(file);
                let all = top.EnumSubCommands().unwrap();
                let mut names = Vec::new();
                loop {
                    let mut one = [None];
                    let mut got = 0;
                    if all.Next(&mut one, Some(&mut got)) != S_OK || got == 0 {
                        break names;
                    }
                    let one = one[0].take().unwrap();
                    if one.GetState(&items, false).unwrap() == ECS_ENABLED.0 as u32 {
                        let name = one.GetTitle(&items).unwrap();
                        names.push(name.to_string().unwrap());
                        CoTaskMemFree(Some(name.0 as *const _));
                    }
                }
            };
            assert_eq!(top.GetTitle(&items(&text)).unwrap().to_string().unwrap(), "Power Archives");
            assert_eq!(top.GetState(&items(&text), false).unwrap(), ECS_ENABLED.0 as u32);
            assert_eq!(top.GetFlags().unwrap(), ECF_HASSUBCOMMANDS.0 as u32);
            assert_eq!(names(&archive), ["Open", "Unpack here", "Unpack to trip", "Unpack to a folder", "Test the archive", "Pack to trip.7z", "Pack to trip.zip", "Pack with options"]);
            assert_eq!(names(&text), ["Pack to a.7z", "Pack to a.zip", "Pack with options"]);
            // The whole way, with the program at `TOOLBOX_PROGRAM`: it packs the file.
            if std::env::var_os("TOOLBOX_PROGRAM").is_some() {
                crate::places::keep_apart(&folder);
                let all = top.EnumSubCommands().unwrap();
                let mut some = [const { None }; 8];
                let _ = all.Next(&mut some, None);
                let items = items(&text);
                let zip = some.into_iter().flatten().find(|e| e.GetTitle(&items).unwrap().to_string().unwrap() == "Pack to a.zip").unwrap();
                zip.Invoke(&items, None).unwrap();
                let since = Instant::now();
                while !folder.join("a.zip").exists() {
                    assert!(since.elapsed() < Duration::from_secs(20), "nothing was packed");
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        });
    }
}
