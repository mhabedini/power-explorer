//! Reads pictures, PDFs and texts in a process of its own: a second copy of this program without a window. Each lives for one
//! file, and for a PDF or a text until that is closed. It is handed the open file and not told where it lies, may write nowhere, starts no other programs, and has only
//! so much memory and time. What it answers is a line of JSON, and after that the points of a picture.
//!
//! Starting one takes a moment, so another waits while the user looks at pictures.

use super::comic::Comic;
use super::kind::{self, Kind};
use super::picture::{self, Head, MOST_BYTES, MOST_SHOWN, Picture};
use super::pdf::{self, Link, Plan, letters::Letters};
use super::{Result, Trouble, reader, text};
use crate::archives::stream::Source;
use eframe::egui::{Color32, ColorImage};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE};
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::Threading::GetCurrentProcess;

/// Starts this program as a worker.
pub const WORD: &str = "--view-worker";

/// What it ends with when it took too long.
const TOO_LONG: i32 = 9;
const PATIENCE: Duration = Duration::from_secs(40);

/// What is wanted of a picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Wish {
    pub file: PathBuf,
    pub page: Option<u32>,
    /// The longest side of what is given, or 0 for all of it.
    pub most: u32,
}

#[derive(Debug, Serialize, Deserialize)]
enum From {
    /// An open file, by its number in the process that reads it.
    Handle(u64),
    /// It follows, so many bytes long.
    Bytes(u64),
}

#[derive(Debug, Serialize, Deserialize)]
struct Task {
    from: From,
    name: String,
    page: Option<u32>,
    most: u32,
    /// All pictures of one that moves, without end.
    play: bool,
    /// Pages are wanted, one after the other, with this password.
    paper: Option<String>,
    /// It is a text, of which parts are wanted.
    writing: Option<reader::Wish>,
    /// Another open file that belongs to it.
    #[serde(default)]
    near: Option<u64>,
}

/// What is wanted of an open PDF.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Want {
    /// A part of a page: its left, top, width and height. The page as a whole would have `whole` points.
    Draw { page: u32, whole: [u32; 2], part: [u32; 4] },
    /// What is written on it.
    Read(u32),
}

/// What is on a page, beside how it looks.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Page {
    pub letters: Letters,
    pub links: Vec<Link>,
}

#[derive(Debug, Serialize, Deserialize)]
enum Say {
    Picture(Box<Head>),
    /// One of many, and how long it stays.
    Frame([u32; 2], f32),
    /// A part of a page.
    Points([u32; 2]),
    /// What is known of a PDF or of one page, in so many bytes that follow.
    Long(u64),
    /// What belongs to the last answer and is no text.
    Raw(u64),
    Failed(Trouble),
}

pub(super) fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

// --- In the process that reads ---

/// The moment at which it began to work, or 0 while it waits.
static WORKS: AtomicU64 = AtomicU64::new(0);

/// Milliseconds since the start, and never 0.
fn moment() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
}

/// The whole life of such a process: one file.
pub fn serve() {
    use windows::Win32::System::Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SetErrorMode};
    crate::win::keep_own_pipes();
    // When it falls, no window tells of it.
    unsafe { SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX) };
    // Done while nothing presses, so that the first file finds it ready.
    crate::media::ffmpeg::find();
    lower_rights();
    let _ = crate::win::with_shell(|| work().unwrap_or_default());
}

