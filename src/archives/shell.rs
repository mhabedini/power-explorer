//! Archives in Windows itself: entries in the right-click menu of Explorer, and this program as a
//! choice for archives. Both only when the user turns them on, and only for that user.

use super::make::Kind;
use crate::win;
use crate::win::wide;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use windows::Foundation::Uri;
use windows::Management::Deployment::{AddPackageOptions, PackageManager};
use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
use windows::core::HSTRING;

/// What to do with files that come from Explorer or a command line.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Act {
    Open,
    /// Asks how to unpack.
    Ask,
    /// Beside the archive.
    Here,
    /// Into a folder with the name of the archive.
    Own,
    To(PathBuf),
    /// Asks how to pack.
    Pack,
    PackAs(Kind),
    Test,
}

impl Act {
    /// The word of the command line.
    pub fn of(word: &str) -> Option<Self> {
        Some(match word {
            "--open-archive" => Self::Open,
            "--extract" => Self::Ask,
            "--extract-here" => Self::Here,
            "--extract-own" => Self::Own,
            "--pack-files" => Self::Pack,
            "--pack-7z" => Self::PackAs(Kind::SevenZip),
            "--pack-zip" => Self::PackAs(Kind::Zip),
            "--test-archive" => Self::Test,
            _ => return None,
        })
    }
}

/// How the entries stand in the menu.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Menu {
    Off,
    /// Below "Show more options".
    Old,
    /// In the first part of the menu of Windows 11.
    New,
}

/// The package that tells Windows 11 about the menu. It holds only a list and pictures, see
/// `assets/menu`. The program itself stays where it is.
const PACKAGE: &[u8] = include_bytes!("../../assets/menu/menu.msix");
const NAME: &str = "WindowsToolbox.Menu";
/// The number at its end says to Windows that nobody has signed it.
const PUBLISHER: &str = "CN=Windows Toolbox, OID.2.25.311729368913984317654407730594956997722=1";

const TYPE: &str = "WindowsToolbox.Archive";
const PROGRAM: &str = "Power Archives";
/// Its name in older versions.
const WAS: &str = "Toolbox Archives";
const ABOUT: &str = "Windows Toolbox Archives";
const VERB: &str = "WindowsToolbox.Archives";

/// The kinds that this program is offered for.
const TYPES: [&str; 28] = [
    "7z", "zip", "zipx", "rar", "tar", "gz", "tgz", "bz2", "tbz2", "xz", "txz", "zst", "tzst", "lz4", "lzma", "cab", "iso", "wim", "arj", "lzh", "lha", "cpio", "deb", "rpm", "dmg", "vhd", "cbz", "cbr",
];

fn exe() -> Result<String, String> {
    #[cfg(test)]
    if let Ok(program) = std::env::var("TOOLBOX_PROGRAM") {
        return Ok(program);
    }
    std::env::current_exe().map(|e| e.to_string_lossy().into_owned()).map_err(|e| e.to_string())
}

