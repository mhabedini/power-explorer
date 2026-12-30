//! Puts the program on the computer and takes it off again: its files, the Start menu, the list
//! of installed apps, "Open with" for music and video, and the service.
//!
//! The setup is the program itself under another name. Its window runs as the user and starts a
//! second copy as administrator, `--install` or `--remove`, that does the work here and tells how
//! it went by its exit code.

use crate::media::library::{AUDIO, VIDEO};
use crate::payload::{self, Payload};
use crate::win::{self, wide};
use crate::{i18n, service};
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::Storage::FileSystem::{MOVE_FILE_FLAGS, MOVEFILE_DELAY_UNTIL_REBOOT, MOVEFILE_REPLACE_EXISTING, MoveFileExW};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, IPersistFile,
};
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::*;
use windows::core::{Error, HRESULT, Interface, PCWSTR, Result};

/// Starts the program only to load its libraries once.
pub const WARM: &str = "--warm";
// The program was called Windows Toolbox. Where nobody reads it, it still is, so that an update finds the program, its data, its
// service and the choices of the user in Windows.
const EXE: &str = "WindowsToolbox.exe";
const LINK: &str = "Power Explorer.lnk";
const OLD_LINK: &str = "Windows Toolbox.lnk";
/// In the settings of Windows, in older versions.
const OLD_NAMES: [&str; 5] = ["Windows Toolbox", "Toolbox Video Player", "Toolbox Music Player", "Toolbox Downloads", "Power Downloads"];
const APPS: &str = r"Microsoft\Windows\CurrentVersion\Uninstall\WindowsToolbox";
const RUN_BOX: &str = r"Microsoft\Windows\CurrentVersion\App Paths\WindowsToolbox.exe";
const OPENS: &str = r"Classes\Applications\WindowsToolbox.exe";
const ABOUT: &str = "Windows Toolbox";

/// The files that one of the players opens. In "Open with", in the settings of Windows and on the
/// files each player has a name and an icon of its own. The program itself keeps the toolbox.
struct Kind {
    id: &'static str,
    /// What the files are.
    name: &'static str,
    player: &'static str,
    about: &'static str,
    /// The number of its icon in the exe, see `build.rs`.
    icon: u32,
    endings: &'static [&'static str],
}

/// The links that the downloads open, beside torrent files.
const MAGNET: &str = "WindowsToolbox.Magnet";
/// The kind of link that leads into a room to watch together.
const ROOM: &str = "watchtogether";
const DOWNLOADS: &str = "Power Download Manager";

const KINDS: [Kind; 3] = [
    Kind {
        id: "WindowsToolbox.Video",
        name: "Video",
        player: "Power Video Player",
        about: "Plays films, and remembers where you left off.",
        icon: 3,
        endings: &VIDEO,
    },
    Kind {
        id: "WindowsToolbox.Music",
        name: "Music",
        player: "Power Music Player",
        about: "Plays music, and remembers where you left off.",
        icon: 2,
        endings: &AUDIO,
    },
    Kind {
        id: "WindowsToolbox.Torrent",
        name: "Torrent",
        player: DOWNLOADS,
        about: "Downloads links and torrents.",
        icon: 1,
        endings: &["torrent"],
    },
];

/// Where everything goes. A test has its own folders and its own corner of the registry.
pub struct Place {
    folder: PathBuf,
    menu: PathBuf,
    desktop: PathBuf,
    hive: HKEY,
    software: String,
    /// The service, and what Windows is told, belong only to a real installation.
    real: bool,
}

impl Place {
    /// For everyone who uses the computer.
    pub fn everyone() -> Option<Self> {
        Some(Self {
            folder: win::known_folder(&FOLDERID_ProgramFiles)?.join("Windows Toolbox"),
            menu: win::known_folder(&FOLDERID_CommonPrograms)?,
            desktop: win::known_folder(&FOLDERID_PublicDesktop)?,
            hive: HKEY_LOCAL_MACHINE,
            software: "SOFTWARE".into(),
            real: true,
        })
    }

