//! The list of work on archives: what waits, what runs, and what came of it.

use super::settings::{Kept, kept};
use super::stream::lock;
use super::sums::Sums;
use super::unpack::Report;
use super::worker::{Outcome, Run, Task};
use super::{Answer, Question, Result, Trouble};
use crate::win;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum What {
    Unpack,
    Make,
    Change,
    Convert,
    Repair,
    Test,
    Sums,
}

impl What {
    fn of(task: &Task) -> Self {
        match task {
            Task::Unpack(_) | Task::List { .. } => Self::Unpack,
            Task::Make(_) => Self::Make,
            Task::Change { .. } => Self::Change,
            Task::Convert(_) => Self::Convert,
            Task::Repair { .. } => Self::Repair,
            Task::Test { .. } => Self::Test,
            Task::SumsOf(_) | Task::SumsInside { .. } => Self::Sums,
        }
    }

    /// While it runs.
    pub fn name(self) -> &'static str {
        match self {
            Self::Unpack => "Unpacking",
            Self::Make => "Packing",
            Self::Change => "Changing",
            Self::Convert => "Converting",
            Self::Repair => "Repairing",
            Self::Test => "Testing",
            Self::Sums => "Counting checksums",
        }
    }

    /// Once it is done.
    pub fn done(self) -> &'static str {
        match self {
            Self::Unpack => "Unpacked",
            Self::Make => "Packed",
            Self::Change => "Changed",
            Self::Convert => "Converted",
            Self::Repair => "Repaired",
            Self::Test => "Tested",
            Self::Sums => "Checksums",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    Waits,
    Works,
    Paused,
    /// It needs an answer.
    Asks,
    Stopping,
    Done,
    /// It is done, but something was wrong.
    Warned,
    Failed,
    Stopped,
}

impl State {
    pub fn is_over(self) -> bool {
        matches!(self, Self::Done | Self::Warned | Self::Failed | Self::Stopped)
    }
}

/// One line of the list.
#[derive(Clone, Debug)]
pub struct Row {
    pub id: u64,
    pub what: What,
    /// The name of the archive.
    pub name: String,
    pub path: PathBuf,
    pub state: State,
    pub done: u64,
    pub all: u64,
    /// The file that is worked on now.
    pub at: String,
    /// Bytes a second, where the work is counted in bytes.
    pub speed: Option<f64>,
    /// Seconds.
    pub left: Option<u64>,
    pub question: Option<Question>,
    pub report: Option<Report>,
    pub sums: Vec<Sums>,
    pub trouble: Option<Trouble>,
    /// The password that opened it, when it is not saved yet.
    pub new_password: Option<String>,
    /// It began by itself, after a download.
    pub by_itself: bool,
}

impl Row {
    pub fn share(&self) -> f32 {
        match self.state {
            State::Done | State::Warned => 1.0,
            _ if self.all == 0 => 0.0,
            _ => (self.done as f64 / self.all as f64).clamp(0.0, 1.0) as f32,
        }
    }
}

/// What happens when it went well.
#[derive(Clone, Copy, Debug, Default)]
pub struct After {
    /// Shows the folder.
    pub show: bool,
    /// The archive goes to the Recycle Bin.
    pub recycle: bool,
    pub by_itself: bool,
}

struct Job {
    row: Row,
    /// Until it starts.
    task: Option<Task>,
    run: Option<Run>,
    after: After,
    /// How far it was, and when.
    seen: Vec<(Instant, u64)>,
    /// Whether progress is counted in bytes.
    bytes: bool,
    parts: Vec<PathBuf>,
}

#[derive(Default)]
struct Inner {
    jobs: Vec<Job>,
    last: u64,
    /// Told to those who opened an archive that has changed.
    changed: Vec<PathBuf>,
}

pub struct Desk {
    kept: &'static Kept,
    inner: Mutex<Inner>,
    signal: Condvar,
    /// Opening folders and the like. Not in tests.
    quiet: bool,
}

pub fn desk() -> &'static Desk {
    static DESK: OnceLock<&'static Desk> = OnceLock::new();
    DESK.get_or_init(|| Desk::start(kept(), cfg!(test) || crate::places::is_apart()))
}

