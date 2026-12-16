//! Each piece of work on archives runs in a process of its own: this program, started without a
//! window. A damaged or hostile archive can then break that process, but never the window. The two
//! talk in lines of JSON. Passwords go only this way, never on a command line.

use super::make::{self, Changes, Convert};
use super::stream::lock;
use super::sums::{self, Sums};
use super::unpack::{self, Report};
use super::{Answer, Keys, Listing, Question, Result, Talk, Trouble, open::Archive};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

pub const WORD: &str = "--archive-worker";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Task {
    List { archive: PathBuf, keys: Keys },
    Unpack(unpack::Order),
    Make(make::Order),
    Change { archive: PathBuf, changes: Changes, keys: Keys },
    Convert(Convert),
    Repair { archive: PathBuf, keys: Keys },
    Test { archive: PathBuf, keys: Keys },
    SumsOf(Vec<PathBuf>),
    SumsInside { archive: PathBuf, items: Option<Vec<u32>>, keys: Keys },
}

impl Task {
    /// Where the passwords go that it may try.
    pub fn keys(&mut self) -> Option<&mut Keys> {
        match self {
            Self::Unpack(order) => Some(&mut order.keys),
            Self::Convert(order) => Some(&mut order.keys),
            Self::List { keys, .. } | Self::Change { keys, .. } | Self::Repair { keys, .. } | Self::Test { keys, .. } | Self::SumsInside { keys, .. } => Some(keys),
            Self::Make(_) | Self::SumsOf(_) => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Outcome {
    Listing(Box<Listing>),
    Report(Report),
    Sums(Vec<Sums>),
}

pub fn run(task: Task, talk: &Arc<dyn Talk>) -> Result<Outcome> {
    match task {
        Task::List { archive, keys } => Ok(Outcome::Listing(Box::new(Archive::open(&archive, &keys, talk)?.listing()?))),
        Task::Unpack(order) => unpack::unpack(&order, talk).map(Outcome::Report),
        Task::Make(order) => make::make(&order, talk).map(Outcome::Report),
        Task::Change { archive, changes, keys } => make::change(&archive, &changes, &keys, talk).map(Outcome::Report),
        Task::Convert(order) => make::convert(&order, talk).map(Outcome::Report),
        Task::Repair { archive, keys } => make::repair(&archive, &keys, talk).map(Outcome::Report),
        Task::Test { archive, keys } => unpack::test(&archive, &keys, talk).map(Outcome::Report),
        Task::SumsOf(files) => sums::of_files(&files, talk).map(Outcome::Sums),
        Task::SumsInside { archive, items, keys } => sums::inside(&archive, items.as_deref(), &keys, talk).map(Outcome::Sums),
    }
}

#[derive(Debug, Serialize, Deserialize)]
enum Say {
    Progress { done: u64, all: u64, at: String },
    Ask(Question),
    Done(Result<Outcome>),
}

#[derive(Debug, Serialize, Deserialize)]
enum Hear {
    Pause,
    GoOn,
    Stop,
    Answer(Answer),
}

// --- In the process that works ---

#[derive(Default)]
struct Heard {
    paused: bool,
    stop: bool,
    answer: Option<Answer>,
}

struct Line {
    heard: Mutex<Heard>,
    signal: Condvar,
    told: Mutex<(Instant, String)>,
}

fn say(what: &Say) {
    let mut line = serde_json::to_vec(what).unwrap_or_default();
    line.push(b'\n');
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(&line).and_then(|()| out.flush());
}

impl Talk for Line {
    fn goes_on(&self) -> bool {
        let mut heard = lock(&self.heard);
        while heard.paused && !heard.stop {
            heard = self.signal.wait(heard).unwrap_or_else(|e| e.into_inner());
        }
        !heard.stop
    }

    fn progress(&self, done: u64, all: u64) {
        let mut told = lock(&self.told);
        if told.0.elapsed() >= Duration::from_millis(100) {
            told.0 = Instant::now();
            say(&Say::Progress { done, all, at: told.1.clone() });
        }
    }

    fn at(&self, name: &str) {
        let mut told = lock(&self.told);
        told.1.clear();
        told.1.push_str(name);
    }

    fn ask(&self, what: Question) -> Answer {
        lock(&self.heard).answer = None;
        say(&Say::Ask(what));
        let mut heard = lock(&self.heard);
        loop {
            if heard.stop {
                return Answer::No;
            }
            if let Some(answer) = heard.answer.take() {
                return answer;
            }
            heard = self.signal.wait(heard).unwrap_or_else(|e| e.into_inner());
        }
    }
}

/// The whole life of such a process: one task.
pub fn serve() {
    crate::win::keep_own_pipes();
    let mut lines = BufReader::new(std::io::stdin()).lines();
    let Some(task) = lines.next().and_then(|l| serde_json::from_str::<Task>(&l.ok()?).ok()) else { return };
    let line = Arc::new(Line { heard: Mutex::default(), signal: Condvar::new(), told: Mutex::new((Instant::now(), String::new())) });
    let ear = line.clone();
    std::thread::spawn(move || {
        for said in lines.map_while(|l| l.ok()) {
            let mut heard = lock(&ear.heard);
            match serde_json::from_str(&said) {
                Ok(Hear::Pause) => heard.paused = true,
                Ok(Hear::GoOn) => heard.paused = false,
                Ok(Hear::Stop) => heard.stop = true,
                Ok(Hear::Answer(answer)) => heard.answer = Some(answer),
                Err(_) => {}
            }
            drop(heard);
            ear.signal.notify_all();
        }
        // The window is gone. What is half done is put away, and then this ends, too.
        lock(&ear.heard).stop = true;
        ear.signal.notify_all();
        std::thread::sleep(Duration::from_secs(20));
        std::process::exit(1);
    });
    let talk: Arc<dyn Talk> = line;
    // Whatever somebody else wrote before ends here.
    println!();
    say(&Say::Done(run(task, &talk)));
}

// --- In the window ---

/// What is known of the work at this moment.
#[derive(Clone, Debug, Default)]
pub struct Live {
    pub done: u64,
    pub all: u64,
    pub at: String,
    pub question: Option<Question>,
    pub outcome: Option<Result<Outcome>>,
}

struct Shared {
    live: Mutex<Live>,
    to: Mutex<Option<ChildStdin>>,
    child: Mutex<Option<Child>>,
}

/// Work in another process. It stops when this is dropped.
pub struct Run(Arc<Shared>);

fn command() -> std::io::Result<Command> {
    let mut command = Command::new(std::env::current_exe()?);
    #[cfg(not(test))]
    command.arg(WORD);
    #[cfg(test)]
    command.args(["archives::worker::tests::works_as_the_other_process", "--exact", "--ignored", "--nocapture", "--test-threads=1"]);
    Ok(command)
}

impl Run {
    /// `wake` is called whenever there is something new.
    pub fn start(task: &Task, wake: impl Fn() + Send + 'static) -> Self {
        const NO_WINDOW: u32 = 0x0800_0000;
        /// Everything else on the computer goes before it.
        const BELOW_NORMAL: u32 = 0x4000;
        let shared = Arc::new(Shared { live: Mutex::default(), to: Mutex::new(None), child: Mutex::new(None) });
        let spawn = || -> std::io::Result<Child> {
            let mut child = command()?.creation_flags(NO_WINDOW | BELOW_NORMAL).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
            let mut to = child.stdin.take().ok_or(std::io::ErrorKind::BrokenPipe)?;
            let mut line = serde_json::to_vec(task)?;
            line.push(b'\n');
            to.write_all(&line)?;
            *lock(&shared.to) = Some(to);
            Ok(child)
        };
        match spawn() {
            Ok(mut child) => {
                let out = child.stdout.take();
                *lock(&shared.child) = Some(child);
                let shared = shared.clone();
                std::thread::spawn(move || {
                    let lines = out.map(|o| BufReader::new(o).split(b'\n'));
                    for line in lines.into_iter().flatten().map_while(|l| l.ok()) {
                        // A long list takes a while, for which the window is not to wait.
                        let said = serde_json::from_slice(&line);
                        let mut live = lock(&shared.live);
                        match said {
                            Ok(Say::Progress { done, all, at }) => (live.done, live.all, live.at) = (done, all, at),
                            Ok(Say::Ask(question)) => live.question = Some(question),
                            Ok(Say::Done(outcome)) => live.outcome = Some(outcome),
                            Err(_) => continue,
                        }
                        drop(live);
                        wake();
                    }
                    if let Some(mut child) = lock(&shared.child).take() {
                        let _ = child.wait();
                    }
                    lock(&shared.live).outcome.get_or_insert(Err(Trouble::Crashed));
                    wake();
                });
            }
            Err(e) => {
                lock(&shared.live).outcome = Some(Err(Trouble::of(&e)));
                wake();
            }
        }
        Self(shared)
    }

    pub fn live(&self) -> Live {
        lock(&self.0.live).clone()
    }

    /// Looks at what is known, or takes it, without copying a long list.
    pub fn look<T>(&self, look: impl FnOnce(&mut Live) -> T) -> T {
        look(&mut lock(&self.0.live))
    }

    fn tell(&self, what: &Hear) {
        if let (Some(to), Ok(mut line)) = (&mut *lock(&self.0.to), serde_json::to_vec(what)) {
            line.push(b'\n');
            let _ = to.write_all(&line);
        }
    }

    pub fn pause(&self) {
        self.tell(&Hear::Pause);
    }

    pub fn go_on(&self) {
        self.tell(&Hear::GoOn);
    }

    /// It puts away what is half done, and then says that it was stopped.
    pub fn stop(&self) {
        self.tell(&Hear::Stop);
    }

    pub fn answer(&self, answer: Answer) {
        lock(&self.0.live).question = None;
        self.tell(&Hear::Answer(answer));
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        // The other process sees that nobody listens any more.
        *lock(&self.0.to) = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archives::make::{Kind, Making};
    use crate::archives::Same;
    use crate::scratch::Scratch;

    #[test]
    #[ignore = "it is the other process of the tests here"]
    fn works_as_the_other_process() {
        serve();
    }

    fn wait(run: &Run, until: impl Fn(&Live) -> bool) -> Live {
        let since = Instant::now();
        loop {
            let live = run.live();
            if until(&live) {
                return live;
            }
            assert!(since.elapsed() < Duration::from_secs(30), "{live:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn another_process_does_the_work() {
        let folder = Scratch::new("archive worker");
        std::fs::write(folder.join("a.txt"), "hello").unwrap();
        let making = Making { password: Some("گذر".into()), ..Making::default() };
        let refused = Making { kind: Kind::Zip, ..making.clone() }.mended();
        let order = |to: &str, sources: Vec<PathBuf>, making: Making| Task::Make(make::Order { to: folder.join(to), sources, making, same: Same::Ask, delete_after: false, test: false });
        let run = Run::start(&order("a.7z", vec![folder.join("a.txt")], making), || {});
        let outcome = wait(&run, |l| l.outcome.is_some()).outcome;
        assert!(matches!(&outcome, Some(Ok(Outcome::Report(r))) if r.files == 1), "{outcome:?}");
        let run = Run::start(&order("b.zip", vec![folder.join("a.txt")], refused), || {});
        assert!(matches!(wait(&run, |l| l.outcome.is_some()).outcome, Some(Err(Trouble::Windows(why))) if why.contains("7z")));
        assert!(!folder.join("b.zip").exists());
        // It asks, and gets its answer.
        let task = Task::SumsInside { archive: folder.join("a.7z"), items: None, keys: Keys::default() };
        let run = Run::start(&task, || {});
        assert!(matches!(wait(&run, |l| l.question.is_some()).question, Some(Question::Password { again: false, .. })));
        run.answer(Answer::Password("گذر".into()));
        let Some(Ok(Outcome::Sums(sums))) = wait(&run, |l| l.outcome.is_some()).outcome else { panic!() };
        assert_eq!((sums[0].size, sums[0].crc.as_str(), sums[0].md5.as_str()), (5, "3610a686", "5d41402abc4b2a76b9719d911017c592"));
        assert_eq!(sums[0].sha256, "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824");

        // Paused it stands still, stopped it leaves nothing.
        let large = folder.join("large.bin");
        let mut seed = 1u64;
        let noise: Vec<u8> = (0..6 << 20).flat_map(|_| { seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1); ((seed >> 32) as u32).to_le_bytes() }).collect();
        std::fs::write(&large, noise).unwrap();
        let run = Run::start(&order("large.7z", vec![large.clone()], Making { level: 9, threads: Some(1), ..Making::default() }), || {});
        wait(&run, |l| l.done > 0);
        run.pause();
        std::thread::sleep(Duration::from_millis(400));
        let before = run.live().done;
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(run.live().done, before);
        run.go_on();
        wait(&run, |l| l.done > before || l.outcome.is_some());
        run.stop();
        assert_eq!(wait(&run, |l| l.outcome.is_some()).outcome, Some(Err(Trouble::Stopped)));
        // The window goes away in the middle.
        let run = Run::start(&order("gone.7z", vec![large], Making { level: 9, threads: Some(1), ..Making::default() }), || {});
        wait(&run, |l| l.done > 0);
        drop(run);
        let since = Instant::now();
        let names = || std::fs::read_dir(&*folder).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.contains("large.7z") || n.contains("gone.7z")).collect::<Vec<_>>();
        while !names().is_empty() {
            assert!(since.elapsed() < Duration::from_secs(15), "{:?}", names());
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}