fn work() -> std::io::Result<()> {
    let mut input = BufReader::new(std::io::stdin());
    let mut line = String::new();
    input.read_line(&mut line)?;
    let Ok(task) = serde_json::from_str::<Task>(&line) else { return Ok(()) };
    WORKS.store(moment(), Relaxed);
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_millis(500));
            let since = WORKS.load(Relaxed);
            if since > 0 && moment() > since + PATIENCE.as_millis() as u64 {
                std::process::exit(TOO_LONG);
            }
        }
    });
    let mut long = None;
    // Whatever its name says, a PDF is a PDF.
    let is_comic = |head: &[u8]| task.writing.is_none() && kind::is_comic(&task.name) && Kind::of(head, "").is_none();
    let mut comic: Option<Box<dyn Source>> = None;
    let bytes = match task.from {
        // A text is not read as a whole.
        From::Handle(handle) if task.writing.is_some() => {
            long = Some(unsafe { std::fs::File::from_raw_handle(handle as _) });
            Ok(Vec::new())
        }
        From::Handle(handle) => {
            let mut file = unsafe { std::fs::File::from_raw_handle(handle as _) };
            let mut head = Vec::new();
            if kind::is_comic(&task.name) {
                (&mut file).take(2048).read_to_end(&mut head)?;
                std::io::Seek::rewind(&mut file)?;
            }
            // Its pages are taken out of the file one after the other.
            if is_comic(&head) {
                comic = Some(Box::new(file));
                Ok(Vec::new())
            } else {
                read_all(file)
            }
        }
        From::Bytes(long) if long > MOST_BYTES => Err(Trouble::TooLarge),
        From::Bytes(long) => {
            let mut bytes = Vec::with_capacity(long as usize);
            (&mut input).take(long).read_to_end(&mut bytes)?;
            if is_comic(&bytes[..bytes.len().min(2048)]) {
                comic = Some(Box::new(std::io::Cursor::new(std::mem::take(&mut bytes))));
            }
            Ok(bytes)
        }
    };
    let bytes = bytes.map(Arc::new);
    let mut out = std::io::stdout();
    // Whatever somebody else wrote before ends here.
    out.write_all(b"\n")?;
    let mut say = |what: &Say, pixels: &[u8]| {
        // Whoever listens may take their time.
        WORKS.store(0, Relaxed);
        let mut line = serde_json::to_vec(what).unwrap_or_default();
        line.push(b'\n');
        let done = out.write_all(&line).and_then(|()| out.write_all(pixels)).and_then(|()| out.flush());
        WORKS.store(moment(), Relaxed);
        done
    };
    let done = match bytes {
        Err(why) => Err(why),
        Ok(bytes) if task.writing.is_some() => {
            let store = match long {
                Some(file) => text::Store::of(file),
                None => Ok(text::Store::Bytes(Arc::unwrap_or_clone(bytes))),
            };
            let near = task.near.and_then(|handle| text::Store::of(unsafe { std::fs::File::from_raw_handle(handle as _) }).ok());
            let wish = task.writing.unwrap_or_default();
            // The patterns of some languages go deep.
            return std::thread::scope(|all| {
                let work = std::thread::Builder::new().stack_size(64 << 20).spawn_scoped(all, || writings(store, near, &task.name, &wish, &mut input, &mut say))?;
                work.join().unwrap_or(Ok(()))
            });
        }
        Ok(_) if comic.is_some() && task.paper.is_some() => {
            let password = task.paper.unwrap_or_default();
            return comic.map_or(Ok(()), |source| comics(source, &task.name, &password, &mut input, &mut say));
        }
        Ok(bytes) if task.paper.is_some() => {
            let password = task.paper.unwrap_or_default();
            // What is in a file may be nested deeply, and the usual room of a thread is small.
            return std::thread::scope(|all| {
                let work = std::thread::Builder::new().stack_size(64 << 20).spawn_scoped(all, || papers(&bytes, &password, &mut input, &mut say))?;
                work.join().unwrap_or(Ok(()))
            });
        }
        Ok(bytes) if task.play => picture::play(&bytes, &task.name, task.most, |size, pixels, wait| say(&Say::Frame(size, wait), pixels).is_ok()),
        Ok(bytes) => match front(bytes, comic, &task.name).and_then(|(bytes, name)| picture::read(&bytes, name, task.page, task.most)) {
            Ok(Picture { head, pixels }) => return say(&Say::Picture(Box::new(head)), &pixels),
            Err(why) => Err(why),
        },
    };
    match done {
        Err(why) => say(&Say::Failed(why), &[]),
        Ok(()) => Ok(()),
    }
}

/// Of a book or a comic that is to be seen as one picture, that is its cover.
fn front<'a>(bytes: Arc<Vec<u8>>, comic: Option<Box<dyn Source>>, name: &'a str) -> Result<(Arc<Vec<u8>>, &'a str)> {
    match comic {
        Some(source) => super::comic::front(source, name).map(|b| (Arc::new(b), "")),
        None if kind::is_font(name) => super::font::cover(Arc::unwrap_or_clone(bytes), name).map(|b| (Arc::new(b), "")),
        None if kind::is_model(name) => super::model::cover::cover(Arc::unwrap_or_clone(bytes), name).map(|b| (Arc::new(b), "")),
        None if kind::is_novel(name) => super::novel::cover(Arc::unwrap_or_clone(bytes), name).map(|b| (Arc::new(b), "")),
        None => Ok((bytes, name)),
    }
}

/// What has pages that can be drawn.
trait Pages {
    fn plan(&self) -> Plan;
    fn draw(&mut self, page: u32, whole: [u32; 2], part: [u32; 4]) -> Result<Vec<u8>>;
    fn read(&mut self, page: u32) -> Result<Page>;
    fn forget(&mut self);
}

impl Pages for pdf::Reader<'_> {
    fn plan(&self) -> Plan {
        self.plan()
    }
    fn draw(&mut self, page: u32, whole: [u32; 2], part: [u32; 4]) -> Result<Vec<u8>> {
        self.draw(page, whole, part)
    }
    fn read(&mut self, page: u32) -> Result<Page> {
        self.read(page)
    }
    fn forget(&mut self) {
        self.forget();
    }
}

impl Pages for Comic {
    fn plan(&self) -> Plan {
        self.plan()
    }
    fn draw(&mut self, page: u32, whole: [u32; 2], part: [u32; 4]) -> Result<Vec<u8>> {
        self.draw(page, whole, part)
    }
    fn read(&mut self, _: u32) -> Result<Page> {
        Ok(Page::default())
    }
    fn forget(&mut self) {
        self.forget();
    }
}

/// Answers for one PDF until nobody asks any more.
fn papers(bytes: &Arc<Vec<u8>>, password: &str, input: &mut impl BufRead, say: &mut impl FnMut(&Say, &[u8]) -> std::io::Result<()>) -> std::io::Result<()> {
    match pdf::open(bytes, password) {
        Ok(pdf) => turn_pages(&mut pdf::Reader::new(&pdf), input, say),
        Err(why) => say(&Say::Failed(why), &[]),
    }
}

