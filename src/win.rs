//! Small safe wrappers over the Win32 calls used in more than one place.

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::Win32::System::Power::{
    ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, GetSystemPowerStatus,
    PlatformRoleMobile, PlatformRoleSlate, PowerDeterminePlatformRole, SYSTEM_POWER_STATUS,
    SetThreadExecutionState,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY, RRF_RT_REG_BINARY,
    RRF_RT_REG_DWORD, RRF_RT_REG_QWORD,
    RRF_RT_REG_SZ, RRF_SUBKEY_WOW6464KEY, RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW,
};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::UI::Shell::{IsUserAnAdmin, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{PCSTR, PCWSTR, PWSTR};

pub const GENERIC_READ: u32 = 0x8000_0000;
pub const GENERIC_WRITE: u32 = 0x4000_0000;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Reads UTF-16 up to the first NUL.
pub fn from_wide(s: &[u16]) -> String {
    let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    String::from_utf16_lossy(&s[..end]).trim().to_owned()
}

pub fn is_admin() -> bool {
    unsafe { IsUserAnAdmin().as_bool() }
}

/// Opens a file, folder or `ms-settings:` address with its default program.
pub fn shell_open(target: &str) -> Result<(), String> {
    shell_execute("open", target, "")
}

/// Opens a file as Explorer does, where a program finds what lies beside it.
pub fn open_file(path: &str) -> Result<(), String> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let folder = std::path::Path::new(path).parent().map(|p| wide(&p.to_string_lossy())).unwrap_or_else(|| wide(""));
    let file = wide(path);
    // Its default action, which is not always "open".
    let code = unsafe { ShellExecuteW(owner(), PCWSTR::null(), PCWSTR(file.as_ptr()), PCWSTR::null(), PCWSTR(folder.as_ptr()), SW_SHOWNORMAL) }.0 as isize;
    if code > 32 { Ok(()) } else { Err(windows::core::Error::from_thread().message()) }
}

/// Whether Windows knows a program for files with this ending.
pub fn has_program(ending: &str) -> bool {
    use windows::Win32::UI::Shell::{ASSOCF_INIT_IGNOREUNKNOWN, ASSOCF_NOTRUNCATE, ASSOCSTR_FRIENDLYAPPNAME, AssocQueryStringW};
    if ending.is_empty() {
        return false;
    }
    let ending = wide(&format!(".{ending}"));
    let mut room = [0u16; 1024];
    let mut long = room.len() as u32;
    // Its name and not its file, as apps of the Store have none.
    let found = unsafe { AssocQueryStringW(ASSOCF_INIT_IGNOREUNKNOWN | ASSOCF_NOTRUNCATE, ASSOCSTR_FRIENDLYAPPNAME, PCWSTR(ending.as_ptr()), PCWSTR::null(), Some(windows::core::PWSTR(room.as_mut_ptr())), &mut long) };
    found.is_ok() && long > 1
}

/// Opens Explorer at the folder of a file, with the file selected.
pub fn show_in_folder(path: &str) -> Result<(), String> {
    shell_execute("open", "explorer.exe", &format!("/select,\"{path}\""))
}

/// Moves files to the Recycle Bin, as one action that Explorer can undo. Where a drive has no
/// Recycle Bin, Windows asks before deleting for good.
pub fn recycle(paths: &[String]) -> Result<(), String> {
    use windows::Win32::UI::Shell::{SHFILEOPSTRUCTW, SHFileOperationW};
    const FO_DELETE: u32 = 3;
    // Silent, no question of its own, Recycle Bin, no error boxes, but a warning before deleting for good.
    const FLAGS: u16 = 0x4 | 0x10 | 0x40 | 0x400 | 0x4000;
    if paths.is_empty() {
        return Ok(());
    }
    // Names one after another, each ending in a NUL, and the list in another.
    let from: Vec<u16> = paths.iter().flat_map(|p| p.encode_utf16().chain(std::iter::once(0))).chain(std::iter::once(0)).collect();
    let mut op = SHFILEOPSTRUCTW { wFunc: FO_DELETE, pFrom: PCWSTR(from.as_ptr()), fFlags: FLAGS, ..Default::default() };
    let code = unsafe { SHFileOperationW(&mut op) };
    match code {
        0 if op.fAnyOperationsAborted.as_bool() => Err("Stopped before the end.".into()),
        0 => Ok(()),
        code => Err(format!("Windows could not move them (code {code}).")),
    }
}

/// Starts this exe again through the UAC prompt.
pub fn relaunch_as_admin(args: &str) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    shell_execute("runas", &exe.to_string_lossy(), args)
}

/// Opens it through the UAC prompt.
pub fn shell_run_as(what: &str) -> Result<(), String> {
    shell_execute("runas", what, "")
}