fn title(task: &Task) -> PathBuf {
    match task {
        Task::Unpack(order) => order.archive.clone(),
        Task::Make(order) => order.to.clone(),
        Task::Convert(order) => order.archive.clone(),
        Task::List { archive, .. } | Task::Change { archive, .. } | Task::Repair { archive, .. } | Task::Test { archive, .. } | Task::SumsInside { archive, .. } => archive.clone(),
        Task::SumsOf(files) => files.first().cloned().unwrap_or_default(),
    }
}

impl Desk {
    fn start(kept: &'static Kept, quiet: bool) -> &'static Self {
        let desk: &'static Self = Box::leak(Box::new(Self { kept, inner: Mutex::default(), signal: Condvar::new(), quiet }));
        std::thread::Builder::new().name("archives".into()).spawn(move || desk.work()).expect("Windows gives threads");
        desk
    }

    // --- For the pages ---

    pub fn add(&self, task: Task, after: After) -> u64 {
        let path = title(&task);
        let mut inner = lock(&self.inner);
        inner.last += 1;
        let row = Row {
            id: inner.last,
            what: What::of(&task),
            name: path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
            path,
            state: State::Waits,
            done: 0,
            all: 0,
            at: String::new(),
            speed: None,
            left: None,
            question: None,
            report: None,
            sums: Vec::new(),
            trouble: None,
            new_password: None,
            by_itself: after.by_itself,
        };
        let id = row.id;
        let bytes = match &task {
            Task::Make(order) => order.making.kind != super::make::Kind::Rar,
            Task::Convert(_) | Task::Repair { .. } => false,
            _ => true,
        };
        inner.jobs.push(Job { row, task: Some(task), run: None, after, seen: Vec::new(), bytes, parts: Vec::new() });
        self.signal.notify_all();
        id
    }

    pub fn rows(&self) -> Vec<Row> {
        lock(&self.inner).jobs.iter().map(|j| j.row.clone()).collect()
    }

    #[cfg(test)]
    fn row(&self, id: u64) -> Option<Row> {
        lock(&self.inner).jobs.iter().find(|j| j.row.id == id).map(|j| j.row.clone())
    }

    /// Something runs, so the computer is not to sleep.
    pub fn is_busy(&self) -> bool {
        lock(&self.inner).jobs.iter().any(|j| matches!(j.row.state, State::Works | State::Waits | State::Stopping))
    }

    /// Something would be lost if the program ended.
    pub fn has_open(&self) -> usize {
        lock(&self.inner).jobs.iter().filter(|j| !j.row.state.is_over()).count()
    }

    fn with(&self, id: u64, how: impl FnOnce(&mut Job)) {
        if let Some(job) = lock(&self.inner).jobs.iter_mut().find(|j| j.row.id == id) {
            how(job);
        }
        self.signal.notify_all();
    }

    pub fn pause(&self, id: u64) {
        self.with(id, |job| {
            if let (State::Works, Some(run)) = (job.row.state, &job.run) {
                run.pause();
                job.row.state = State::Paused;
                (job.row.speed, job.row.left) = (None, None);
            }
        });
    }

    pub fn go_on(&self, id: u64) {
        self.with(id, |job| {
            if let (State::Paused, Some(run)) = (job.row.state, &job.run) {
                run.go_on();
                job.row.state = State::Works;
                job.seen.clear();
            }
        });
    }

    pub fn pause_all(&self) {
        self.rows().iter().for_each(|r| self.pause(r.id));
    }

    pub fn go_on_all(&self) {
        self.rows().iter().for_each(|r| self.go_on(r.id));
    }

    pub fn stop(&self, id: u64) {
        self.with(id, |job| match (&job.run, job.row.state) {
            (_, state) if state.is_over() => {}
            (Some(run), _) => {
                run.stop();
                (job.row.state, job.row.question) = (State::Stopping, None);
            }
            (None, _) => (job.row.state, job.task) = (State::Stopped, None),
        });
    }

    pub fn answer(&self, id: u64, answer: Answer) {
        self.with(id, |job| {
            if let (State::Asks, Some(run)) = (job.row.state, &job.run) {
                run.answer(answer);
                (job.row.state, job.row.question) = (State::Works, None);
                job.seen.clear();
            }
        });
    }

    /// Takes one that is over off the list.
    pub fn remove(&self, id: u64) {
        lock(&self.inner).jobs.retain(|j| j.row.id != id || !j.row.state.is_over());
    }

    pub fn clear(&self) {
        lock(&self.inner).jobs.retain(|j| !j.row.state.is_over());
    }

    pub fn password_is_saved(&self, id: u64) {
        self.with(id, |job| job.row.new_password = None);
    }

    /// The archives that were changed since this was asked last.
    pub fn changed(&self) -> Vec<PathBuf> {
        std::mem::take(&mut lock(&self.inner).changed)
    }

    /// For pictures of the page.
    pub fn show_made_up(&self, rows: Vec<Row>) {
        let mut inner = lock(&self.inner);
        inner.last += 1000;
        inner.jobs = rows.into_iter().map(|row| Job { row, task: None, run: None, after: After::default(), seen: Vec::new(), bytes: true, parts: Vec::new() }).collect();
    }

    // --- The thread ---

    fn work(&'static self) {
        let mut inner = lock(&self.inner);
        loop {
            let mut ended = Vec::new();
            for job in &mut inner.jobs {
                ended.extend(self.look(job));
            }
            for path in ended {
                inner.changed.push(path);
            }
            self.begin(&mut inner);
            let busy = inner.jobs.iter().any(|j| j.run.is_some());
            inner = if busy {
                self.signal.wait_timeout(inner, Duration::from_millis(100)).unwrap_or_else(|e| e.into_inner()).0
            } else {
                self.signal.wait(inner).unwrap_or_else(|e| e.into_inner())
            };
        }
    }

    fn begin(&self, inner: &mut Inner) {
        let most = self.kept.settings().at_once;
        loop {
            // One that waits for an answer or is paused does not hold up the others.
            let running = inner.jobs.iter().filter(|j| matches!(j.row.state, State::Works | State::Stopping)).count();
            let busy: Vec<PathBuf> = inner.jobs.iter().filter(|j| j.run.is_some()).map(|j| j.row.path.clone()).collect();
            // Two never change the same archive.
            let Some(job) = inner.jobs.iter_mut().find(|j| j.task.is_some() && !busy.contains(&j.row.path)).filter(|_| running < most) else { return };
            let Some(mut task) = job.task.take() else { return };
            if let Some(keys) = task.keys() {
                keys.saved = self.kept.passwords();
            }
            job.parts = match &task {
                Task::Unpack(order) if job.after.recycle => super::open::parts_of(&order.archive),
                _ => Vec::new(),
            };
            job.run = Some(Run::start(&task, || {
                desk_wake();
            }));
            job.row.state = State::Works;
        }
    }

    /// Takes in what the other process said. Gives the archive that was changed.
    fn look(&self, job: &mut Job) -> Option<PathBuf> {
        let live = job.run.as_ref()?.live();
        let row = &mut job.row;
        (row.done, row.all, row.at) = (live.done, live.all, live.at);
        if let Some(outcome) = live.outcome {
            job.run = None;
            (row.speed, row.left, row.question) = (None, None, None);
            return self.ended(job, outcome);
        }
        if live.question.is_some() && matches!(row.state, State::Works | State::Paused) {
            row.state = State::Asks;
            row.question = live.question;
            (row.speed, row.left) = (None, None);
        }
        if row.state == State::Works && row.done > 0 {
            let now = Instant::now();
            // Of the last seconds, so that it follows and yet does not jump.
            job.seen.retain(|(at, _)| now.duration_since(*at) < Duration::from_secs(8));
            job.seen.push((now, row.done));
            let (at, done) = job.seen[0];
            let time = now.duration_since(at).as_secs_f64();
            if time > 0.7 && row.done > done {
                let speed = (row.done - done) as f64 / time;
                row.speed = job.bytes.then_some(speed);
                row.left = (row.all > row.done).then(|| ((row.all - row.done) as f64 / speed).ceil() as u64);
            }
        }
        None
    }

    fn ended(&self, job: &mut Job, outcome: Result<Outcome>) -> Option<PathBuf> {
        let row = &mut job.row;
        match outcome {
            Ok(Outcome::Report(report)) => {
                row.state = if report.bad.is_empty() && report.left_out.is_empty() { State::Done } else { State::Warned };
                if row.what != What::Make {
                    row.new_password = report.password.clone().filter(|p| !self.kept.has_password(p));
                }
                let went_well = report.bad.is_empty();
                if job.after.recycle && went_well && report.skipped == 0 && report.left_out.is_empty() && report.files > 0 {
                    let parts: Vec<String> = job.parts.iter().map(|p| p.to_string_lossy().into_owned()).collect();
                    if let Err(e) = win::recycle(&parts) {
                        (row.state, row.trouble) = (State::Warned, Some(Trouble::Windows(e)));
                    }
                }
                if job.after.show && !self.quiet && report.files + report.copied > 0 {
                    let to = report.to.clone();
                    SHOWS.fetch_add(1, Relaxed);
                    std::thread::spawn(move || {
                        let to = to.to_string_lossy();
                        let _ = crate::explorer::reveal(&to);
                        SHOWS.fetch_sub(1, Relaxed);
                    });
                }
                row.report = Some(report);
            }
            Ok(Outcome::Sums(sums)) => (row.state, row.sums) = (State::Done, sums),
            Ok(Outcome::Listing(_)) => row.state = State::Done,
            Err(Trouble::Stopped) => row.state = State::Stopped,
            Err(trouble) => (row.state, row.trouble) = (State::Failed, Some(trouble)),
        }
        desk_wake();
        matches!(row.what, What::Change | What::Make).then(|| row.path.clone())
    }
}

/// Folders that are being shown right now.
static SHOWS: AtomicUsize = AtomicUsize::new(0);

/// Waits until they are, before the program ends.
pub fn shown() {
    let since = Instant::now();
    while SHOWS.load(Relaxed) > 0 && since.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn desk_wake() {
    crate::tray::wake();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archives::make::{Changes, Making, Order};
    use crate::archives::{Keys, Same, unpack};
    use crate::scratch::Scratch;

    fn wait(id: u64, until: impl Fn(&Row) -> bool) -> Row {
        let since = Instant::now();
        loop {
            let row = desk().row(id).unwrap();
            if until(&row) {
                return row;
            }
            assert!(since.elapsed() < Duration::from_secs(30), "{row:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn one_after_the_other() {
        let folder = Scratch::new("archive queue");
        std::fs::write(folder.join("a.txt"), "hello").unwrap();
        let archive = folder.join("a.7z");
        let make = Task::Make(Order { to: archive.clone(), sources: vec![folder.join("a.txt")], making: Making { password: Some("pw".into()), ..Making::default() }, same: Same::Ask, delete_after: false, test: true });
        let change = Task::Change { archive: archive.clone(), changes: Changes { new_folders: vec!["new".into()], ..Changes::default() }, keys: Keys { given: Some("pw".into()), saved: vec![] } };
        let unpack = Task::Unpack(unpack::Order { archive: archive.clone(), to: folder.join("out"), items: None, base: String::new(), own_folder: false, same: Same::Ask, keep_damaged: false, keys: Keys::default() });
        // Given at once, though each needs the one before.
        let made = desk().add(make, After::default());
        let changed = desk().add(change, After::default());
        let unpacked = desk().add(unpack.clone(), After::default());
        let refused = desk().add(unpack, After::default());
        assert_eq!(wait(made, |r| r.state.is_over()).state, State::Done);
        assert_eq!(wait(changed, |r| r.state.is_over()).state, State::Done);
        assert!(wait(unpacked, |r| r.state == State::Asks).question.is_some());
        desk().answer(unpacked, Answer::Password("pw".into()));
        let row = wait(unpacked, |r| r.state.is_over());
        assert_eq!((row.state, row.new_password.as_deref()), (State::Done, Some("pw")));
        assert!(folder.join("out").join("new").is_dir());
        assert_eq!(std::fs::read(folder.join("out").join("a.txt")).unwrap(), b"hello");
        assert!(desk().changed().contains(&archive));
        wait(refused, |r| r.state == State::Asks);
        desk().stop(refused);
        assert_eq!(wait(refused, |r| r.state.is_over()).state, State::Stopped);
        // From here on it is found without a question.
        assert!(kept().save_password("test", "pw"));
        let test = desk().add(Task::Test { archive, keys: Keys::default() }, After::default());
        let row = wait(test, |r| r.state.is_over());
        assert_eq!((row.state, row.new_password, row.report.unwrap().files), (State::Done, None, 1));
        desk().clear();
        assert!([made, changed, unpacked, refused, test].iter().all(|id| desk().row(*id).is_none()));
    }
}
