//! The part of the program that runs in the background as a Windows service, from the start of
//! the computer, whoever is signed in. Its one job is to keep the names of files for the search,
//! see [`crate::search::keeper`], and it waits until someone turns that on.
//!
//! The windows talk to it through a named pipe, one line of JSON each way. The service runs as
//! Windows itself, because nobody else may read the table of files of a drive, but gives up every
//! special right that it does not need. The pipe takes only users of this computer, and nothing is
//! done for one of them that this user could not do alone.

use crate::media::memory::now;
use crate::search::keeper::{self, Caller, Keeper};
use crate::search::{Found, State as Search};
use crate::win::wide;
use serde::{Deserialize, Serialize};
use std::ffi::c_void;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo, SDDL_REVISION_1, SE_KERNEL_OBJECT};
use windows::Win32::Security::{IsWellKnownSid, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES, WinBuiltinAdministratorsSid, WinLocalSystemSid};
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, FILE_FLAGS_AND_ATTRIBUTES, PIPE_ACCESS_DUPLEX, ReadFile, SECURITY_IDENTIFICATION, WriteFile,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::*;
use windows::Win32::System::Services::*;
use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects, WaitForSingleObject};
use windows::core::{Error, Owned, PCWSTR, PWSTR, Result, w};

const NAME: PCWSTR = w!("WindowsToolbox");
const PIPE: &str = r"\\.\pipe\WindowsToolbox";
/// The longest question, and the longest answer.
const MOST: usize = 4096;
const MOST_BACK: usize = 60 << 10;
/// So many are answered at the same time.
const LINES: usize = 4;
/// A client gets this long for each step, so that one that hangs does not keep others out.
const PATIENCE: u32 = 1000;
/// Read and write, without the right to open the pipe as its server.
const CLIENT: u32 = 0x0012_019B;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Status {
    pub version: String,
    /// When it started, in seconds since 1970.
    pub since: u64,
    #[serde(default)]
    pub search: Search,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "ask", rename_all = "lowercase")]
enum Question {
    Status,
    /// Someone is about to search.
    Wake,
    /// The names that have these words.
    Find { words: String, most: usize },
    /// Keep the names of all drives from now on, or forget them.
    Search { on: bool },
}

/// What the settings page shows.
#[derive(Debug, Clone, PartialEq)]
pub enum State {
    Running(Status),
    Stopped,
    Missing,
}

/// Takes up to a few seconds when the service hangs, so not for the thread of the window.
pub fn state() -> State {
    if let Some(status) = ask(PIPE, &Question::Status) {
        return State::Running(status);
    }
    match open(SERVICE_QUERY_STATUS) {
        Ok(_) => State::Stopped,
        Err(_) => State::Missing,
    }
}

/// The names that have these words, the best first. `None` when the service does not answer.
pub fn find(words: &str, most: usize) -> Option<Found> {
    // A question has its limit, and nobody types that much.
    let words = words.chars().take(300).collect();
    ask(PIPE, &Question::Find { words, most })
}

/// Tells the service that questions are about to come, so that it looks at what changed.
pub fn wake() {
    let _: Option<Status> = ask(PIPE, &Question::Wake);
}

/// Turns the keeping of names on or off, for everyone at this computer.
pub fn set_search(on: bool) -> Option<Search> {
    ask::<Status>(PIPE, &Question::Search { on }).map(|s| s.search)
}

fn ask<T: serde::de::DeserializeOwned>(pipe: &str, question: &Question) -> Option<T> {
    use std::os::windows::fs::OpenOptionsExt;
    let mut options = std::fs::OpenOptions::new();
    // The server may see who asks, but not act as them.
    options.access_mode(CLIENT).security_qos_flags(SECURITY_IDENTIFICATION.0);
    for _ in 0..20 {
        match options.open(pipe) {
            Ok(mut open) => {
                // Another program could have taken the name before the service came. It would read
                // what is typed, and send back files of its choice.
                if pipe == PIPE && !is_from_windows(&open) {
                    return None;
                }
                open.write_all(serde_json::to_string(question).ok()?.as_bytes()).ok()?;
                let mut answer = vec![0; MOST_BACK];
                let n = open.read(&mut answer).ok()?;
                return serde_json::from_slice(&answer[..n]).ok();
            }
            // Someone else is being answered.
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY.0 as i32) => std::thread::sleep(Duration::from_millis(25)),
            Err(_) => return None,
        }
    }
    None
}