/// Runs this exe through the UAC prompt and waits for its end. Returns its exit code.
pub fn run_as_admin(args: &str) -> Result<u32, String> {
    use windows::Win32::Foundation::ERROR_CANCELLED;
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx};
    use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
    use windows::Win32::UI::Shell::{SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let (verb, file, args) = (wide("runas"), wide(&exe.to_string_lossy()), wide(args));
    let mut run = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(args.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        ShellExecuteExW(&mut run).map_err(|e| {
            if e.code() == ERROR_CANCELLED.to_hresult() {
                "Windows was not given permission, so nothing was changed.".to_owned()
            } else {
                e.message()
            }
        })?;
        let process = Handle(run.hProcess);
        WaitForSingleObject(process.0, INFINITE);
        let mut code = 0;
        GetExitCodeProcess(process.0, &mut code).map_err(|e| e.message())?;
        Ok(code)
    }
}

fn shell_execute(verb: &str, file: &str, args: &str) -> Result<(), String> {
    let (verb, file, args) = (wide(verb), wide(file), wide(args));
    let code = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR(args.as_ptr()),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    // ShellExecute reports success as any value above 32.
    if code.0 as usize > 32 {
        Ok(())
    } else {
        Err(format!("Windows refused to open it (code {})", code.0 as usize))
    }
}

pub struct Handle(pub HANDLE);

impl Handle {
    pub fn open(path: &str, access: u32) -> windows::core::Result<Self> {
        let path = wide(path);
        unsafe {
            CreateFileW(
                PCWSTR(path.as_ptr()),
                access,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                None,
            )
            .map(Handle)
        }
    }

    /// Sends a control code. Returns the number of bytes written to `output`.
    pub fn ioctl(&self, code: u32, input: &[u8], output: &mut [u8]) -> windows::core::Result<u32> {
        let mut returned = 0u32;
        unsafe {
            DeviceIoControl(
                self.0,
                code,
                (!input.is_empty()).then_some(input.as_ptr().cast()),
                input.len() as u32,
                (!output.is_empty()).then_some(output.as_mut_ptr().cast()),
                output.len() as u32,
                Some(&mut returned),
                None,
            )?;
        }
        Ok(returned)
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

// --- Registry (always HKLM, always the 64-bit view) ---

pub fn reg_string(path: &str, name: &str) -> Option<String> {
    let (path, name) = (wide(path), wide(name));
    let mut buf = [0u16; 1024];
    let mut size = size_of_val(&buf) as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(path.as_ptr()),
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_SZ | RRF_SUBKEY_WOW6464KEY,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    let text = status.is_ok().then(|| from_wide(&buf))?;
    (!text.is_empty()).then_some(text)
}

pub fn reg_u64(path: &str, name: &str) -> Option<u64> {
    let (path, name) = (wide(path), wide(name));
    let mut value = 0u64;
    let mut size = 8u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(path.as_ptr()),
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_DWORD | RRF_RT_REG_QWORD | RRF_SUBKEY_WOW6464KEY,
            None,
            Some((&raw mut value).cast()),
            Some(&mut size),
        )
    };
    status.is_ok().then_some(value)
}

pub fn reg_subkeys(path: &str) -> Vec<String> {
    let path = wide(path);
    let mut key = HKEY::default();
    let mut names = Vec::new();
    unsafe {
        let access = KEY_READ | KEY_WOW64_64KEY;
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, PCWSTR(path.as_ptr()), None, access, &mut key).is_err()
        {
            return names;
        }
        for index in 0.. {
            let mut buf = [0u16; 256];
            let mut len = buf.len() as u32;
            let name = Some(PWSTR(buf.as_mut_ptr()));
            if RegEnumKeyExW(key, index, name, &mut len, None, None, None, None).is_err() {
                break;
            }
            names.push(String::from_utf16_lossy(&buf[..len as usize]));
        }
        let _ = RegCloseKey(key);
    }
    names
}

// --- Looks, as the user set them in Windows ---

fn user_value(path: &str, name: &str, buf: &mut [u8]) -> bool {
    let (path, name) = (wide(path), wide(name));
    let mut size = buf.len() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(path.as_ptr()),
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_DWORD | RRF_RT_REG_BINARY,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    status.is_ok() && size as usize == buf.len()
}

pub fn prefers_dark() -> bool {
    const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
    let mut light = [0xFFu8; 4];
    user_value(KEY, "AppsUseLightTheme", &mut light) && light == [0; 4]
}