    pub fn exe(&self) -> PathBuf {
        self.folder.join(EXE)
    }

    pub fn on_desktop(&self) -> bool {
        [LINK, OLD_LINK].iter().any(|l| self.desktop.join(l).exists())
    }
}

/// The version that is installed.
pub fn installed() -> Option<String> {
    win::reg_string(&format!(r"SOFTWARE\{APPS}"), "DisplayVersion")
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Step {
    Service = 1,
    Files = 2,
    Shortcuts = 3,
    Registry = 4,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Failed {
    step: Step,
    code: u32,
}

impl Failed {
    fn exit_code(self) -> i32 {
        ((self.step as u32) << 16 | self.code & 0xFFFF) as i32
    }

    fn from_exit(exit: u32) -> Option<Self> {
        let step = [Step::Service, Step::Files, Step::Shortcuts, Step::Registry].into_iter().find(|s| *s as u32 == exit >> 16)?;
        Some(Self { step, code: exit & 0xFFFF })
    }

    fn text(self) -> String {
        let why = Error::from_hresult(HRESULT::from_win32(self.code)).message();
        let why = why.trim().trim_end_matches('.');
        match self.step {
            Step::Service => format!("The background service could not be changed: {why}"),
            Step::Files => format!("The files of the program could not be changed: {why}"),
            Step::Shortcuts => format!("The shortcuts could not be changed: {why}"),
            Step::Registry => format!("The program could not be entered in Windows: {why}"),
        }
    }
}

trait At<T> {
    fn at(self, step: Step) -> std::result::Result<T, Failed>;
}

impl<T> At<T> for Result<T> {
    fn at(self, step: Step) -> std::result::Result<T, Failed> {
        self.map_err(|e| Failed { step, code: WIN32_ERROR::from_error(&e).map_or(e.code().0 as u32, |w| w.0) })
    }
}

impl<T> At<T> for std::io::Result<T> {
    fn at(self, step: Step) -> std::result::Result<T, Failed> {
        self.map_err(|e| Failed { step, code: e.raw_os_error().unwrap_or(0) as u32 })
    }
}

/// Runs a copy of this program as administrator with `words`, and waits for it.
pub fn as_admin(words: &str) -> std::result::Result<(), String> {
    match win::run_as_admin(words)? {
        0 => Ok(()),
        exit => Err(Failed::from_exit(exit).map_or_else(|| format!("The setup ended early (code {exit})."), Failed::text)),
    }
}

/// `--install [--desktop]` and `--remove`. Returns the exit code.
pub fn run(words: &[&str]) -> i32 {
    let Some(place) = Place::everyone() else { return Failed { step: Step::Files, code: 3 }.exit_code() };
    let done = match words {
        ["--remove"] => remove(&place),
        _ => std::env::current_exe().at(Step::Files).and_then(|from| {
            // It is read with the rights of an administrator, so until then nobody may put another file in its place.
            let _held = (from != place.exe()).then(|| crate::update::hold(&from));
            install(&place, &from, words.contains(&"--desktop"))
        }),
    };
    done.err().map_or(0, Failed::exit_code)
}

/// `from` is the file to install. A window of the installed program is closed first.
fn install(place: &Place, from: &Path, desktop: bool) -> std::result::Result<(), Failed> {
    let first = !place.exe().exists();
    // Two versions at a time would write over each other's lists. It saves everything as it closes.
    win::close_program(&place.exe());
    let done = put_in(place, from, desktop);
    if done.is_err() && first {
        // Leave nothing half done.
        let _ = remove(place);
    }
    done
}

fn put_in(place: &Place, from: &Path, desktop: bool) -> std::result::Result<(), Failed> {
    let exe = place.exe();
    let payload = Payload::of(from).ok_or_else(|| std::io::Error::from_raw_os_error(2)).at(Step::Files)?;
    if place.real {
        service::stop().at(Step::Service)?;
    }
    let mut size = put_libraries(place, &payload).at(Step::Files)?;
    // Under another name first, so that a copy that fails leaves the old program whole.
    let fresh = exe.with_extension("new");
    size += copy_program(from, &fresh, payload.program()).at(Step::Files)?;
    // A setup from the internet is marked as such, and the mark is copied along. Windows would ask
    // about the program each time it starts.
    let _ = std::fs::remove_file(format!("{}:Zone.Identifier", fresh.display()));
    clear(place, &exe).at(Step::Files)?;
    std::fs::rename(&fresh, &exe).at(Step::Files)?;

    shortcut(&place.menu.join(LINK), &exe).at(Step::Shortcuts)?;
    if desktop {
        shortcut(&place.desktop.join(LINK), &exe).at(Step::Shortcuts)?;
    }
    for folder in [&place.menu, &place.desktop] {
        gone(std::fs::remove_file(folder.join(OLD_LINK))).at(Step::Shortcuts)?;
    }
    // First without what an older version entered and this one does not.
    strike(place).and_then(|_| enter(place, &exe, size)).at(Step::Registry)?;
    if place.real {
        service::install(&exe).at(Step::Service)?;
        tell_explorer();
        // Nobody waits for it.
        let _ = std::process::Command::new(&exe).arg(WARM).spawn();
    }
    Ok(())
}

/// The libraries of the players and of the archives go in folders of their own. The ones that are there already stay,
/// which spares the drive. Returns their size.
fn put_libraries(place: &Place, payload: &Payload) -> std::io::Result<u64> {
    for folder in payload::FOLDERS {
        std::fs::create_dir_all(place.folder.join(folder))?;
    }
    let list = payload.list()?;
    let home = |name: &str| place.folder.join(payload::home(name));
    payload.unpack(
        |item| !item.is_at(&home(&item.name)),
        |name, bytes| {
            let to = home(name);
            let fresh = to.with_extension("new");
            std::fs::write(&fresh, bytes)?;
            clear(place, &to)?;
            std::fs::rename(fresh, to)
        },
    )?;
    // What an older version had and this one has not.
    for file in payload::installed_in(&place.folder) {
        if !list.iter().any(|i| file.as_os_str().eq_ignore_ascii_case(home(&i.name))) {
            let _ = clear(place, &file);
        }
    }
    Ok(list.iter().map(|i| i.size).sum())
}

/// Copies the program out of its setup, which carries more behind it: only the first `most` bytes.
fn copy_program(from: &Path, to: &Path, most: Option<u64>) -> std::io::Result<u64> {
    use std::io::Read;
    let Some(most) = most else { return std::fs::copy(from, to) };
    let mut out = std::fs::File::create(to)?;
    let size = std::io::copy(&mut std::fs::File::open(from)?.take(most), &mut out)?;
    out.sync_all()?;
    Ok(size)
}

fn remove(place: &Place) -> std::result::Result<(), Failed> {
    if place.real {
        service::remove().at(Step::Service)?;
    }
    for link in [LINK, OLD_LINK] {
        gone(std::fs::remove_file(place.menu.join(link))).at(Step::Shortcuts)?;
        gone(std::fs::remove_file(place.desktop.join(link))).at(Step::Shortcuts)?;
    }
    strike(place).at(Step::Registry)?;
    let _ = std::fs::remove_file(place.exe().with_extension("new"));
    clear(place, &place.exe()).at(Step::Files)?;
    service::forget_names(&place.exe()).at(Step::Files)?;
    for file in payload::installed_in(&place.folder) {
        clear(place, &file).at(Step::Files)?;
    }
    // These only go when they are empty, so nothing of the user's is lost.
    for folder in payload::FOLDERS {
        let _ = std::fs::remove_dir(place.folder.join(folder));
    }
    let _ = std::fs::remove_dir(&place.folder);
    if place.real {
        tell_explorer();
    }
    Ok(())
}

/// What was not there needs no removing.
fn gone(done: std::io::Result<()>) -> std::io::Result<()> {
    match done {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        done => done,
    }
}

/// Deletes a file, also a program that runs: Windows lets that be moved, though not deleted. It
/// goes to the temporary files of Windows, which deletes it at the next start.
fn clear(place: &Place, file: &Path) -> std::io::Result<()> {
    let first = gone(std::fs::remove_file(file));
    if first.is_ok() || !place.real {
        return first;
    }
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let aside = format!("{name} {}.old", std::process::id());
    let windows = win::known_folder(&FOLDERID_Windows).map(|w| w.join("Temp"));
    for folder in windows.iter().chain([&place.folder]) {
        let to = folder.join(&aside);
        if move_file(file, Some(&to), MOVEFILE_REPLACE_EXISTING).is_ok() {
            let _ = move_file(&to, None, MOVEFILE_DELAY_UNTIL_REBOOT);
            return Ok(());
        }
    }
    first
}

fn move_file(from: &Path, to: Option<&Path>, how: MOVE_FILE_FLAGS) -> Result<()> {
    let from = wide(&from.to_string_lossy());
    let to = to.map(|t| wide(&t.to_string_lossy()));
    unsafe { MoveFileExW(PCWSTR(from.as_ptr()), to.as_ref().map_or(PCWSTR::null(), |t| PCWSTR(t.as_ptr())), how) }
}

fn shortcut(link: &Path, exe: &Path) -> Result<()> {
    let (link, exe) = (wide(&link.to_string_lossy()), wide(&exe.to_string_lossy()));
    let about = wide("File explorer, file tools, archives, media player and PC check");
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        shell.SetPath(PCWSTR(exe.as_ptr()))?;
        shell.SetDescription(PCWSTR(about.as_ptr()))?;
        shell.cast::<IPersistFile>()?.Save(PCWSTR(link.as_ptr()), true)
    }
}

fn tell_explorer() {
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

// --- The registry ---

enum Value<'a> {
    Text(&'a str),
    Number(u32),
}

fn write(place: &Place, path: &str, name: &str, value: Value) -> Result<()> {
    let (path, name) = (wide(&format!(r"{}\{path}", place.software)), wide(name));
    let (kind, bytes): (_, Vec<u8>) = match value {
        Value::Text(t) => (REG_SZ, wide(t).iter().flat_map(|c| c.to_le_bytes()).collect()),
        Value::Number(n) => (REG_DWORD, n.to_le_bytes().to_vec()),
    };
    let mut key = HKEY::default();
    unsafe {
        let access = KEY_SET_VALUE | KEY_WOW64_64KEY;
        RegCreateKeyExW(place.hive, PCWSTR(path.as_ptr()), None, None, REG_OPTION_NON_VOLATILE, access, None, &mut key, None).ok()?;
        let done = RegSetValueExW(key, PCWSTR(name.as_ptr()), None, kind, Some(&bytes)).ok();
        let _ = RegCloseKey(key);
        done
    }
}

/// The list of installed apps, the box that runs a program by its name, and "Open with". What
/// opens a file by default stays the choice of the user, in the settings of Windows.
fn enter(place: &Place, exe: &Path, size: u64) -> Result<()> {
    use Value::{Number, Text};
    let path = exe.to_string_lossy();
    let folder = place.folder.to_string_lossy();
    let (remove, open) = (format!("\"{path}\" --uninstall"), format!("\"{path}\" \"%1\""));
    let icon = format!("{path},0");
    let set = |key: &str, name: &str, value: Value| write(place, key, name, value);

    set(APPS, "DisplayName", Text("Power Explorer"))?;
    set(APPS, "DisplayVersion", Text(env!("CARGO_PKG_VERSION")))?;
    set(APPS, "DisplayIcon", Text(&icon))?;
    set(APPS, "InstallLocation", Text(&folder))?;
    set(APPS, "UninstallString", Text(&remove))?;
    set(APPS, "EstimatedSize", Number((size / 1024) as u32))?;
    set(APPS, "NoModify", Number(1))?;
    set(APPS, "NoRepair", Number(1))?;
    set(RUN_BOX, "", Text(&path))?;

    set(OPENS, "FriendlyAppName", Text("Power Explorer"))?;
    set(&format!(r"{OPENS}\shell\open\command"), "", Text(&open))?;
    for Kind { id, name, player, about, icon, endings } in KINDS {
        let icon = format!("{path},-{icon}");
        let open = if player == DOWNLOADS { format!("\"{path}\" --download \"%1\"") } else { open.clone() };
        let can = format!(r"{ABOUT}\{player}\Capabilities");
        set("RegisteredApplications", player, Text(&format!(r"{}\{can}", place.software)))?;
        // The same for the settings of Windows, and for "Open with".
        for key in [&can, &format!(r"Classes\{id}\Application")] {
            set(key, "ApplicationName", Text(player))?;
            set(key, "ApplicationDescription", Text(about))?;
            set(key, "ApplicationIcon", Text(&icon))?;
        }
        set(&format!(r"Classes\{id}"), "", Text(name))?;
        set(&format!(r"Classes\{id}\DefaultIcon"), "", Text(&icon))?;
        set(&format!(r"Classes\{id}\shell\open\command"), "", Text(&open))?;
        for e in endings {
            set(&format!(r"{OPENS}\SupportedTypes"), &format!(".{e}"), Text(""))?;
            set(&format!(r"{can}\FileAssociations"), &format!(".{e}"), Text(id))?;
            set(&format!(r"Classes\.{e}\OpenWithProgids"), id, Text(""))?;
        }
    }
    // Offered for magnet links. Which program opens them stays the choice of the user.
    set(&format!(r"{ABOUT}\{DOWNLOADS}\Capabilities\URLAssociations"), "magnet", Text(MAGNET))?;
    set(&format!(r"Classes\{ROOM}"), "", Text("Room to watch together"))?;
    set(&format!(r"Classes\{ROOM}"), "URL Protocol", Text(""))?;
    set(&format!(r"Classes\{ROOM}\shell\open\command"), "", Text(&format!("\"{path}\" --join \"%1\"")))?;
    set(&format!(r"Classes\{MAGNET}"), "", Text("Magnet link"))?;
    set(&format!(r"Classes\{MAGNET}"), "URL Protocol", Text(""))?;
    set(&format!(r"Classes\{MAGNET}\DefaultIcon"), "", Text(&icon))?;
    set(&format!(r"Classes\{MAGNET}\shell\open\command"), "", Text(&format!("\"{path}\" --download \"%1\"")))?;
    Ok(())
}

/// Takes out what [`enter`] put in, and nothing else.
fn strike(place: &Place) -> Result<()> {
    let known = |code: WIN32_ERROR| if matches!(code.0, 2 | 3) { ERROR_SUCCESS } else { code };
    let full = |path: &str| wide(&format!(r"{}\{path}", place.software));
    let tree = |path: &str| unsafe { known(RegDeleteTreeW(place.hive, PCWSTR(full(path).as_ptr()))).ok() };
    let value = |path: &str, name: &str| unsafe {
        known(RegDeleteKeyValueW(place.hive, PCWSTR(full(path).as_ptr()), PCWSTR(wide(name).as_ptr()))).ok()
    };
    for path in [APPS, RUN_BOX, OPENS, ABOUT] {
        tree(path)?;
    }
    tree(&format!(r"Classes\{MAGNET}"))?;
    tree(&format!(r"Classes\{ROOM}"))?;
    for name in OLD_NAMES {
        value("RegisteredApplications", name)?;
    }
    for Kind { id, player, endings, .. } in KINDS {
        value("RegisteredApplications", player)?;
        tree(&format!(r"Classes\{id}"))?;
        for e in endings {
            value(&format!(r"Classes\.{e}\OpenWithProgids"), id)?;
        }
    }
    Ok(())
}

/// Starts the installed program as the user, also when the setup runs as administrator.
pub fn open() -> std::result::Result<(), String> {
    let exe = Place::everyone().ok_or("The program was not found.")?.exe();
    let started = if win::is_admin() {
        std::process::Command::new("explorer.exe").arg(&exe).spawn()
    } else {
        std::process::Command::new(&exe).spawn()
    };
    started.map(drop).map_err(|e| i18n::tr(&e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::explorer::in_windows::LIBRARY;
    use crate::media::ffmpeg::{FILES, FOLDER};

    fn read(path: &str, name: &str) -> Option<String> {
        let (path, name) = (wide(path), wide(name));
        let mut text = [0u16; 512];
        let mut size = size_of_val(&text) as u32;
        let (path, name) = (PCWSTR(path.as_ptr()), PCWSTR(name.as_ptr()));
        let into = Some(text.as_mut_ptr().cast());
        unsafe { RegGetValueW(HKEY_CURRENT_USER, path, name, RRF_RT_REG_SZ, None, into, Some(&mut size)) }.ok().ok()?;
        Some(win::from_wide(&text))
    }

    /// In a folder and a key of its own, with tiny files for the program and its libraries.
    #[test]
    fn what_goes_in_comes_out() {
        let folder = crate::scratch::Scratch::new("setup");
        let software = format!(r"Software\Windows Toolbox test {}", std::process::id());
        let place = Place {
            folder: folder.join("Program"),
            menu: folder.join("Menu"),
            desktop: folder.join("Desktop"),
            hive: HKEY_CURRENT_USER,
            software: software.clone(),
            real: false,
        };
        for f in [&place.menu, &place.desktop] {
            std::fs::create_dir_all(f).unwrap();
        }
        let setup = folder.join("Setup.exe");
        std::fs::write(&setup, "first").unwrap();
        assert!(install(&place, &setup, false).is_err(), "without the libraries");
        std::fs::create_dir_all(folder.join(FOLDER)).unwrap();
        for f in FILES.iter().chain([&payload::LICENCE]) {
            std::fs::write(folder.join(FOLDER).join(f), f).unwrap();
        }
        assert!(install(&place, &setup, false).is_err(), "without 7-Zip");
        std::fs::create_dir_all(folder.join("7zip")).unwrap();
        for f in ["7z.dll", "7z.sfx", payload::LICENCE] {
            std::fs::write(folder.join("7zip").join(f), format!("7-Zip {f}")).unwrap();
        }
        assert!(install(&place, &setup, false).is_err(), "without the library for File Explorer");
        std::fs::write(folder.join(LIBRARY), "preview").unwrap();
        assert!(install(&place, &setup, false).is_err(), "without the licences of what is compiled in");
        std::fs::write(folder.join(payload::OTHERS), "MIT").unwrap();
        assert!(install(&place, &setup, false).is_err(), "without our own licence");
        std::fs::write(folder.join(payload::OWN), "GPL").unwrap();
        let _ = std::fs::write(format!("{}:Zone.Identifier", setup.display()), "[ZoneTransfer]\r\nZoneId=3");
        // Another program that opens films stays in the list.
        let films = r"Classes\.mp4\OpenWithProgids";
        write(&place, films, "Other.Player", Value::Text("")).unwrap();

        install(&place, &setup, false).unwrap();
        assert_eq!(std::fs::read_to_string(place.exe()).unwrap(), "first");
        assert!(std::fs::metadata(format!("{}:Zone.Identifier", place.exe().display())).is_err());
        assert!(place.menu.join(LINK).exists() && !place.on_desktop());
        let library = place.folder.join(FOLDER).join(FILES[0]);
        assert_eq!(std::fs::read_to_string(&library).unwrap(), FILES[0]);
        for f in ["7z.dll", "7z.sfx", payload::LICENCE] {
            assert_eq!(std::fs::read_to_string(place.folder.join("7zip").join(f)).unwrap(), format!("7-Zip {f}"));
        }
        assert_eq!(std::fs::read_to_string(place.folder.join(LIBRARY)).unwrap(), "preview");
        assert_eq!(std::fs::read_to_string(place.folder.join(payload::OTHERS)).unwrap(), "MIT");
        assert_eq!(std::fs::read_to_string(place.folder.join(payload::OWN)).unwrap(), "GPL");
        let key = |path: &str| format!(r"{software}\{path}");
        let exe = place.exe().display().to_string();
        assert_eq!(read(&key(APPS), "UninstallString"), Some(format!("\"{exe}\" --uninstall")));
        assert_eq!(read(&key(APPS), "DisplayVersion").as_deref(), Some(env!("CARGO_PKG_VERSION")));
        assert_eq!(read(&key(r"Classes\WindowsToolbox.Video\shell\open\command"), ""), Some(format!("\"{exe}\" \"%1\"")));
        assert!(read(&key(films), "WindowsToolbox.Video").is_some());
        // The players have a name and an icon of their own, the program keeps its own.
        for (kind, player, icon) in [("Video", "Power Video Player", 3), ("Music", "Power Music Player", 2)] {
            let icon = Some(format!("{exe},-{icon}"));
            assert_eq!(read(&key(&format!(r"Classes\WindowsToolbox.{kind}\Application")), "ApplicationName").as_deref(), Some(player));
            assert_eq!(read(&key(&format!(r"Classes\WindowsToolbox.{kind}\Application")), "ApplicationIcon"), icon);
            assert_eq!(read(&key(&format!(r"Classes\WindowsToolbox.{kind}\DefaultIcon")), ""), icon);
            let can = read(&key("RegisteredApplications"), player).unwrap();
            assert_eq!(read(&can, "ApplicationIcon"), icon);
        }
        assert_eq!(read(&key(APPS), "DisplayIcon"), Some(format!("{exe},0")));
        let fetch = Some(format!("\"{exe}\" --download \"%1\""));
        for id in ["WindowsToolbox.Torrent", MAGNET] {
            assert_eq!(read(&key(&format!(r"Classes\{id}\shell\open\command")), ""), fetch);
        }
        assert_eq!(read(&key(&format!(r"Classes\{ROOM}\shell\open\command")), ""), Some(format!("\"{exe}\" --join \"%1\"")));
        let can = read(&key("RegisteredApplications"), DOWNLOADS).unwrap();
        assert_eq!(read(&format!(r"{can}\URLAssociations"), "magnet").as_deref(), Some(MAGNET));
        assert_eq!(read(&key(r"Classes\magnet"), ""), None, "the choice of the user is not touched");
        for name in OLD_NAMES {
            write(&place, "RegisteredApplications", name, Value::Text("from an older version")).unwrap();
        }
        for folder in [&place.menu, &place.desktop] {
            std::fs::create_dir_all(folder).unwrap();
            std::fs::write(folder.join(OLD_LINK), "from an older version").unwrap();
        }
        assert!(place.on_desktop(), "the setup knows the old one too");

        // A newer one goes over it, and takes away what only the older one had.
        let older = library.with_file_name("avutil-1.dll");
        std::fs::write(&older, "older").unwrap();
        std::fs::write(&setup, "second").unwrap();
        install(&place, &setup, true).unwrap();
        assert!(OLD_NAMES.iter().all(|name| read(&key("RegisteredApplications"), name).is_none()));
        assert!(!place.menu.join(OLD_LINK).exists() && !place.desktop.join(OLD_LINK).exists());
        assert_eq!(std::fs::read_to_string(place.exe()).unwrap(), "second");
        assert!(place.on_desktop() && library.exists() && !older.exists());

        // What the user put in the folder stays.
        std::fs::write(place.folder.join("mine.txt"), "mine").unwrap();
        remove(&place).unwrap();
        assert!(!place.exe().exists() && place.folder.join("mine.txt").exists());
        assert!(!place.folder.join(FOLDER).exists() && !place.folder.join("7zip").exists() && !place.folder.join(LIBRARY).exists());
        assert!(!place.folder.join(payload::OTHERS).exists() && !place.folder.join(payload::OWN).exists());
        assert!(!place.menu.join(LINK).exists() && !place.on_desktop());
        assert_eq!(read(&key(APPS), "UninstallString"), None);
        assert_eq!(read(&key(films), "WindowsToolbox.Video"), None);
        assert!(read(&key(films), "Other.Player").is_some());
        assert_eq!(read(&key("RegisteredApplications"), "Power Video Player"), None);
        assert_eq!(read(&key(r"Classes\WindowsToolbox.Video\Application"), "ApplicationName"), None);
        assert_eq!(read(&key(&format!(r"Classes\{MAGNET}")), ""), None);
        assert_eq!(read(&key(&format!(r"Classes\{ROOM}")), ""), None);
        assert_eq!(read(&key("RegisteredApplications"), DOWNLOADS), None);
        // Once more does no harm.
        remove(&place).unwrap();

        let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(wide(&software).as_ptr())) };
    }

    /// `TOOLBOX_SETUP=dist/WindowsToolboxSetup.exe cargo test installs_the_real_setup -- --ignored --nocapture`:
    /// the finished setup, into a folder of the test and out again.
    #[test]
    #[ignore]
    fn installs_the_real_setup() {
        let folder = crate::scratch::Scratch::new("real setup");
        let software = format!(r"Software\Windows Toolbox test {}", std::process::id());
        let place = Place {
            folder: folder.join("Program"),
            menu: folder.join("Menu"),
            desktop: folder.join("Desktop"),
            hive: HKEY_CURRENT_USER,
            software: software.clone(),
            real: false,
        };
        std::fs::create_dir_all(&place.menu).unwrap();
        let setup = std::path::absolute(std::env::var("TOOLBOX_SETUP").unwrap()).unwrap();
        let project = Path::new(env!("CARGO_MANIFEST_DIR")).join("ffmpeg");
        for round in ["new", "again"] {
            let begun = std::time::Instant::now();
            install(&place, &setup, false).unwrap();
            println!("{round}: {:?}", begun.elapsed());
        }
        for file in FILES {
            assert!(std::fs::read(place.folder.join(FOLDER).join(file)).unwrap() == std::fs::read(project.join("bin").join(file)).unwrap());
        }
        assert!(place.folder.join(FOLDER).join(payload::LICENCE).exists() && place.folder.join(LIBRARY).exists());
        let seven = Path::new(env!("CARGO_MANIFEST_DIR")).join("7zip");
        for (put, from) in [("7z.dll", "bin/7z.dll"), ("7z.sfx", "bin/7z.sfx"), ("LICENSE.txt", "LICENSE.txt")] {
            assert!(std::fs::read(place.folder.join("7zip").join(put)).unwrap() == std::fs::read(seven.join(from)).unwrap());
        }
        let others = Path::new(env!("CARGO_MANIFEST_DIR")).join(payload::OTHERS);
        assert!(std::fs::read(place.folder.join(payload::OTHERS)).unwrap() == std::fs::read(others).unwrap());
        assert!(std::fs::read_to_string(place.folder.join(payload::OWN)).unwrap() == crate::licences::own());
        let program = std::fs::read(place.exe()).unwrap();
        assert!(std::fs::read(&setup).unwrap().starts_with(&program) && Payload::of(&place.exe()).is_some());
        println!("the program alone: {} bytes", program.len());
        remove(&place).unwrap();
        assert!(!place.folder.exists());
        let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(wide(&software).as_ptr())) };
    }

    #[test]
    fn exit_codes_say_what_went_wrong() {
        let failed = Failed { step: Step::Files, code: 5 };
        assert_eq!(Failed::from_exit(failed.exit_code() as u32), Some(failed));
        assert!(failed.text().starts_with("The files of the program could not be changed: "));
        assert_eq!(Failed::from_exit(1), None);
    }
}