/// Whether the pipe belongs to Windows or to administrators. No user can give away what they made.
fn is_from_windows(pipe: &std::fs::File) -> bool {
    use std::os::windows::io::AsRawHandle;
    let (mut owner, mut all) = (PSID::default(), PSECURITY_DESCRIPTOR::default());
    unsafe {
        let asked = GetSecurityInfo(HANDLE(pipe.as_raw_handle()), SE_KERNEL_OBJECT, OWNER_SECURITY_INFORMATION, Some(&mut owner), None, None, None, Some(&mut all));
        let good = asked.is_ok() && [WinLocalSystemSid, WinBuiltinAdministratorsSid].into_iter().any(|who| IsWellKnownSid(owner, who).as_bool());
        LocalFree(Some(HLOCAL(all.0)));
        good
    }
}

// --- The service itself ---

/// Set once, when the service is told to stop.
struct Event(Owned<HANDLE>);

// An event may be used from any thread.
unsafe impl Send for Event {}
unsafe impl Sync for Event {}

impl Event {
    fn new() -> Result<Self> {
        unsafe { Ok(Self(Owned::new(CreateEventW(None, true, false, None)?))) }
    }

    fn set(&self) {
        let _ = unsafe { SetEvent(*self.0) };
    }

    /// Waits this long, or until it is set. True when it is.
    fn wait(&self, limit: Duration) -> bool {
        unsafe { WaitForSingleObject(*self.0, limit.as_millis().min(INFINITE as u128 - 1) as u32) == WAIT_OBJECT_0 }
    }
}

static STOP: OnceLock<Event> = OnceLock::new();

/// `--service`: only Windows can start this, through its list of services.
pub fn run() -> Result<()> {
    let mut name = unsafe { NAME.as_wide().to_vec() };
    name.push(0);
    let table = [
        SERVICE_TABLE_ENTRYW { lpServiceName: PWSTR(name.as_mut_ptr()), lpServiceProc: Some(main) },
        SERVICE_TABLE_ENTRYW::default(),
    ];
    unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) }
}

unsafe extern "system" fn main(_count: u32, _words: *mut PWSTR) {
    let Ok(event) = Event::new() else { return };
    let stop = STOP.get_or_init(|| event);
    let Ok(handle) = (unsafe { RegisterServiceCtrlHandlerExW(NAME, Some(control), None) }) else { return };
    let tell = |state, code: u32| {
        let status = SERVICE_STATUS {
            dwServiceType: SERVICE_WIN32_OWN_PROCESS,
            dwCurrentState: state,
            dwControlsAccepted: if state == SERVICE_RUNNING { SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN } else { 0 },
            dwWin32ExitCode: code,
            // Time to write the names down.
            dwWaitHint: if state == SERVICE_STOP_PENDING { 20_000 } else { 0 },
            ..Default::default()
        };
        let _ = unsafe { SetServiceStatus(handle, &status) };
    };
    tell(SERVICE_RUNNING, 0);
    let keeper = Keeper::new(names_beside(&std::env::current_exe().unwrap_or_default()));
    let ended = std::thread::scope(|s| {
        s.spawn(|| keeper.run(crate::files::volumes));
        let ended = serve(PIPE, stop, LINES, &keeper);
        tell(SERVICE_STOP_PENDING, 0);
        keeper.end();
        ended
    });
    tell(SERVICE_STOPPED, ended.err().and_then(|e| WIN32_ERROR::from_error(&e)).map_or(0, |e| e.0));
}