/// Turns the dark colours of Windows on or off, as its own Settings do.
pub fn set_dark(on: bool) {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::System::Registry::{REG_DWORD, RegSetKeyValueW};
    use windows::Win32::UI::WindowsAndMessaging::{HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE};
    let key = wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let light = !on as u32;
    for name in ["AppsUseLightTheme", "SystemUsesLightTheme"] {
        let _ = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, PCWSTR(key.as_ptr()), PCWSTR(wide(name).as_ptr()), REG_DWORD.0, Some((&raw const light).cast()), 4) };
    }
    let what = wide("ImmersiveColorSet");
    let _ = unsafe { SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(what.as_ptr() as isize), SMTO_ABORTIFHUNG, 200, None) };
}

/// Windows' accent colour in eight shades, from light to dark.
pub fn accent_shades() -> Option<[[u8; 3]; 8]> {
    const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent";
    let mut raw = [0u8; 32];
    user_value(KEY, "AccentPalette", &mut raw)
        .then(|| std::array::from_fn(|i| [raw[i * 4], raw[i * 4 + 1], raw[i * 4 + 2]]))
}

// --- Memory, power ---

/// (total, currently free) physical memory in bytes.
pub fn memory() -> (u64, u64) {
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    match unsafe { GlobalMemoryStatusEx(&mut status) } {
        Ok(()) => (status.ullTotalPhys, status.ullAvailPhys),
        Err(_) => (0, 0),
    }
}

/// What the firmware says this machine is. Stays true when the battery is dead or missing.
pub fn is_portable() -> bool {
    let role = unsafe { PowerDeterminePlatformRole() };
    role == PlatformRoleMobile || role == PlatformRoleSlate
}

/// `Some(true)` on the charger, `Some(false)` on battery.
pub fn on_charger() -> Option<bool> {
    let mut status = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut status).ok()? };
    match status.ACLineStatus {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

/// Stops the laptop from sleeping, and with `screen` also from dimming, until it is called again.
/// Must be called from a thread that lives as long as the app.
pub fn keep_awake(system: bool, screen: bool) {
    let mut wanted = ES_CONTINUOUS;
    if system || screen {
        wanted |= ES_SYSTEM_REQUIRED;
    }
    if screen {
        wanted |= ES_DISPLAY_REQUIRED;
    }
    unsafe {
        SetThreadExecutionState(wanted);
    }
}

/// Puts the computer to sleep, or shuts it down. Programs may still ask the user to save.
pub fn rest_computer(shut_down: bool) {
    if shut_down {
        let _ = std::process::Command::new("shutdown.exe").args(["/s", "/t", "0"]).spawn();
    } else {
        // This only comes back once the computer has woken up.
        std::thread::spawn(|| unsafe { windows::Win32::System::Power::SetSuspendState(false, false, false) });
    }
}

/// The user lets Windows move things. Off under Settings, Accessibility, Visual effects.
pub fn animations() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW};
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let mut on = windows::core::BOOL(1);
        let asked = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&raw mut on).cast()), Default::default()) };
        asked.is_err() || on.as_bool()
    })
}

/// Looks up a function in a system DLL at run time.
///
/// Used for DLLs that some Windows editions do not ship, which would otherwise stop the
/// exe from starting. Only System32 is searched, so a DLL planted beside the exe is ignored.
///
/// # Safety
/// `T` must be a function pointer type matching the real signature.
pub unsafe fn system_fn<T: Copy>(dll: &str, name: &str) -> Option<T> {
    const { assert!(size_of::<T>() == size_of::<usize>()) };
    let dll = wide(dll);
    let name = std::ffi::CString::new(name).ok()?;
    unsafe {
        let module =
            LoadLibraryExW(PCWSTR(dll.as_ptr()), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        let address = GetProcAddress(module, PCSTR(name.as_ptr().cast()))?;
        Some(std::mem::transmute_copy(&address))
    }
}

/// Why Windows refused something, in the words of Windows.
pub fn why(e: &std::io::Error) -> String {
    let told = e.raw_os_error().map(|code| windows::core::Error::from_hresult(windows::core::HRESULT::from_win32(code as u32)).message());
    told.unwrap_or_else(|| e.to_string()).trim().trim_end_matches('.').to_owned()
}

/// For failures that happen before there is a window to show them in.
pub fn show_error(text: &str) {
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
    let (text, title) = (wide(text), wide("Power Explorer"));
    unsafe {
        MessageBoxW(None, PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), MB_OK | MB_ICONERROR);
    }
}

/// What a file dialog offers: a name and the patterns it shows, like ("Video", "*.mp4;*.mkv").
pub type Filter<'a> = (&'a str, String);

