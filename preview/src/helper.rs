//! Our program, started without a window to show one file after the other. It draws, and tells what it drew through a pipe.
//! It ends with this process, whatever happens to that.

use crate::words::{self, from, message, to};
use std::io::BufReader;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HMODULE, HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

/// Tells the window that there is a text for the clipboard.
pub const COPIED: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 1;

/// The last picture: blue, green, red and one more for each point.
#[derive(Default)]
pub struct Seen {
    pub size: [i32; 2],
    pub points: Vec<u8>,
}

/// What came from the program, for the window that is there now.
#[derive(Default)]
pub struct Shown {
    window: Mutex<isize>,
    /// The number of the file that is wanted. Pictures of the one before are not shown.
    file: AtomicI32,
    pub seen: Mutex<Seen>,
    /// A picture has come that was not painted yet.
    pub fresh: AtomicBool,
    pub pointer: AtomicI32,
    pub is_typing: AtomicBool,
    pub copied: Mutex<Option<String>>,
}

pub fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

struct Job(HANDLE);
unsafe impl Send for Job {}

impl Job {
    /// All that it starts ends with it.
    fn around(child: &Child) -> windows::core::Result<Self> {
        unsafe {
            let job = Self(CreateJobObjectW(None, None)?);
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(job.0, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size_of_val(&limits) as u32)?;
            AssignProcessToJobObject(job.0, HANDLE(child.as_raw_handle()))?;
            Ok(job)
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

pub struct Helper {
    child: Child,
    say: Sender<Vec<u8>>,
    /// Bytes that are on their way to it.
    waiting: Arc<AtomicUsize>,
    pub shown: Arc<Shown>,
    _job: Job,
}

/// The one of the last file, for the next one. Starting takes longer than showing.
static SPARE: Mutex<Option<(Helper, Instant)>> = Mutex::new(None);
static USED: AtomicBool = AtomicBool::new(false);
static FILES: AtomicI32 = AtomicI32::new(0);

pub fn was_used() -> bool {
    USED.load(Relaxed)
}

/// The program that this library lies beside.
fn program() -> PathBuf {
    let mut room = vec![0u16; 32 << 10];
    let long = unsafe { GetModuleFileNameW(Some(HMODULE(crate::LIBRARY.load(Relaxed))), &mut room) } as usize;
    let own = PathBuf::from(String::from_utf16_lossy(&room[..long]));
    // The other name is that of a program that was just built.
    let names = ["WindowsToolbox.exe", "windows-toolbox.exe"].map(|n| own.with_file_name(n));
    names.iter().find(|n| n.is_file()).unwrap_or(&names[0]).clone()
}

impl Helper {
    /// The one that waits, or a new one.
    pub fn get() -> std::io::Result<Self> {
        // It goes by itself after a minute.
        const LONG: Duration = Duration::from_secs(50);
        USED.store(true, Relaxed);
        if let Some((mut old, since)) = lock(&SPARE).take()
            && since.elapsed() < LONG
            && matches!(old.child.try_wait(), Ok(None))
        {
            return Ok(old);
        }
        Self::start()
    }

    fn start() -> std::io::Result<Self> {
        const NO_WINDOW: u32 = 0x0800_0000;
        let mut child = Command::new(program()).arg(words::WORD).creation_flags(NO_WINDOW).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
        let job = Job::around(&child).map_err(|e| {
            let _ = child.kill();
            std::io::Error::other(e)
        })?;
        let gone = || std::io::Error::from(std::io::ErrorKind::BrokenPipe);
        let (mut input, output) = (child.stdin.take().ok_or_else(gone)?, child.stdout.take().ok_or_else(gone)?);
        let (say, said) = channel::<Vec<u8>>();
        let (waiting, shown) = (Arc::new(AtomicUsize::new(0)), Arc::new(Shown::default()));
        let sent = waiting.clone();
        // The window never waits for a pipe.
        std::thread::spawn(move || {
            for one in said {
                if words::send(&mut input, &one).is_err() {
                    break;
                }
                sent.fetch_sub(one.len(), Relaxed);
            }
        });
        let to = shown.clone();
        std::thread::spawn(move || {
            const MOST: usize = 12 + (words::MOST_SIDE as usize).pow(2) * 4;
            let mut output = BufReader::with_capacity(1 << 20, output);
            while let Ok((kind, body)) = words::next(&mut output, MOST) {
                to.take(kind, body);
            }
        });
        Ok(Self { child, say, waiting, shown, _job: job })
    }

    pub fn say(&self, kind: u8, numbers: &[i32], rest: &[u8]) {
        let one = message(kind, numbers, rest);
        self.waiting.fetch_add(one.len(), Relaxed);
        let _ = self.say.send(one);
    }

    pub fn waiting(&self) -> usize {
        self.waiting.load(Relaxed)
    }

    /// From now on it shows a file of this name, whose bytes follow.
    pub fn begin(&self, window: HWND, name: &str) {
        let file = FILES.fetch_add(1, Relaxed) + 1;
        *lock(&self.shown.window) = window.0 as isize;
        self.shown.file.store(file, Relaxed);
        self.say(to::FILE, &[file], name.as_bytes());
    }

    /// Its file is not looked at any more.
    pub fn end(self) {
        *lock(&self.shown.window) = 0;
        self.shown.file.store(0, Relaxed);
        *lock(&self.shown.seen) = Seen::default();
        lock(&self.shown.copied).take();
        self.shown.fresh.store(false, Relaxed);
        self.shown.is_typing.store(false, Relaxed);
        self.say(to::CLOSE, &[], &[]);
        *lock(&SPARE) = Some((self, Instant::now()));
    }
}

impl Shown {
    fn take(&self, kind: u8, body: Vec<u8>) {
        let window = |act: fn(HWND)| {
            // Held meanwhile, so that it is not a window of somebody else by then.
            let window = lock(&self.window);
            if *window != 0 {
                act(HWND(*window as _));
            }
        };
        match kind {
            from::PICTURE => {
                let Some(([file, w, h], points)) = words::numbers::<3>(&body) else { return };
                let is_whole = w > 0 && h > 0 && points.len() as u64 == w as u64 * h as u64 * 4;
                if !is_whole || file != self.file.load(Relaxed) {
                    return;
                }
                *lock(&self.seen) = Seen { size: [w, h], points: points.to_vec() };
                self.fresh.store(true, Relaxed);
                window(|w| _ = unsafe { InvalidateRect(Some(w), None, false) });
            }
            from::POINTER => _ = words::numbers::<1>(&body).map(|n| self.pointer.store(n.0[0], Relaxed)),
            from::TYPING => _ = words::numbers::<1>(&body).map(|n| self.is_typing.store(n.0[0] != 0, Relaxed)),
            from::COPY => {
                *lock(&self.copied) = String::from_utf8(body).ok();
                window(|w| _ = unsafe { PostMessageW(Some(w), COPIED, WPARAM(0), LPARAM(0)) });
            }
            _ => {}
        }
    }
}