/// Where the names are saved: beside the program, where no user can put something in their place.
fn names_beside(exe: &Path) -> std::path::PathBuf {
    exe.with_file_name("Names")
}

/// Deletes the saved names of an installed program.
pub fn forget_names(exe: &Path) -> std::io::Result<()> {
    keeper::forget(&names_beside(exe))
}

unsafe extern "system" fn control(what: u32, _event: u32, _data: *mut c_void, _context: *mut c_void) -> u32 {
    match what {
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => {
            if let Some(stop) = STOP.get() {
                stop.set();
            }
            NO_ERROR.0
        }
        SERVICE_CONTROL_INTERROGATE => NO_ERROR.0,
        _ => ERROR_CALL_NOT_IMPLEMENTED.0,
    }
}

/// Answers clients until told to stop, up to `lines` at a time. Sleeps while there is none.
fn serve(name: &str, stop: &Event, lines: usize, keeper: &Keeper) -> Result<()> {
    let since = now();
    let name = wide(name);
    // Fails if another program already took the name. All after that are ours.
    let first = pipe(&name, lines, FILE_FLAG_FIRST_PIPE_INSTANCE)?;
    let mut pipes = vec![first];
    for _ in 1..lines {
        pipes.push(pipe(&name, lines, Default::default())?);
    }
    std::thread::scope(|s| {
        let all: Vec<_> = pipes
            .into_iter()
            .map(|pipe| {
                // A handle may be used from any thread.
                let pipe = pipe.0 as usize;
                s.spawn(move || {
                    let pipe = unsafe { Owned::new(HANDLE(pipe as _)) };
                    answer_on(*pipe, stop, since, keeper)
                })
            })
            .collect();
        all.into_iter().try_for_each(|t| t.join().unwrap_or(Ok(())))
    })
}

/// One line on which a client can be. It stays closed to everyone but users at this computer.
fn pipe(name: &[u16], lines: usize, first: FILE_FLAGS_AND_ATTRIBUTES) -> Result<HANDLE> {
    // Windows itself and administrators may do anything, users at this computer may ask.
    let rules = wide(&format!("D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;{CLIENT:#x};;;IU)"));
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(PCWSTR(rules.as_ptr()), SDDL_REVISION_1, &mut descriptor, None)?;
        let security = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: false.into(),
        };
        let pipe = CreateNamedPipeW(
            PCWSTR(name.as_ptr()),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED | first,
            PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            lines as u32,
            MOST_BACK as u32,
            MOST as u32,
            0,
            Some(&security),
        );
        let made = if pipe.is_invalid() { Err(Error::from_thread()) } else { Ok(pipe) };
        LocalFree(Some(HLOCAL(descriptor.0)));
        made
    }
}

fn answer_on(pipe: HANDLE, stop: &Event, since: u64, keeper: &Keeper) -> Result<()> {
    let ready = unsafe { Owned::new(CreateEventW(None, true, false, None)?) };
    while !stop.wait(Duration::ZERO) {
        let line = Line { pipe, ready: *ready, stop };
        let came = line.finish(INFINITE, |o| unsafe { ConnectNamedPipe(pipe, Some(o)) });
        if came.is_some() {
            line.talk(since, keeper);
        }
        let _ = unsafe { DisconnectNamedPipe(pipe) };
        // A fault that stays must not keep the processor busy.
        if came.is_none() && stop.wait(Duration::from_millis(200)) {
            break;
        }
    }
    Ok(())
}

/// The pipe while one client is on it.
struct Line<'a> {
    pipe: HANDLE,
    ready: HANDLE,
    stop: &'a Event,
}