/// The same for a comic.
fn comics(source: Box<dyn Source>, name: &str, password: &str, input: &mut impl BufRead, say: &mut impl FnMut(&Say, &[u8]) -> std::io::Result<()>) -> std::io::Result<()> {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    match catch_unwind(AssertUnwindSafe(|| Comic::open(source, name, password))).unwrap_or(Err(Trouble::Damaged)) {
        Ok(mut comic) => turn_pages(&mut comic, input, say),
        Err(why) => say(&Say::Failed(why), &[]),
    }
}

fn turn_pages(reader: &mut impl Pages, input: &mut impl BufRead, say: &mut impl FnMut(&Say, &[u8]) -> std::io::Result<()>) -> std::io::Result<()> {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    let plan = serde_json::to_vec(&reader.plan())?;
    say(&Say::Long(plan.len() as u64), &plan)?;
    let mut line = String::new();
    loop {
        // While it waits, no time counts.
        WORKS.store(0, Relaxed);
        line.clear();
        if input.read_line(&mut line)? == 0 {
            return Ok(());
        }
        WORKS.store(moment(), Relaxed);
        let Ok(want) = serde_json::from_str::<Want>(&line) else { return Ok(()) };
        let done = catch_unwind(AssertUnwindSafe(|| match want {
            Want::Draw { page, whole, part } => reader.draw(page, whole, part).map(|points| (Say::Points([part[2], part[3]]), points)),
            Want::Read(page) => reader.read(page).map(|page| {
                let page = serde_json::to_vec(&page).unwrap_or_default();
                (Say::Long(page.len() as u64), page)
            }),
        }));
        match done {
            Ok(Ok((what, bytes))) => say(&what, &bytes)?,
            Ok(Err(why)) => say(&Say::Failed(why), &[])?,
            Err(_) => {
                reader.forget();
                say(&Say::Failed(Trouble::Damaged), &[])?;
            }
        }
    }
}

/// The same for a text.
fn writings(store: Result<text::Store>, near: Option<text::Store>, name: &str, wish: &reader::Wish, input: &mut impl BufRead, say: &mut impl FnMut(&Say, &[u8]) -> std::io::Result<()>) -> std::io::Result<()> {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    let open = catch_unwind(AssertUnwindSafe(|| store.and_then(|store| reader::Reader::open_with(store, near, name, wish)))).unwrap_or(Err(Trouble::Damaged));
    let (mut reader, facts) = match open {
        Ok(open) => open,
        Err(why) => return say(&Say::Failed(why), &[]),
    };
    let facts = serde_json::to_vec(&facts)?;
    say(&Say::Long(facts.len() as u64), &facts)?;
    let mut line = String::new();
    loop {
        WORKS.store(0, Relaxed);
        line.clear();
        if input.read_line(&mut line)? == 0 {
            return Ok(());
        }
        WORKS.store(moment(), Relaxed);
        let Ok(want) = serde_json::from_str::<reader::Want>(&line) else { return Ok(()) };
        match catch_unwind(AssertUnwindSafe(|| reader.answer(want))) {
            Ok(Ok(mut answer)) => {
                let raw = answer.behind().map(|b| std::mem::take(b.1));
                let answer = serde_json::to_vec(&answer)?;
                say(&Say::Long(answer.len() as u64), &answer)?;
                if let Some(raw) = raw {
                    say(&Say::Raw(raw.len() as u64), &raw)?;
                }
            }
            Ok(Err(why)) => say(&Say::Failed(why), &[])?,
            Err(_) => {
                reader.forget();
                say(&Say::Failed(Trouble::Damaged), &[])?;
            }
        }
    }
}

fn read_all(mut file: std::fs::File) -> Result<Vec<u8>> {
    let long = file.metadata().map_err(|e| Trouble::of(&e))?.len();
    if long > MOST_BYTES {
        return Err(Trouble::TooLarge);
    }
    let mut bytes = Vec::with_capacity(long as usize);
    // It may grow meanwhile.
    (&mut file).take(MOST_BYTES).read_to_end(&mut bytes).map_err(|e| Trouble::of(&e))?;
    Ok(bytes)
}

/// From here on it can change nothing that belongs to the user, as a page in a browser cannot. Should a file take it over,
/// that is all it gets.
fn lower_rights() {
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Authorization::ConvertStringSidToSidW;
    use windows::Win32::Security::{GetLengthSid, PSID, SID_AND_ATTRIBUTES, SetTokenInformation, TOKEN_ADJUST_DEFAULT, TOKEN_MANDATORY_LABEL, TOKEN_QUERY, TokenIntegrityLevel};
    use windows::Win32::System::SystemServices::SE_GROUP_INTEGRITY;
    use windows::Win32::System::Threading::OpenProcessToken;
    unsafe {
        let (mut token, mut low) = (HANDLE::default(), PSID::default());
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_DEFAULT | TOKEN_QUERY, &mut token).is_err() {
            return;
        }
        if ConvertStringSidToSidW(windows::core::w!("S-1-16-4096"), &mut low).is_ok() {
            let label = TOKEN_MANDATORY_LABEL { Label: SID_AND_ATTRIBUTES { Sid: low, Attributes: SE_GROUP_INTEGRITY as u32 } };
            let _ = SetTokenInformation(token, TokenIntegrityLevel, (&raw const label).cast(), size_of::<TOKEN_MANDATORY_LABEL>() as u32 + GetLengthSid(low));
            LocalFree(Some(HLOCAL(low.0)));
        }
        let _ = CloseHandle(token);
    }
}