fn tell_explorer() {
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

fn put(path: &str, name: &str, value: &str) -> Result<(), String> {
    win::set_own_string(path, name, Some(value)).then_some(()).ok_or_else(|| "Windows did not allow the change.".to_owned())
}

// --- The kinds of files ---

pub fn has_types() -> bool {
    [PROGRAM, WAS].iter().any(|name| win::own_string("RegisteredApplications", name).is_some())
}

/// Puts the new name in the place of the old one, once, when the installed program was updated.
pub fn adopt() {
    let Ok(exe) = exe() else { return };
    let own = |path: String| win::own_string(&path, "").is_some_and(|c| c.to_lowercase().contains(&exe.to_lowercase()));
    if win::own_string("RegisteredApplications", WAS).is_some() && own(format!(r"Classes\{TYPE}\shell\open\command")) {
        let _ = add_types();
        if own(format!(r"Classes\*\shell\{VERB}\command")) {
            renew();
        }
    }
}

pub fn add_types() -> Result<(), String> {
    types_in("", &exe()?)?;
    tell_explorer();
    Ok(())
}

/// `corner` is a place of its own in the registry, for tests.
fn types_in(corner: &str, exe: &str) -> Result<(), String> {
    let can = format!(r"{corner}{ABOUT}\Capabilities");
    let icon = format!("{exe},-4");
    for key in [&can, &format!(r"{corner}Classes\{TYPE}\Application")] {
        put(key, "ApplicationName", PROGRAM)?;
        put(key, "ApplicationDescription", "Opens and packs archives.")?;
        put(key, "ApplicationIcon", &icon)?;
    }
    put(&format!(r"{corner}Classes\{TYPE}"), "", "Archive")?;
    put(&format!(r"{corner}Classes\{TYPE}\DefaultIcon"), "", &icon)?;
    put(&format!(r"{corner}Classes\{TYPE}\shell\open\command"), "", &format!("\"{exe}\" --open-archive \"%1\""))?;
    for e in TYPES {
        put(&format!(r"{can}\FileAssociations"), &format!(".{e}"), TYPE)?;
        put(&format!(r"{corner}Classes\.{e}\OpenWithProgids"), TYPE, "")?;
    }
    put(&format!("{corner}RegisteredApplications"), PROGRAM, &format!(r"Software\{can}"))?;
    win::set_own_string(&format!("{corner}RegisteredApplications"), WAS, None);
    Ok(())
}

pub fn remove_types() -> Result<(), String> {
    types_out("");
    tell_explorer();
    Ok(())
}

fn types_out(corner: &str) {
    for name in [PROGRAM, WAS] {
        win::set_own_string(&format!("{corner}RegisteredApplications"), name, None);
    }
    win::drop_own_key(&format!("{corner}{ABOUT}"));
    win::drop_own_key(&format!(r"{corner}Classes\{TYPE}"));
    for e in TYPES {
        win::set_own_string(&format!(r"{corner}Classes\.{e}\OpenWithProgids"), TYPE, None);
    }
}

// --- The right-click menu ---

pub fn menu() -> Menu {
    match () {
        _ if package().is_some() => Menu::New,
        _ if win::own_string(&format!(r"Classes\*\shell\{VERB}"), "").is_some() => Menu::Old,
        _ => Menu::Off,
    }
}

/// The full name of the package, when this user has it.
fn package() -> Option<HSTRING> {
    let all = PackageManager::new().ok()?.FindPackagesByUserSecurityIdNamePublisher(&HSTRING::new(), &NAME.into(), &PUBLISHER.into()).ok()?;
    all.into_iter().next()?.Id().ok()?.FullName().ok()
}

/// Asks Windows for the first part of its menu, for which it wants the permission of an
/// administrator. Without that the entries go where every program may put them. Waits for the user.
pub fn add_menu() -> Result<(), String> {
    let exe = exe()?;
    let _ = win::run_as_admin("--menu on");
    if package().is_some() {
        old_out("");
    } else {
        old_in("", &exe)?;
    }
    tell_explorer();
    Ok(())
}

pub fn remove_menu() -> Result<(), String> {
    old_out("");
    let gone = match package() {
        Some(name) => drop_package(&name),
        None => Ok(()),
    };
    tell_explorer();
    gone
}

/// `--menu on`, as administrator. The exit code.
pub fn run(word: &str) -> i32 {
    let done = match word {
        "on" => add_package(),
        _ => package().map_or(Ok(()), |p| drop_package(&p)),
    };
    i32::from(done.is_err())
}

fn add_package() -> Result<(), String> {
    let said = |e: windows::core::Error| e.message();
    let folder = std::env::current_exe().map_err(|e| e.to_string())?.parent().map(Path::to_owned).unwrap_or_default();
    // Only an administrator may write there, so nobody can change it before Windows reads it.
    let file = folder.join("menu.msix");
    std::fs::write(&file, PACKAGE).map_err(|e| e.to_string())?;
    let add = || {
        let options = AddPackageOptions::new()?;
        options.SetAllowUnsigned(true)?;
        options.SetForceUpdateFromAnyVersion(true)?;
        options.SetExternalLocationUri(&Uri::CreateUri(&HSTRING::from(folder.as_os_str()))?)?;
        PackageManager::new()?.AddPackageByUriAsync(&Uri::CreateUri(&HSTRING::from(file.as_os_str()))?, &options)?.join()
    };
    let done = add().map_err(said).and_then(|r| match r.ExtendedErrorCode() {
        Ok(code) if code.is_err() => Err(code.message()),
        _ => Ok(()),
    });
    let _ = std::fs::remove_file(&file);
    done
}

fn drop_package(name: &HSTRING) -> Result<(), String> {
    let done = PackageManager::new().and_then(|m| m.RemovePackageAsync(name)?.join());
    done.map(drop).map_err(|e| e.message())
}

/// The keys of the entries: for every archive to unpack, for everything to pack.
fn verbs() -> Vec<(String, &'static str, &'static str)> {
    let of = |e: &str| format!(r"SystemFileAssociations\.{e}");
    let mut all: Vec<_> = TYPES.iter().flat_map(|e| [(format!(r"{}\shell\{VERB}.Here", of(e)), "Unpack here", "--extract-here"), (format!(r"{}\shell\{VERB}.Own", of(e)), "Unpack to a folder of its own", "--extract-own")]).collect();
    all.extend(["*", "Directory"].map(|k| (format!(r"{k}\shell\{VERB}"), "Pack with Power Archives", "--pack-files")));
    all
}

fn old_in(corner: &str, exe: &str) -> Result<(), String> {
    for (key, name, word) in verbs() {
        let key = format!(r"{corner}Classes\{key}");
        put(&key, "", &crate::i18n::tr(name))?;
        put(&key, "Icon", &format!("{exe},-4"))?;
        // Also for many files at once.
        put(&key, "MultiSelectModel", "Player")?;
        put(&format!(r"{key}\command"), "", &format!("\"{exe}\" {word} \"%1\""))?;
    }
    Ok(())
}

fn old_out(corner: &str) {
    for (key, ..) in verbs() {
        win::drop_own_key(&format!(r"{corner}Classes\{key}"));
    }
}

/// The entries in the language that was just chosen. Those of Windows 11 ask for it themselves.
pub fn renew() {
    if menu() == Menu::Old
        && let Ok(exe) = exe()
    {
        let _ = old_in("", &exe);
    }
}

/// Everything goes, as when the program is removed.
pub fn forget() {
    if has_types() {
        types_out("");
    }
    old_out("");
    if let Some(name) = package() {
        let _ = drop_package(&name);
    }
}

/// Starts this program as Explorer would, and not as a part of the package of the menu. It can read
/// `input`, which may be longer than a command line.
pub fn start_apart(words: &[&str], input: &[u8]) -> bool {
    use windows::Win32::Foundation::{CloseHandle, HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation};
    use windows::Win32::Storage::FileSystem::WriteFile;
    use windows::Win32::System::Pipes::CreatePipe;
    use windows::Win32::System::Threading::*;
    use windows::core::{PCWSTR, PWSTR};
    let Ok(exe) = exe() else { return false };
    // One for tests stays beside the user's program.
    let apart = crate::places::is_apart().then(|| format!("--apart \"{}\"", crate::places::data().display()));
    let mut line = wide(&std::iter::once(format!("\"{exe}\"")).chain(apart).chain(words.iter().map(|w| format!("\"{w}\""))).collect::<Vec<_>>().join(" "));
    // PROCESS_CREATION_DESKTOP_APP_BREAKAWAY_ENABLE_PROCESS_TREE
    let policy: u32 = 1;
    unsafe {
        let mut size = 0;
        let _ = InitializeProcThreadAttributeList(None, 1, None, &mut size);
        let mut room = vec![0usize; size.div_ceil(size_of::<usize>())];
        let list = LPPROC_THREAD_ATTRIBUTE_LIST(room.as_mut_ptr().cast());
        if InitializeProcThreadAttributeList(Some(list), 1, None, &mut size).is_err() {
            return false;
        }
        let set = UpdateProcThreadAttribute(list, 0, PROC_THREAD_ATTRIBUTE_DESKTOP_APP_POLICY as usize, Some((&raw const policy).cast()), size_of::<u32>(), None, None).is_ok();
        let mut start = STARTUPINFOEXW { lpAttributeList: list, ..Default::default() };
        start.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        let (mut reads, mut writes) = (HANDLE::default(), HANDLE::default());
        let fed = !input.is_empty() && CreatePipe(&mut reads, &mut writes, None, 0).is_ok() && SetHandleInformation(reads, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT).is_ok();
        if fed {
            start.StartupInfo.dwFlags |= STARTF_USESTDHANDLES;
            start.StartupInfo.hStdInput = reads;
        }
        let mut process = PROCESS_INFORMATION::default();
        let flags = if set { EXTENDED_STARTUPINFO_PRESENT } else { PROCESS_CREATION_FLAGS(0) };
        let done = CreateProcessW(PCWSTR(wide(&exe).as_ptr()), Some(PWSTR(line.as_mut_ptr())), None, None, fed, flags, None, None, &start.StartupInfo, &mut process).is_ok();
        DeleteProcThreadAttributeList(list);
        if done {
            let _ = CloseHandle(process.hThread);
            let _ = CloseHandle(process.hProcess);
        }
        if fed {
            // Without a reader the writing ends at once.
            let _ = CloseHandle(reads);
            let mut rest = input;
            while done && !rest.is_empty() {
                let mut written = 0;
                if WriteFile(writes, Some(rest), Some(&mut written), None).is_err() || written == 0 {
                    break;
                }
                rest = &rest[written as usize..];
            }
            let _ = CloseHandle(writes);
        }
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// In a corner of the registry of its own.
    #[test]
    fn what_is_entered_comes_out() {
        let corner = format!(r"Windows Toolbox test shell {}\", std::process::id());
        win::set_own_string(&format!("{corner}RegisteredApplications"), WAS, Some("from an older version"));
        types_in(&corner, r"C:\x\WindowsToolbox.exe").unwrap();
        old_in(&corner, r"C:\x\WindowsToolbox.exe").unwrap();
        let read = |path: &str, name: &str| win::own_string(&format!("{corner}{path}"), name);
        assert_eq!(read(r"Classes\WindowsToolbox.Archive\shell\open\command", "").as_deref(), Some(r#""C:\x\WindowsToolbox.exe" --open-archive "%1""#));
        assert!(read(r"Classes\.rar\OpenWithProgids", TYPE).is_some());
        assert_eq!(read(r"Classes\.rar", ""), None, "the choice of the user is not touched");
        assert_eq!(read("RegisteredApplications", WAS), None, "it is not there under two names");
        let can = read("RegisteredApplications", PROGRAM).unwrap();
        assert_eq!(win::own_string(&format!(r"{}\FileAssociations", can.strip_prefix(r"Software\").unwrap()), ".zip").as_deref(), Some(TYPE));
        let here = format!(r"Classes\SystemFileAssociations\.7z\shell\{VERB}.Here\command");
        assert!(read(&here, "").unwrap().contains("--extract-here"));
        types_out(&corner);
        old_out(&corner);
        assert!(read(&here, "").is_none() && read("RegisteredApplications", PROGRAM).is_none() && read(r"Classes\.rar\OpenWithProgids", TYPE).is_none());
        win::drop_own_key(corner.trim_end_matches('\\'));
    }

    #[test]
    fn words_are_known() {
        for (_, _, word) in verbs() {
            assert!(Act::of(word).is_some(), "{word}");
        }
        assert_eq!(Act::of("--nothing"), None);
    }
}