impl Line<'_> {
    fn talk(&self, since: u64, keeper: &Keeper) {
        let mut question = [0; MOST];
        let read = self.finish(PATIENCE, |o| unsafe { ReadFile(self.pipe, Some(&mut question), None, Some(o)) });
        let Some(n) = read else { return };
        let answer = answer(&question[..n as usize], since, keeper, || Caller::on(self.pipe));
        if self.finish(PATIENCE, |o| unsafe { WriteFile(self.pipe, Some(answer.as_bytes()), None, Some(o)) }).is_some() {
            // Hanging up now would lose the answer, so wait for the client to do it.
            let mut rest = [0; 1];
            self.finish(PATIENCE, |o| unsafe { ReadFile(self.pipe, Some(&mut rest), None, Some(o)) });
        }
    }

    /// Starts something on the pipe and waits for it to end. `None` when it failed, took too long,
    /// or the service was told to stop. Otherwise how many bytes went over.
    fn finish(&self, limit: u32, start: impl FnOnce(*mut OVERLAPPED) -> Result<()>) -> Option<u32> {
        let mut state = OVERLAPPED { hEvent: self.ready, ..Default::default() };
        let state = &raw mut state;
        match start(state) {
            Err(e) if e.code() == ERROR_PIPE_CONNECTED.to_hresult() => return Some(0),
            Err(e) if e.code() != ERROR_IO_PENDING.to_hresult() => return None,
            _ => {}
        }
        unsafe {
            let first = WaitForMultipleObjects(&[*self.stop.0, self.ready], false, limit);
            let ended = first.0 == WAIT_OBJECT_0.0 + 1;
            if !ended {
                let _ = CancelIoEx(self.pipe, Some(state));
            }
            // Waits for the end of what was cancelled too: until then Windows may write to the buffer.
            let mut bytes = 0;
            let done = GetOverlappedResult(self.pipe, state, &mut bytes, true);
            (ended && done.is_ok()).then_some(bytes)
        }
    }
}

fn answer(question: &[u8], since: u64, keeper: &Keeper, who: impl FnOnce() -> Result<Caller>) -> String {
    let status = || serde_json::to_string(&Status { version: env!("CARGO_PKG_VERSION").to_owned(), since, search: keeper.state() });
    let text = match serde_json::from_slice(question) {
        Ok(Question::Status) => status(),
        Ok(Question::Wake) => {
            keeper.nudge();
            status()
        }
        Ok(Question::Search { on }) => match keeper.set(on) {
            Ok(()) => status(),
            Err(e) => serde_json::to_string(&serde_json::json!({ "error": e.to_string() })),
        },
        Ok(Question::Find { words, most }) => match who() {
            Ok(caller) => {
                let mut found = keeper.find(&words, most, &caller);
                // Paths may be long, and an answer has its limit.
                let mut room = MOST_BACK - 4096;
                found.files.retain(|f| {
                    let size = serde_json::to_string(f).map_or(usize::MAX, |t| t.len() + 1);
                    let fits = size <= room;
                    room -= if fits { size } else { 0 };
                    fits
                });
                serde_json::to_string(&found)
            }
            Err(e) => serde_json::to_string(&serde_json::json!({ "error": e.message() })),
        },
        Err(_) => return r#"{"error":"unknown question"}"#.to_owned(),
    };
    text.unwrap_or_default()
}

// --- For the installer, which runs as administrator ---

fn manager(access: u32) -> Result<Owned<SC_HANDLE>> {
    unsafe { Ok(Owned::new(OpenSCManagerW(None, None, access)?)) }
}

fn open(access: u32) -> Result<Owned<SC_HANDLE>> {
    unsafe { Ok(Owned::new(OpenServiceW(*manager(SC_MANAGER_CONNECT)?, NAME, access)?)) }
}

fn is(error: &Error, code: WIN32_ERROR) -> bool {
    error.code() == code.to_hresult()
}