/// Windows' own Open dialog. Several files when `many`. Empty when cancelled.
pub fn open_files(title: &str, filters: &[Filter], many: bool) -> Vec<String> {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
    use windows::Win32::UI::Shell::{FOS_ALLOWMULTISELECT, FOS_FILEMUSTEXIST, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH};
    unsafe {
        let Ok(dialog) = CoCreateInstance::<_, IFileOpenDialog>(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) else {
            return Vec::new();
        };
        let _ = dialog.SetTitle(&windows::core::HSTRING::from(crate::i18n::tr(title)));
        set_filters(&dialog, filters);
        if let Ok(options) = dialog.GetOptions() {
            let extra = if many { FOS_ALLOWMULTISELECT } else { Default::default() };
            let _ = dialog.SetOptions(options | FOS_FILEMUSTEXIST | extra);
        }
        if dialog.Show(owner()).is_err() {
            return Vec::new();
        }
        let Ok(items) = dialog.GetResults() else { return Vec::new() };
        let count = items.GetCount().unwrap_or(0);
        (0..count)
            .filter_map(|i| items.GetItemAt(i).ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok())
            .filter_map(|name| {
                let path = name.to_string().ok();
                windows::Win32::System::Com::CoTaskMemFree(Some(name.0 as *const _));
                path
            })
            .collect()
    }
}

/// Windows' own dialog for choosing a folder.
/// Does something that needs the windows of the shell, in a thread of its own.
pub fn with_shell<T>(work: impl FnOnce() -> T) -> T {
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
    let ready = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
    let result = work();
    if ready {
        unsafe { CoUninitialize() };
    }
    result
}

pub fn pick_folder(title: &str) -> Option<String> {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
    use windows::Win32::UI::Shell::{FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH};
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let _ = dialog.SetTitle(&windows::core::HSTRING::from(crate::i18n::tr(title)));
        let options = dialog.GetOptions().ok()?;
        dialog.SetOptions(options | FOS_PICKFOLDERS).ok()?;
        dialog.Show(owner()).ok()?;
        let name = dialog.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = name.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(name.0 as *const _));
        path
    }
}

/// Windows' own Save dialog, starting with `name`.
pub fn save_file(title: &str, name: &str, filters: &[Filter], extension: &str) -> Option<String> {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
    use windows::Win32::UI::Shell::{FOS_OVERWRITEPROMPT, FileSaveDialog, IFileSaveDialog, SIGDN_FILESYSPATH};
    unsafe {
        let dialog: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let _ = dialog.SetTitle(&windows::core::HSTRING::from(crate::i18n::tr(title)));
        set_filters(&dialog, filters);
        let _ = dialog.SetFileName(&windows::core::HSTRING::from(name));
        let _ = dialog.SetDefaultExtension(&windows::core::HSTRING::from(extension));
        if let Ok(options) = dialog.GetOptions() {
            let _ = dialog.SetOptions(options | FOS_OVERWRITEPROMPT);
        }
        dialog.Show(owner()).ok()?;
        let name = dialog.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = name.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(name.0 as *const _));
        path
    }
}

unsafe fn set_filters(dialog: &windows::Win32::UI::Shell::IFileDialog, filters: &[Filter]) {
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    if filters.is_empty() {
        return;
    }
    let texts: Vec<(Vec<u16>, Vec<u16>)> = filters.iter().map(|(n, p)| (wide(&crate::i18n::tr(n)), wide(p))).collect();
    let specs: Vec<COMDLG_FILTERSPEC> =
        texts.iter().map(|(n, p)| COMDLG_FILTERSPEC { pszName: PCWSTR(n.as_ptr()), pszSpec: PCWSTR(p.as_ptr()) }).collect();
    unsafe {
        let _ = dialog.SetFileTypes(&specs);
    }
}

/// The program's window, so that a dialog stays in front of it.
pub fn owner() -> Option<windows::Win32::Foundation::HWND> {
    let window = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
    (!window.is_invalid()).then_some(window)
}

/// The user's Pictures folder.
pub fn pictures() -> Option<std::path::PathBuf> {
    known_folder(&windows::Win32::UI::Shell::FOLDERID_Pictures)
}

/// One of the folders of Windows or the user, wherever Windows keeps it.
pub fn known_folder(id: &windows::core::GUID) -> Option<std::path::PathBuf> {
    use windows::Win32::UI::Shell::{KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    unsafe {
        let path = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let text = path.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(path.0 as *const _));
        text.map(Into::into)
    }
}

/// Bytes free for this user on the drive of a folder that exists.
pub fn free_space(folder: &std::path::Path) -> Option<u64> {
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let name = wide(&folder.to_string_lossy());
    let mut free = 0;
    unsafe { GetDiskFreeSpaceExW(PCWSTR(name.as_ptr()), Some(&mut free), None, None) }.ok()?;
    Some(free)
}

/// Lets a file have holes, so that writing far into it does not first fill all before with zeros.
pub fn make_sparse(file: &std::fs::File) -> windows::core::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::System::Ioctl::FSCTL_SET_SPARSE;
    let handle = windows::Win32::Foundation::HANDLE(file.as_raw_handle());
    unsafe { DeviceIoControl(handle, FSCTL_SET_SPARSE, None, 0, None, 0, None, None) }
}