// --- In the window ---

/// The limits of one process. It ends when this is dropped.
pub(super) struct Job(HANDLE);
unsafe impl Send for Job {}
unsafe impl Sync for Job {}

impl Job {
    fn around(child: &Child) -> windows::core::Result<Self> {
        unsafe {
            let job = Self(CreateJobObjectW(None, None)?);
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_PROCESS_MEMORY | JOB_OBJECT_LIMIT_ACTIVE_PROCESS | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
            limits.BasicLimitInformation.ActiveProcessLimit = 1;
            limits.ProcessMemoryLimit = (crate::win::memory().0 / 2).clamp(1 << 30, 5 << 30) as usize;
            SetInformationJobObject(job.0, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size_of_val(&limits) as u32)?;
            AssignProcessToJobObject(job.0, HANDLE(child.as_raw_handle()))?;
            Ok(job)
        }
    }

    pub(super) fn end(&self) {
        let _ = unsafe { TerminateJobObject(self.0, 1) };
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

pub(super) struct Worker {
    child: Child,
    to: ChildStdin,
    from: BufReader<ChildStdout>,
    pub(super) job: Arc<Job>,
}

fn command() -> std::io::Result<Command> {
    let mut command = Command::new(std::env::current_exe()?);
    #[cfg(not(test))]
    command.arg(WORD);
    #[cfg(test)]
    command.args(["viewer::worker::tests::reads_as_the_other_process", "--exact", "--ignored", "--nocapture", "--test-threads=1"]);
    Ok(command)
}

impl Worker {
    fn new(quietly: bool) -> std::io::Result<Self> {
        const NO_WINDOW: u32 = 0x0800_0000;
        const BELOW_NORMAL: u32 = 0x4000;
        let flags = NO_WINDOW | if quietly { BELOW_NORMAL } else { 0 };
        let mut child = command()?.creation_flags(flags).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
        let job = match Job::around(&child) {
            Ok(job) => Arc::new(job),
            // Without its limits it does not work at all.
            Err(e) => {
                let _ = child.kill();
                return Err(std::io::Error::other(e));
            }
        };
        let gone = || std::io::Error::from(std::io::ErrorKind::BrokenPipe);
        let (to, from) = (child.stdin.take().ok_or_else(gone)?, child.stdout.take().ok_or_else(gone)?);
        Ok(Self { child, to, from: BufReader::with_capacity(256 << 10, from), job })
    }

    /// Opens the file here, with the rights of the user, and hands it over.
    fn begin(&mut self, wish: &Wish, play: bool, paper: Option<&str>, writing: Option<&reader::Wish>) -> Result<()> {
        let file = std::fs::File::open(&wish.file).map_err(|e| Trouble::of(&e))?;
        let there = self.give(&file)?;
        // What a program has not put into its database yet.
        let near = writing.and_then(|_| {
            let mut name = wish.file.clone().into_os_string();
            name.push("-wal");
            std::fs::File::open(name).ok().filter(|f| f.metadata().is_ok_and(|m| m.is_file() && m.len() > 32))
        });
        let near = near.map(|n| self.give(&n)).transpose()?;
        let name = wish.file.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let task = Task { from: From::Handle(there), name, page: wish.page, most: wish.most, play, paper: paper.map(str::to_owned), writing: writing.cloned(), near };
        self.tell(&task)
    }

    /// Hands it an open file, by its number there.
    pub(super) fn give(&self, file: &std::fs::File) -> Result<u64> {
        let mut there = HANDLE::default();
        let given = unsafe { DuplicateHandle(GetCurrentProcess(), HANDLE(file.as_raw_handle()), HANDLE(self.child.as_raw_handle()), &mut there, 0, false, DUPLICATE_SAME_ACCESS) };
        given.map_err(|_| Trouble::Crashed)?;
        Ok(there.0 as u64)
    }

    fn tell(&mut self, what: &impl Serialize) -> Result<()> {
        let mut line = serde_json::to_vec(what).map_err(|_| Trouble::Crashed)?;
        line.push(b'\n');
        self.to.write_all(&line).map_err(|_| self.ended())
    }

    /// It is gone. How?
    fn ended(&mut self) -> Trouble {
        self.job.end();
        match self.child.wait() {
            Ok(how) if how.code() == Some(TOO_LONG) => Trouble::TooLong,
            _ => Trouble::Crashed,
        }
    }

    /// Opens a PDF and gives what is known of it.
    pub(super) fn paper(&mut self, file: &Path, password: &str) -> Result<pdf::Plan> {
        self.begin(&Wish { file: file.into(), page: None, most: 0 }, false, Some(password), None)?;
        self.long()
    }

    /// The same with a text.
    pub(super) fn writing(&mut self, file: &Path, wish: &reader::Wish) -> Result<reader::Facts> {
        self.begin(&Wish { file: file.into(), page: None, most: 0 }, false, None, Some(wish))?;
        self.long()
    }

    pub(super) fn answer(&mut self, want: &reader::Want) -> Result<reader::Answer> {
        self.tell(want)?;
        let mut answer: reader::Answer = self.long()?;
        if let Some((long, bytes)) = answer.behind() {
            match self.hear()? {
                Say::Raw(raw) if raw == long && raw <= super::model::MOST_RAW => {}
                _ => return Err(Trouble::Crashed),
            }
            bytes.reserve_exact(long as usize);
            (&mut self.from).take(long).read_to_end(bytes).map_err(|_| Trouble::Crashed)?;
            if bytes.len() as u64 != long {
                return Err(self.ended());
            }
        }
        match &answer {
            reader::Answer::Shape(shape) if !shape.is_sound() => Err(Trouble::Crashed),
            _ => Ok(answer),
        }
    }

    #[cfg(test)]
    pub fn draw_page(&mut self, page: u32, whole: [u32; 2]) {
        self.draw(&Want::Draw { page, whole, part: [0, 0, whole[0], whole[1]] }).unwrap();
    }

    pub(super) fn draw(&mut self, want: &Want) -> Result<ColorImage> {
        let Want::Draw { part: [_, _, w, h], .. } = *want else { return Err(Trouble::Crashed) };
        self.tell(want)?;
        match self.hear()? {
            Say::Points(size) if size == [w, h] => Ok(ColorImage::new(size.map(|n| n as usize), self.pixels(size)?)),
            Say::Failed(why) => Err(why),
            _ => Err(Trouble::Crashed),
        }
    }

    pub(super) fn page(&mut self, page: u32) -> Result<Page> {
        self.tell(&Want::Read(page))?;
        let page: Page = self.long()?;
        if page.letters.is_sound() { Ok(page) } else { Err(Trouble::Crashed) }
    }

    fn long<T: serde::de::DeserializeOwned>(&mut self) -> Result<T> {
        const MOST: u64 = 256 << 20;
        match self.hear()? {
            Say::Long(long) if long <= MOST => {
                let mut bytes = Vec::new();
                (&mut self.from).take(long).read_to_end(&mut bytes).map_err(|_| Trouble::Crashed)?;
                serde_json::from_slice(&bytes).map_err(|_| Trouble::Crashed)
            }
            Say::Failed(why) => Err(why),
            _ => Err(Trouble::Crashed),
        }
    }

    fn hear(&mut self) -> Result<Say> {
        /// It may have been taken over, so it is not believed to end its line.
        const MOST: u64 = 64 << 10;
        let mut line = Vec::new();
        for _ in 0..100 {
            line.clear();
            match (&mut self.from).take(MOST).read_until(b'\n', &mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            if let Ok(said) = serde_json::from_slice(&line) {
                return Ok(said);
            }
        }
        Err(self.ended())
    }

    fn pixels(&mut self, size: [u32; 2]) -> Result<Vec<Color32>> {
        let count = u64::from(size[0]) * u64::from(size[1]);
        // Rounding may add a row.
        if count == 0 || count > MOST_SHOWN + (1 << 20) {
            return Err(Trouble::Crashed);
        }
        let mut pixels = vec![Color32::TRANSPARENT; count as usize];
        self.from.read_exact(bytemuck::cast_slice_mut(&mut pixels)).map_err(|_| Trouble::Crashed)?;
        Ok(pixels)
    }
}

/// One that waits for the next file.
static SPARE: Mutex<Option<(Worker, Instant)>> = Mutex::new(None);

pub(super) fn worker(quietly: bool) -> Result<Worker> {
    let spare = if quietly { None } else { lock(&SPARE).take() };
    if let Some((mut worker, _)) = spare
        && matches!(worker.child.try_wait(), Ok(None))
    {
        return Ok(worker);
    }
    Worker::new(quietly).map_err(|_| Trouble::Crashed)
}

/// Has the next one ready. When nobody wants it for a while, it goes.
pub fn prepare() {
    const LONG: Duration = Duration::from_secs(60);
    static MAKING: AtomicBool = AtomicBool::new(false);
    static MINDED: AtomicBool = AtomicBool::new(false);
    if !MINDED.swap(true, Relaxed) {
        std::thread::spawn(|| {
            loop {
                std::thread::sleep(LONG / 4);
                let mut spare = lock(&SPARE);
                if spare.as_ref().is_none_or(|s| s.1.elapsed() > LONG) {
                    MINDED.store(false, Relaxed);
                    spare.take();
                    return;
                }
            }
        });
    }
    if lock(&SPARE).is_some() || MAKING.swap(true, Relaxed) {
        return;
    }
    std::thread::spawn(|| {
        let made = Worker::new(false).ok().map(|w| (w, Instant::now()));
        *lock(&SPARE) = made;
        MAKING.store(false, Relaxed);
    });
}

/// Reads one and waits for it. For threads beside the window. `quietly` lets everything else go first.
pub fn once(wish: &Wish, quietly: bool) -> Result<(Head, ColorImage)> {
    ask(&mut worker(quietly)?, wish)
}

/// The same for a picture that is no file, such as one from the web.
pub fn once_of(bytes: &[u8], name: &str, most: u32) -> Result<(Head, ColorImage)> {
    let mut worker = worker(true)?;
    worker.tell(&Task { from: From::Bytes(bytes.len() as u64), name: name.into(), page: None, most, play: false, paper: None, writing: None, near: None })?;
    // It may have ended before it took all of it, and then says why.
    let _ = worker.to.write_all(bytes);
    picture_of(&mut worker)
}

fn ask(worker: &mut Worker, wish: &Wish) -> Result<(Head, ColorImage)> {
    worker.begin(wish, false, None, None)?;
    picture_of(worker)
}

fn picture_of(worker: &mut Worker) -> Result<(Head, ColorImage)> {
    match worker.hear()? {
        Say::Picture(head) => {
            let pixels = worker.pixels(head.size)?;
            let size = head.size.map(|n| n as usize);
            Ok((*head, ColorImage::new(size, pixels)))
        }
        Say::Failed(why) => Err(why),
        _ => Err(Trouble::Crashed),
    }
}

/// A part of a picture that is too large for one piece of the graphics card.
pub struct Part {
    /// Where it lies in the picture, with the points around it that belong to its neighbours.
    pub at: [usize; 2],
    pub image: ColorImage,
}

/// Cuts a picture into parts with sides no longer than `side`. They share a point at their edges, so that no seam shows.
fn parts(image: ColorImage, side: usize) -> Vec<Part> {
    let [w, h] = image.resolution();
    if w <= side && h <= side {
        return vec![Part { at: [0, 0], image }];
    }
    let step = side - 2;
    let starts = |long: usize| (0..long.saturating_sub(2).max(1)).step_by(step);
    let mut all = Vec::new();
    for y in starts(h) {
        for x in starts(w) {
            let size = [side.min(w - x), side.min(h - y)];
            let rows = (y..y + size[1]).flat_map(|row| &image.pixels()[row * w + x..][..size[0]]);
            all.push(Part { at: [x, y], image: ColorImage::new(size, rows.copied().collect()) });
        }
    }
    all
}

type Answer = Result<(Head, Vec<Part>)>;

/// A picture on its way. When this is dropped, nothing more is done for it.
pub struct Run {
    answer: Arc<Mutex<Option<Answer>>>,
    job: Arc<Mutex<Option<Arc<Job>>>>,
    gone: Arc<AtomicBool>,
}

impl Run {
    /// `side` is the largest that the graphics card takes, and `wake` is called when it is there.
    pub fn start(wish: Wish, side: usize, wake: impl FnOnce() + Send + 'static) -> Self {
        let run = Self { answer: Arc::default(), job: Arc::default(), gone: Arc::default() };
        let (answer, job, gone) = (run.answer.clone(), run.job.clone(), run.gone.clone());
        std::thread::spawn(move || {
            let made = worker(false).and_then(|mut worker| {
                *lock(&job) = Some(worker.job.clone());
                if gone.load(Relaxed) {
                    return Err(Trouble::Crashed);
                }
                prepare();
                let (head, image) = ask(&mut worker, &wish)?;
                Ok((head, parts(image, side.clamp(256, 8192))))
            });
            lock(&job).take();
            *lock(&answer) = Some(made);
            wake();
        });
        run
    }

    pub fn take(&self) -> Option<Answer> {
        lock(&self.answer).take()
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        self.gone.store(true, Relaxed);
        if let Some(job) = lock(&self.job).take() {
            let _ = unsafe { TerminateJobObject(job.0, 1) };
        }
    }
}

/// The pictures of one that moves, a few ahead of what is shown.
pub struct Play {
    frames: Receiver<(ColorImage, f32)>,
    job: Arc<Mutex<Option<Arc<Job>>>>,
    gone: Arc<AtomicBool>,
}

impl Play {
    pub fn start(wish: Wish, wake: impl Fn() + Send + 'static) -> Self {
        const AHEAD: usize = 3;
        let (tell, frames) = sync_channel(AHEAD);
        let play = Self { frames, job: Arc::default(), gone: Arc::default() };
        let (job, gone) = (play.job.clone(), play.gone.clone());
        std::thread::spawn(move || {
            let _ = follow(&wish, &tell, &job, &gone, wake);
            lock(&job).take();
        });
        play
    }

    pub fn next(&self) -> Option<(ColorImage, f32)> {
        self.frames.try_recv().ok()
    }
}

fn follow(wish: &Wish, tell: &SyncSender<(ColorImage, f32)>, job: &Mutex<Option<Arc<Job>>>, gone: &AtomicBool, wake: impl Fn()) -> Result<()> {
    let mut worker = worker(false)?;
    *lock(job) = Some(worker.job.clone());
    if gone.load(Relaxed) {
        return Ok(());
    }
    worker.begin(wish, true, None, None)?;
    while let Say::Frame(size, wait) = worker.hear()? {
        let pixels = worker.pixels(size)?;
        if tell.send((ColorImage::new(size.map(|n| n as usize), pixels), wait)).is_err() {
            break;
        }
        wake();
    }
    Ok(())
}

impl Drop for Play {
    fn drop(&mut self) {
        self.gone.store(true, Relaxed);
        if let Some(job) = lock(&self.job).take() {
            let _ = unsafe { TerminateJobObject(job.0, 1) };
        }
    }
}

/// What can be shown in the folder of a file, in the order of the names.
pub fn beside(file: &Path) -> Vec<PathBuf> {
    let Some(folder) = file.parent() else { return Vec::new() };
    let hidden = |e: &std::fs::DirEntry| {
        use std::os::windows::fs::MetadataExt;
        const HIDDEN: u32 = 2;
        e.metadata().is_ok_and(|m| m.file_attributes() & HIDDEN != 0)
    };
    // Whoever looks at photos does not want the notes between them, and the other way round.
    let text = file.file_name().is_some_and(|n| super::is_written(&n.to_string_lossy()));
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut all: Vec<(String, PathBuf)> = entries
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e))
        .filter(|(name, e)| super::is_shown(name) && super::is_written(name) == text && !hidden(e) && e.file_type().is_ok_and(|t| !t.is_dir()))
        .map(|(name, e)| (name, e.path()))
        .collect();
    all.sort_by(|a, b| crate::media::library::natural(&a.0, &b.0));
    all.into_iter().map(|a| a.1).collect()
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::scratch::Scratch;

    #[test]
    #[ignore = "it is the other process of the tests here"]
    fn reads_as_the_other_process() {
        // Stands in for a file that takes the process over.
        match std::env::var("TOOLBOX_VIEW_WORKER").as_deref() {
            Ok("falls") => std::process::abort(),
            Ok("lies") => {
                println!("\n{{\"Frame\":[[4000000000,4000000000],1.0]}}");
                return;
            }
            _ => {}
        }
        serve();
    }

    pub fn wish(file: &Path, most: u32) -> Wish {
        Wish { file: file.into(), page: None, most }
    }

    fn png(folder: &Path, name: &str, [w, h]: [u32; 2]) -> PathBuf {
        let rgba: Vec<u8> = (0..w * h).flat_map(|n| [(n % w) as u8, (n / w) as u8, 7, 255]).collect();
        let file = folder.join(name);
        let mut encoder = png::Encoder::new(std::fs::File::create(&file).unwrap(), w, h);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header().unwrap().write_image_data(&rgba).unwrap();
        file
    }

    #[test]
    fn another_process_reads_the_picture() {
        let folder = Scratch::new("viewer worker");
        let file = png(&folder, "عکس.png", [200, 100]);
        let (head, image) = once(&wish(&file, 0), false).unwrap();
        assert_eq!((head.full, head.size, head.opaque, image.resolution()), ([200, 100], [200, 100], true, [200, 100]));
        assert_eq!(image.pixels()[3 * 200 + 5], Color32::from_rgb(5, 3, 7));
        let (head, _) = once(&wish(&file, 50), true).unwrap();
        assert_eq!((head.full, head.size), ([200, 100], [50, 25]));
        // It is read while another writes to it, and can be renamed and deleted meanwhile.
        let open = std::fs::OpenOptions::new().write(true).open(&file).unwrap();
        assert!(once(&wish(&file, 0), false).is_ok());
        drop(open);
        std::fs::write(folder.join("a.png"), "no picture").unwrap();
        std::fs::write(folder.join("b.png"), "").unwrap();
        std::fs::write(folder.join("c.txt"), "some words").unwrap();
        let why = |name: &str| once(&wish(&folder.join(name), 0), false).unwrap_err();
        assert_eq!([why("a.png"), why("b.png"), why("c.txt"), why("d.png")], [Trouble::Damaged, Trouble::Empty, Trouble::Unknown, Trouble::Missing]);
    }

    #[test]
    fn books_and_comics_have_a_face() {
        use crate::viewer::{comic, novel};
        let folder = Scratch::new("viewer novels");
        let red = comic::tests::png([40, 60], [255, 0, 0, 255]);
        let pdf = crate::viewer::pdf::tests::many(3);
        for (name, bytes) in [("a.epub", novel::tests::epub(false)), ("b.fb2", novel::tests::fb2(true)), ("c.mobi", novel::tests::mobi(0)), ("d.azw3", novel::tests::azw3()), ("e.cbz", comic::tests::zip(&[("1.png", &red)])), ("f.cbr", pdf), ("g.azw", novel::tests::mobi(1))] {
            let file = folder.join(name);
            std::fs::write(&file, bytes).unwrap();
            let seen = once(&wish(&file, 96), true);
            match name {
                "g.azw" => assert_eq!(seen.unwrap_err(), Trouble::Protected),
                "f.cbr" => assert!(seen.is_ok(), "it is a PDF whatever its name says"),
                "e.cbz" => assert_eq!(seen.unwrap().0.full, [40, 60]),
                _ => assert_eq!(seen.unwrap().0.full, [300, 450], "{name}"),
            }
        }
        // The same when it does not lie on the drive.
        assert_eq!(once_of(&novel::tests::epub(false), "a.epub", 96).unwrap().0.full, [300, 450]);
        assert_eq!(once_of(&comic::tests::zip(&[("1.png", &red)]), "a.cbz", 96).unwrap().0.full, [40, 60]);
        let mut worker = worker(false).unwrap();
        assert_eq!(worker.paper(&folder.join("f.cbr"), "").unwrap().comic, None);
    }

    #[test]
    fn large_ones_are_cut_into_parts() {
        let image = ColorImage::new([700, 300], (0..700 * 300).map(|n| Color32::from_rgb((n % 700) as u8, (n / 700) as u8, 0)).collect());
        let all = parts(image.clone(), 256);
        assert_eq!(all.len(), 6);
        let mut seen = vec![false; 700 * 300];
        for part in &all {
            let [w, h] = part.image.resolution();
            assert!(w <= 256 && h <= 256);
            for y in 0..h {
                for x in 0..w {
                    let at = (part.at[1] + y) * 700 + part.at[0] + x;
                    assert_eq!(part.image.pixels()[y * w + x], image.pixels()[at]);
                    seen[at] = true;
                }
            }
        }
        assert!(seen.iter().all(|s| *s));
        assert_eq!(parts(image, 700).len(), 1);
    }

    /// The process of its own does its work with few rights and in a job, which the system is asked about here.
    #[test]
    fn it_has_few_rights_and_limits() {
        use windows::Win32::Security::{GetSidSubAuthority, GetTokenInformation, TOKEN_MANDATORY_LABEL, TOKEN_QUERY, TokenIntegrityLevel};
        use windows::Win32::System::Threading::OpenProcessToken;
        let mut worker = Worker::new(false).unwrap();
        let level = || unsafe {
            let mut token = HANDLE::default();
            OpenProcessToken(HANDLE(worker.child.as_raw_handle()), TOKEN_QUERY, &mut token).unwrap();
            let (mut room, mut long) = ([0u64; 16], 0);
            GetTokenInformation(token, TokenIntegrityLevel, Some(room.as_mut_ptr().cast()), 128, &mut long).unwrap();
            let _ = CloseHandle(token);
            *GetSidSubAuthority((*room.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()).Label.Sid, 0)
        };
        let since = Instant::now();
        while level() != 4096 {
            assert!(since.elapsed() < Duration::from_secs(20), "it kept its rights");
            std::thread::sleep(Duration::from_millis(10));
        }
        let mut inside = windows::core::BOOL(0);
        unsafe { IsProcessInJob(HANDLE(worker.child.as_raw_handle()), Some(worker.job.0), &mut inside) }.unwrap();
        assert!(inside.as_bool());
        // It ends with its job.
        let Worker { child, job, .. } = &mut worker;
        *job = Arc::new(Job(HANDLE::default()));
        child.wait().unwrap();
    }

    fn with(word: &str) -> Result<(Head, ColorImage)> {
        let folder = Scratch::new(&format!("viewer {word}"));
        let file = png(&folder, "a.png", [2, 2]);
        let mut child = command().unwrap().env("TOOLBOX_VIEW_WORKER", word).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        let job = Arc::new(Job::around(&child).unwrap());
        let mut worker = Worker { to: child.stdin.take().unwrap(), from: BufReader::new(child.stdout.take().unwrap()), child, job };
        ask(&mut worker, &wish(&file, 0))
    }

    #[test]
    fn one_that_falls_or_lies_does_no_harm() {
        assert_eq!(with("falls").unwrap_err(), Trouble::Crashed);
        assert_eq!(with("lies").unwrap_err(), Trouble::Crashed);
    }

    #[test]
    fn a_picture_that_is_not_wanted_is_left() {
        let folder = Scratch::new("viewer runs");
        let file = png(&folder, "a.png", [64, 64]);
        for _ in 0..5 {
            drop(Run::start(wish(&file, 0), 4096, || {}));
        }
        let run = Run::start(wish(&file, 0), 4096, || {});
        let since = Instant::now();
        let answer = loop {
            if let Some(answer) = run.take() {
                break answer;
            }
            assert!(since.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(answer.unwrap().1.len(), 1);
        for name in ["b10.png", "b9.png", "c.txt", "d.CR2"] {
            std::fs::write(folder.join(name), "x").unwrap();
        }
        let names: Vec<_> = beside(&file).iter().map(|f| f.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["a.png", "b9.png", "b10.png", "d.CR2"]);
        assert_eq!(beside(&folder.join("c.txt")), [folder.join("c.txt")]);
        // Bytes that never were a file here.
        let bytes = std::fs::read(&file).unwrap();
        assert!(once_of(&bytes, "picture", 100).is_ok());
        assert_eq!(once_of(b"words", "picture", 100).unwrap_err(), Trouble::Unknown);
    }

    #[test]
    fn a_text_is_read_in_the_other_process() {
        use super::super::reader::{Answer, How, Want as Ask, Wish as As};
        let folder = Scratch::new("viewer writes");
        let file = folder.join("a.json");
        std::fs::write(&file, "{\"a\": \"سلام\",\n\"b\": 2}").unwrap();
        let mut one = worker(false).unwrap();
        let facts = one.writing(&file, &As::default()).unwrap();
        assert_eq!((facts.how, facts.coding.as_str(), facts.language.as_deref()), (How::Lines, "UTF-8", Some("JSON")));
        let Answer::Rows(rows) = one.answer(&Ask::Rows { from: 0, count: 9 }).unwrap() else { panic!() };
        assert_eq!(rows.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), ["{\"a\": \"سلام\",", "\"b\": 2}"]);
        assert!(matches!(one.answer(&Ask::Cells { from: 0, count: 1 }), Err(Trouble::Unknown)));
        assert!(matches!(one.answer(&Ask::Line(1)), Ok(Answer::Line(1))), "it goes on after a wish that makes no sense");
        std::fs::write(folder.join("b.txt"), "").unwrap();
        assert_eq!(worker(false).unwrap().writing(&folder.join("b.txt"), &As::default()).unwrap_err(), Trouble::Empty);
        assert_eq!(worker(false).unwrap().writing(&folder.join("c.txt"), &As::default()).unwrap_err(), Trouble::Missing);
    }
}