/// Adds the service, or changes the one that is there, and starts it.
pub fn install(exe: &Path) -> Result<()> {
    let command = wide(&format!("\"{}\" --service", exe.display()));
    let command = PCWSTR(command.as_ptr());
    let (title, account) = (w!("Power Explorer"), w!("LocalSystem"));
    let none = PCWSTR::null();
    unsafe {
        let service = match open(SERVICE_ALL_ACCESS) {
            Ok(service) => {
                let (own, auto, normal) = (SERVICE_WIN32_OWN_PROCESS, SERVICE_AUTO_START, SERVICE_ERROR_NORMAL);
                ChangeServiceConfigW(*service, own, auto, normal, command, none, None, none, account, w!(""), title)?;
                service
            }
            Err(e) if is(&e, ERROR_SERVICE_DOES_NOT_EXIST) => Owned::new(CreateServiceW(
                *manager(SC_MANAGER_CONNECT | SC_MANAGER_CREATE_SERVICE)?,
                NAME,
                title,
                SERVICE_ALL_ACCESS,
                SERVICE_WIN32_OWN_PROCESS,
                SERVICE_AUTO_START,
                SERVICE_ERROR_NORMAL,
                command,
                none,
                None,
                none,
                account,
                none,
            )?),
            Err(e) => return Err(e),
        };
        let mut text = wide("Keeps the names of files for the search of Power Explorer, when that is turned on. Everything else works without it.");
        let about = SERVICE_DESCRIPTIONW { lpDescription: PWSTR(text.as_mut_ptr()) };
        // The search is there from the start. While it is off, the service only waits.
        let delayed = SERVICE_DELAYED_AUTO_START_INFO { fDelayedAutostart: false.into() };
        // Of all that Windows itself may do, only going through folders and reading the journal.
        let mut rights: Vec<u16> = "SeChangeNotifyPrivilege\0SeManageVolumePrivilege\0\0".encode_utf16().collect();
        let rights = SERVICE_REQUIRED_PRIVILEGES_INFOW { pmszRequiredPrivileges: PWSTR(rights.as_mut_ptr()) };
        // Started again after a fault, twice a day at most.
        let restart = SC_ACTION { Type: SC_ACTION_RESTART, Delay: 5000 };
        let mut actions = [restart, restart, SC_ACTION { Type: SC_ACTION_NONE, Delay: 0 }];
        let failure = SERVICE_FAILURE_ACTIONSW {
            dwResetPeriod: 24 * 60 * 60,
            cActions: actions.len() as u32,
            lpsaActions: actions.as_mut_ptr(),
            ..Default::default()
        };
        let set = |what, info: *const c_void| ChangeServiceConfig2W(*service, what, Some(info));
        set(SERVICE_CONFIG_DESCRIPTION, (&raw const about).cast())?;
        set(SERVICE_CONFIG_DELAYED_AUTO_START_INFO, (&raw const delayed).cast())?;
        set(SERVICE_CONFIG_REQUIRED_PRIVILEGES_INFO, (&raw const rights).cast())?;
        set(SERVICE_CONFIG_FAILURE_ACTIONS, (&raw const failure).cast())?;
        match StartServiceW(*service, None) {
            Err(e) if !is(&e, ERROR_SERVICE_ALREADY_RUNNING) => Err(e),
            _ => Ok(()),
        }
    }
}