/// Moves a file, also to another drive. What is there already stays, and then it fails.
pub fn move_file(from: &std::path::Path, to: &std::path::Path) -> Result<(), String> {
    use windows::Win32::Storage::FileSystem::{MOVEFILE_COPY_ALLOWED, MOVEFILE_WRITE_THROUGH, MoveFileExW};
    let (from, to) = (wide(&from.to_string_lossy()), wide(&to.to_string_lossy()));
    let done = unsafe { MoveFileExW(PCWSTR(from.as_ptr()), PCWSTR(to.as_ptr()), MOVEFILE_COPY_ALLOWED | MOVEFILE_WRITE_THROUGH) };
    done.map_err(|e| e.message())
}

/// Marks a file as one from the internet, as browsers do, so that Windows checks it before it runs.
pub fn mark_from_web(file: &std::path::Path) {
    let mut name = file.to_owned().into_os_string();
    name.push(":Zone.Identifier");
    let _ = std::fs::write(name, "[ZoneTransfer]\r\nZoneId=3\r\n");
}

/// Locks a secret so that only this user of Windows can open it, as text.
pub fn seal(secret: &[u8]) -> Option<String> {
    let sealed = guarded(secret, true)?;
    Some(sealed.iter().map(|b| format!("{b:02x}")).collect())
}

pub fn unseal(sealed: &str) -> Option<Vec<u8>> {
    let bytes: Option<Vec<u8>> = sealed.as_bytes().chunks(2).map(|c| u8::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok()).collect();
    guarded(&bytes.filter(|b| !b.is_empty())?, false)
}

fn guarded(bytes: &[u8], seal: bool) -> Option<Vec<u8>> {
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Cryptography::{CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData};
    let from = CRYPT_INTEGER_BLOB { cbData: bytes.len() as u32, pbData: bytes.as_ptr() as *mut u8 };
    let mut to = CRYPT_INTEGER_BLOB::default();
    unsafe {
        if seal {
            CryptProtectData(&from, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut to).ok()?;
        } else {
            CryptUnprotectData(&from, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut to).ok()?;
        }
        let out = std::slice::from_raw_parts(to.pbData, to.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(to.pbData as _)));
        Some(out)
    }
}

/// "2026-12-23 14:05" on this computer's clock, from the seconds since 1970.
pub fn local_time(seconds: u64) -> String {
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    let ticks = (seconds + 11_644_473_600).saturating_mul(10_000_000);
    let file = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut world, mut t) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        let _ = FileTimeToSystemTime(&file, &mut world);
        let _ = SystemTimeToTzSpecificLocalTime(None, &world, &mut t);
    }
    format!("{:04}-{:02}-{:02} {:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute)
}

/// A text of this user in the registry, below "Software".
pub fn own_string(path: &str, name: &str) -> Option<String> {
    let (path, name) = (wide(&format!(r"Software\{path}")), wide(name));
    let mut text = [0u16; 1024];
    let mut size = size_of_val(&text) as u32;
    let into = Some(text.as_mut_ptr().cast());
    unsafe { RegGetValueW(HKEY_CURRENT_USER, PCWSTR(path.as_ptr()), PCWSTR(name.as_ptr()), RRF_RT_REG_SZ, None, into, Some(&mut size)) }.ok().ok()?;
    Some(from_wide(&text))
}

/// A number of this user in the registry, below "Software".
pub fn own_number(path: &str, name: &str) -> Option<u32> {
    let (path, name) = (wide(&format!(r"Software\{path}")), wide(name));
    let (mut number, mut size) = (0u32, 4u32);
    let into = Some((&raw mut number).cast());
    unsafe { RegGetValueW(HKEY_CURRENT_USER, PCWSTR(path.as_ptr()), PCWSTR(name.as_ptr()), RRF_RT_REG_DWORD, None, into, Some(&mut size)) }.ok().ok()?;
    Some(number)
}

/// Writes one, or takes it away.
pub fn set_own_string(path: &str, name: &str, value: Option<&str>) -> bool {
    use windows::Win32::System::Registry::{REG_SZ, RegDeleteKeyValueW, RegSetKeyValueW};
    let (path, name) = (wide(&format!(r"Software\{path}")), wide(name));
    let (path, name) = (PCWSTR(path.as_ptr()), PCWSTR(name.as_ptr()));
    unsafe {
        match value.map(wide) {
            Some(text) => RegSetKeyValueW(HKEY_CURRENT_USER, path, name, REG_SZ.0, Some(text.as_ptr().cast()), (text.len() * 2) as u32).is_ok(),
            None => RegDeleteKeyValueW(HKEY_CURRENT_USER, path, name).is_ok(),
        }
    }
}