/// Stops the service and waits until it is. Fine when there is none.
pub fn stop() -> Result<()> {
    let service = match open(SERVICE_STOP | SERVICE_QUERY_STATUS) {
        Err(e) if is(&e, ERROR_SERVICE_DOES_NOT_EXIST) => return Ok(()),
        service => service?,
    };
    let mut status = SERVICE_STATUS::default();
    match unsafe { ControlService(*service, SERVICE_CONTROL_STOP, &mut status) } {
        Err(e) if is(&e, ERROR_SERVICE_NOT_ACTIVE) => return Ok(()),
        // It is on its way already.
        Err(e) if !is(&e, ERROR_SERVICE_CANNOT_ACCEPT_CTRL) => return Err(e),
        _ => {}
    }
    let asked = Instant::now();
    while asked.elapsed() < Duration::from_secs(25) {
        unsafe { QueryServiceStatus(*service, &mut status)? };
        if status.dwCurrentState == SERVICE_STOPPED {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(ERROR_SERVICE_REQUEST_TIMEOUT.into())
}

pub fn remove() -> Result<()> {
    stop()?;
    const DELETE: u32 = 0x0001_0000;
    match open(DELETE) {
        Err(e) if is(&e, ERROR_SERVICE_DOES_NOT_EXIST) => Ok(()),
        service => unsafe { DeleteService(*service?) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;
    use std::sync::Arc;

    /// Opens the pipe, after whoever is on it.
    fn knock(name: &str, access: u32) -> std::io::Result<std::fs::File> {
        for _ in 0..100 {
            match std::fs::OpenOptions::new().access_mode(access).open(name) {
                Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY.0 as i32) => std::thread::sleep(Duration::from_millis(20)),
                opened => return opened,
            }
        }
        panic!("the pipe stays busy")
    }

    #[test]
    fn the_window_and_the_service_talk() {
        let name = format!(r"\\.\pipe\WindowsToolbox test {}", std::process::id());
        let stop = Arc::new(Event::new().unwrap());
        let server = std::thread::spawn({
            let (name, stop) = (name.clone(), stop.clone());
            move || serve(&name, &stop, 1, &Keeper::new(std::env::temp_dir().join("toolbox no names")))
        });
        let first = (0..100).find_map(|_| {
            std::thread::sleep(Duration::from_millis(10));
            ask::<Status>(&name, &Question::Status)
        });
        let first = first.expect("the service did not answer");
        assert_eq!(first.version, env!("CARGO_PKG_VERSION"));
        assert!(first.since > 1_700_000_000 && !first.search.on);

        // A user must not be able to answer in the place of the service, by opening the pipe as
        // one more server.
        if !crate::win::is_admin() {
            let wide = wide(&name);
            let second = unsafe {
                CreateNamedPipeW(PCWSTR(wide.as_ptr()), PIPE_ACCESS_DUPLEX, PIPE_TYPE_MESSAGE, 1, 64, 64, 0, None)
            };
            let why = Error::from_thread();
            assert!(second.is_invalid());
            assert_eq!(why.code(), ERROR_ACCESS_DENIED.to_hresult());
        }
        // One that says nothing is sent away, and the next is answered.
        let silent = knock(&name, CLIENT).unwrap();
        let next = (0..100).find_map(|_| {
            std::thread::sleep(Duration::from_millis(20));
            ask::<Status>(&name, &Question::Status)
        });
        assert_eq!(next, Some(first));
        drop(silent);

        // It knows who asks, and nothing is read while the search is off.
        assert_eq!(ask::<Found>(&name, &Question::Find { words: "a".into(), most: 9 }), Some(Found::default()));
        // What a user made is not taken for the service.
        if !crate::win::is_admin() {
            assert!(!is_from_windows(&knock(&name, CLIENT).unwrap()));
        }
        // The name cannot be taken by a second server.
        assert!(serve(&name, &stop, 1, &Keeper::new(std::env::temp_dir().join("toolbox no names"))).is_err());
        let asked = Instant::now();
        stop.set();
        server.join().unwrap().unwrap();
        assert!(asked.elapsed() < Duration::from_secs(1), "it must stop at once");
    }

    #[test]
    fn nonsense_gets_an_answer_too() {
        let keeper = Keeper::new(std::env::temp_dir().join("toolbox no names"));
        let answer = |question: &[u8]| super::answer(question, 7, &keeper, || Err(Error::empty()));
        assert!(answer(b"\xFF{").contains("error"));
        assert!(answer(br#"{"ask":"format"}"#).contains("error"));
        assert!(answer(br#"{"ask":"status"}"#).contains("\"since\":7"));
        // Nobody gets names without being known.
        assert!(answer(br#"{"ask":"find","words":"a","most":5}"#).contains("error"));
    }
}