/// What this program starts does not get the pipes it was given itself. It would hold them open, and
/// who waits at the other end would wait for ever.
pub fn keep_own_pipes() {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::{HANDLE, HANDLE_FLAG_INHERIT, HANDLE_FLAGS, SetHandleInformation};
    for pipe in [std::io::stdin().as_raw_handle(), std::io::stdout().as_raw_handle(), std::io::stderr().as_raw_handle()] {
        if !pipe.is_null() {
            let _ = unsafe { SetHandleInformation(HANDLE(pipe), HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0)) };
        }
    }
}

/// Takes away a key of this user below "Software", with all in it.
pub fn drop_own_key(path: &str) {
    use windows::Win32::System::Registry::RegDeleteTreeW;
    let path = wide(&format!(r"Software\{path}"));
    let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(path.as_ptr())) };
}

/// Takes away a key of this user below "Software", but only when nothing is in it.
pub fn drop_empty_own_key(path: &str) {
    use windows::Win32::System::Registry::RegDeleteKeyW;
    if has_own_key(path) {
        let mut values = 0;
        let whole = wide(&format!(r"Software\{path}"));
        let mut key = HKEY::default();
        unsafe {
            use windows::Win32::System::Registry::RegQueryInfoKeyW;
            if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(whole.as_ptr()), None, KEY_READ, &mut key).is_ok() {
                let known = RegQueryInfoKeyW(key, None, None, None, None, None, None, Some(&mut values), None, None, None, None);
                let _ = RegCloseKey(key);
                // Windows itself refuses one with keys below it.
                if known.is_ok() && values == 0 {
                    let _ = RegDeleteKeyW(HKEY_CURRENT_USER, PCWSTR(whole.as_ptr()));
                }
            }
        }
    }
}

/// The names of all texts in a key of this user below "Software".
pub fn own_names(path: &str) -> Vec<String> {
    use windows::Win32::System::Registry::RegEnumValueW;
    let whole = wide(&format!(r"Software\{path}"));
    let (mut key, mut all) = (HKEY::default(), Vec::new());
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(whole.as_ptr()), None, KEY_READ, &mut key).is_err() {
            return all;
        }
        loop {
            let (mut name, mut long) = ([0u16; 1024], 1024);
            if RegEnumValueW(key, all.len() as u32, Some(PWSTR(name.as_mut_ptr())), &mut long, None, None, None, None).is_err() {
                break;
            }
            all.push(String::from_utf16_lossy(&name[..long as usize]));
        }
        let _ = RegCloseKey(key);
    }
    all
}

pub fn has_own_key(path: &str) -> bool {
    let whole = wide(&format!(r"Software\{path}"));
    let mut key = HKEY::default();
    unsafe {
        let there = RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(whole.as_ptr()), None, KEY_READ, &mut key).is_ok();
        if there {
            let _ = RegCloseKey(key);
        }
        there
    }
}

/// The menus of Windows in the colours of the program. Windows has this only for itself, by number, so
/// they stay light when it is not there.
pub fn dark_menus(dark: bool) {
    unsafe {
        let Ok(library) = LoadLibraryExW(windows::core::w!("uxtheme.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) else { return };
        let by_number = |n: usize| GetProcAddress(library, PCSTR(n as *const u8));
        if let (Some(set), Some(renew)) = (by_number(135), by_number(136)) {
            let set: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(set);
            let renew: unsafe extern "system" fn() = std::mem::transmute(renew);
            // Always dark, or always light.
            set(if dark { 2 } else { 3 });
            renew();
        }
    }
}

/// The file of a running program.
pub fn program_of(id: u32) -> Option<String> {
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
    let (mut name, mut length) = ([0u16; 1024], 1024);
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id).ok()?;
        let named = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(name.as_mut_ptr()), &mut length);
        let _ = CloseHandle(process);
        named.ok()?;
    }
    Some(String::from_utf16_lossy(&name[..length as usize]))
}

/// Asks the windows of a program to close, as its own button does, and waits until it has ended or
/// five seconds have gone by. It ends too when it would go on near the clock.
pub fn close_program(exe: &std::path::Path) {
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, WaitForSingleObject};
    use windows::Win32::System::Threading::{PROCESS_NAME_WIN32, QueryFullProcessImageNameW};
    use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE};
    unsafe extern "system" fn note(window: HWND, list: LPARAM) -> windows::core::BOOL {
        unsafe { (*(list.0 as *mut Vec<HWND>)).push(window) };
        true.into()
    }
    let mut windows: Vec<HWND> = Vec::new();
    let _ = unsafe { EnumWindows(Some(note), LPARAM(&raw mut windows as isize)) };
    let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let mut closing = Vec::new();
    for window in windows {
        unsafe {
            let mut id = 0;
            GetWindowThreadProcessId(window, Some(&mut id));
            if id == std::process::id() {
                continue;
            }
            let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, false, id) else { continue };
            let (mut name, mut length) = ([0u16; 1024], 1024);
            let named = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(name.as_mut_ptr()), &mut length).is_ok();
            let same = named && String::from_utf16_lossy(&name[..length as usize]).eq_ignore_ascii_case(&exe.to_string_lossy());
            if !same {
                let _ = CloseHandle(process);
                continue;
            }
            let _ = PostMessageW(Some(window), crate::tray::quit_message(), WPARAM(0), LPARAM(0));
            if IsWindowVisible(window).as_bool() {
                // An older version knows only this.
                let _ = PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            closing.push(process);
        }
    }
    for process in closing {
        let left = until.saturating_duration_since(std::time::Instant::now()).as_millis() as u32;
        unsafe {
            WaitForSingleObject(process, left);
            let _ = CloseHandle(process);
        }
    }
}

/// CF_UNICODETEXT
const TEXT: u32 = 13;

/// Closes the clipboard when it goes.
struct Clipboard;

impl Clipboard {
    /// Another program may have it open for a moment.
    fn open() -> Option<Self> {
        use windows::Win32::System::DataExchange::OpenClipboard;
        (0..10).find_map(|n| {
            if n > 0 {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            unsafe { OpenClipboard(None) }.ok().map(|()| Self)
        })
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        let _ = unsafe { windows::Win32::System::DataExchange::CloseClipboard() };
    }
}

/// A file as Windows has it in memory, shared with other programs that read it. It stays until the program ends.
pub fn map_file(path: &std::path::Path) -> Option<&'static [u8]> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::System::Memory::{CreateFileMappingW, FILE_MAP_READ, MapViewOfFile, PAGE_READONLY};
    let file = std::fs::File::open(path).ok()?;
    let size = file.metadata().ok()?.len() as usize;
    unsafe {
        let map = CreateFileMappingW(windows::Win32::Foundation::HANDLE(file.as_raw_handle()), None, PAGE_READONLY, 0, 0, None).ok()?;
        let view = MapViewOfFile(map, FILE_MAP_READ, 0, 0, 0);
        let _ = windows::Win32::Foundation::CloseHandle(map);
        (!view.Value.is_null()).then(|| std::slice::from_raw_parts(view.Value as *const u8, size))
    }
}

/// The text that was copied, in any program.
pub fn copied_text() -> Option<String> {
    use windows::Win32::Foundation::HGLOBAL;
    use windows::Win32::System::DataExchange::GetClipboardData;
    use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    let _open = Clipboard::open()?;
    unsafe {
        let data = HGLOBAL(GetClipboardData(TEXT).ok()?.0);
        let start = GlobalLock(data) as *const u16;
        if start.is_null() {
            return None;
        }
        let all = std::slice::from_raw_parts(start, GlobalSize(data) / 2);
        let end = all.iter().position(|&c| c == 0).unwrap_or(all.len());
        let text = String::from_utf16_lossy(&all[..end]);
        let _ = GlobalUnlock(data);
        Some(text)
    }
}

/// Makes a text what is pasted next, in any program.
/// What another program has copied. What this one copies is no news to it.
pub fn copied_by_others() -> Option<String> {
    let mut owner = 0;
    unsafe {
        let window = windows::Win32::System::DataExchange::GetClipboardOwner().unwrap_or_default();
        windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(window, Some(&mut owner));
    }
    copied_text().filter(|_| owner != std::process::id())
}

pub fn copy_text(text: &str) -> Option<()> {
    use windows::Win32::System::DataExchange::{EmptyClipboard, SetClipboardData};
    use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
    let text = wide(text);
    let _open = Clipboard::open()?;
    unsafe {
        EmptyClipboard().ok()?;
        let data = GlobalAlloc(GMEM_MOVEABLE, text.len() * 2).ok()?;
        let start = GlobalLock(data) as *mut u16;
        if start.is_null() {
            return None;
        }
        std::ptr::copy_nonoverlapping(text.as_ptr(), start, text.len());
        let _ = GlobalUnlock(data);
        // From here on it belongs to Windows.
        SetClipboardData(TEXT, Some(HANDLE(data.0))).ok()?;
    }
    Some(())
}

/// Makes a picture what is pasted next: its points for programs that draw, on white where nothing is, and its file
/// for those that take files.
pub fn copy_picture(image: &eframe::egui::ColorImage, file: &std::path::Path) -> Option<()> {
    use windows::Win32::Graphics::Gdi::{BI_RGB, BITMAPINFOHEADER};
    use windows::Win32::System::DataExchange::{EmptyClipboard, SetClipboardData};
    use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
    use windows::Win32::UI::Shell::DROPFILES;
    const HEAD: usize = size_of::<BITMAPINFOHEADER>();
    const FRONT: usize = size_of::<DROPFILES>();
    const DIB: u32 = 8;
    const FILES: u32 = 15;
    let [w, h] = image.resolution();
    let head = BITMAPINFOHEADER { biSize: HEAD as u32, biWidth: w as i32, biHeight: h as i32, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() };
    let mut names = wide(&file.to_string_lossy());
    names.push(0);
    let front = DROPFILES { pFiles: FRONT as u32, fWide: true.into(), ..Default::default() };
    unsafe {
        let given = |format: u32, long: usize, fill: &dyn Fn(*mut u8)| -> Option<()> {
            let data = GlobalAlloc(GMEM_MOVEABLE, long).ok()?;
            let start = GlobalLock(data) as *mut u8;
            if start.is_null() {
                return None;
            }
            fill(start);
            let _ = GlobalUnlock(data);
            // From here on it belongs to Windows.
            SetClipboardData(format, Some(HANDLE(data.0))).ok().map(|_| ())
        };
        let _open = Clipboard::open()?;
        EmptyClipboard().ok()?;
        given(DIB, HEAD + w * h * 4, &|to| {
            std::ptr::copy_nonoverlapping((&raw const head).cast(), to, HEAD);
            // The last row comes first.
            let points = std::slice::from_raw_parts_mut(to.add(HEAD), w * h * 4);
            for (row, out) in points.chunks_exact_mut(w * 4).enumerate() {
                for (p, out) in image.pixels()[(h - 1 - row) * w..][..w].iter().zip(out.chunks_exact_mut(4)) {
                    let ground = 255 - p.a();
                    out.copy_from_slice(&[p.b().saturating_add(ground), p.g().saturating_add(ground), p.r().saturating_add(ground), 255]);
                }
            }
        })?;
        given(FILES, FRONT + names.len() * 2, &|to| {
            std::ptr::copy_nonoverlapping((&raw const front).cast(), to, FRONT);
            std::ptr::copy_nonoverlapping(names.as_ptr().cast(), to.add(FRONT), names.len() * 2);
        })
    }
}

/// The window of Windows with the programs for a file.
pub fn open_with(file: &std::path::Path) -> Result<(), String> {
    use windows::Win32::UI::Shell::{OAIF_ALLOW_REGISTRATION, OAIF_EXEC, OPENASINFO, SHOpenWithDialog};
    let name = wide(&file.to_string_lossy());
    let about = OPENASINFO { pcszFile: PCWSTR(name.as_ptr()), pcszClass: PCWSTR::null(), oaifInFlags: OAIF_EXEC | OAIF_ALLOW_REGISTRATION };
    const CANCELLED: i32 = 0x8007_04C7_u32 as i32;
    with_shell(|| match unsafe { SHOpenWithDialog(owner(), &about) } {
        Err(e) if e.code().0 != CANCELLED => Err(e.message()),
        _ => Ok(()),
    })
}

#[cfg(test)]
mod tests {
    /// `TOOLBOX_EXE` is a copy of the program. It is opened as a picture tour and closed half way.
    #[test]
    #[ignore = "opens a window"]
    fn closes_a_program() {
        let exe = std::path::absolute(std::env::var("TOOLBOX_EXE").unwrap()).unwrap();
        let folder = exe.with_file_name("tour");
        std::fs::create_dir_all(&folder).unwrap();
        let mut open = std::process::Command::new(&exe).arg("--tour").arg(&folder).args(["apps", "quick"]).spawn().unwrap();
        std::thread::sleep(std::time::Duration::from_secs(4));
        assert!(open.try_wait().unwrap().is_none());
        super::close_program(&exe.with_file_name("another.exe"));
        assert!(open.try_wait().unwrap().is_none());
        let begun = std::time::Instant::now();
        super::close_program(&exe);
        assert!(open.try_wait().unwrap().is_some_and(|s| s.success()), "still open");
        println!("closed after {:?}", begun.elapsed());
    }

    /// On a clipboard of its own, since the user's may hold something. The whole process moves there,
    /// so it runs alone.
    #[test]
    #[ignore = "moves the process to another window station"]
    fn copies_and_pastes() {
        use windows::Win32::System::StationsAndDesktops::{CreateWindowStationW, SetProcessWindowStation};
        const ALL: u32 = 0x37F;
        unsafe {
            let own = CreateWindowStationW(windows::core::PCWSTR::null(), 0, ALL, None).unwrap();
            SetProcessWindowStation(own).unwrap();
        }
        assert_eq!(super::copied_text(), None);
        for text in ["magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=A+film", "یک فیلم 🎬\r\nhttps://a.example/", ""] {
            super::copy_text(text).unwrap();
            assert_eq!(super::copied_text().as_deref(), Some(text));
        }
    }
}
