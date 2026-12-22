//! An open text, as the window sees it: parts of it are asked for, and come when they are ready. A process of its own reads
//! it, see `worker`.

use super::reader::{Answer, Facts, Want, Wish};
use super::worker::{Job, lock, prepare, worker};
use super::{Result, Trouble, kind};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};

/// A file beside this one that a page speaks of. Never one of another computer or drive.
pub fn beside(file: &Path, link: &str) -> Option<PathBuf> {
    let plain = super::web::from_address(link.split(['#', '?']).next()?.trim());
    let odd = |c: char| c.is_control() || matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|');
    if plain.is_empty() || plain.starts_with(['/', '\\']) || plain.contains(odd) {
        return None;
    }
    Some(file.parent()?.join(plain.replace('/', "\\")))
}

/// A file that is no larger. One in the cloud is not fetched for this.
fn is_here(file: &Path, largest: u64) -> Option<std::fs::Metadata> {
    use std::os::windows::fs::MetadataExt;
    /// It is not here, or comes only when it is opened.
    const FAR: u32 = 0x1000 | 0x4_0000 | 0x40_0000;
    file.metadata().ok().filter(|m| m.is_file() && m.len() <= largest && m.file_attributes() & FAR == 0)
}

/// Opens what belongs to a model: pictures, colours and numbers, and nothing else.
fn parts_beside(file: &Path, names: &[String]) -> Vec<Option<std::fs::File>> {
    names.iter().map(|name| {
        let name = name.replace('\\', "/");
        // Many name the folder of whoever made it. Then it may lie right here.
        let last = name.rsplit('/').next()?;
        let mut all = [beside(file, &name), beside(file, last), Some(file.with_file_name(last)).filter(|_| !last.contains(':') && last != "..")].into_iter().flatten();
        let found = all.find(|f| super::model::may_be_part(&f.to_string_lossy()) && is_here(f, super::reader::BESIDE).is_some())?;
        std::fs::File::open(found).ok()
    }).collect()
}

/// Styles that lie beside a page, as they say how it looks.
fn sheets_beside(file: &Path, names: &[String]) -> Vec<String> {
    const LARGEST: u64 = 2 << 20;
    names.iter().map(|name| {
        let beside = beside(file, name).filter(|b| kind::ending(&b.to_string_lossy()) == "css")?;
        let known = is_here(&beside, LARGEST)?;
        let bytes = std::fs::read(beside).ok().filter(|b| b.len() as u64 <= LARGEST.max(known.len()))?;
        Some(String::from_utf8_lossy(&bytes).into_owned())
    }).map(Option::unwrap_or_default).collect()
}

pub enum Came {
    /// It is open, or why not.
    Open(Result<Facts>),
    Answer(Want, Result<Answer>),
}

#[derive(Default)]
struct State {
    wants: VecDeque<Want>,
    doing: Option<Want>,
    came: Vec<Came>,
    job: Option<Arc<Job>>,
    gone: bool,
}

/// When this is dropped, nothing more is done for it.
pub struct Writing {
    state: Arc<(Mutex<State>, Condvar)>,
}

impl Writing {
    /// `wake` is called whenever something came.
    pub fn open(file: PathBuf, wish: Wish, wake: impl Fn() + Send + 'static) -> Self {
        let state: Arc<(Mutex<State>, Condvar)> = Arc::default();
        let mine = state.clone();
        std::thread::spawn(move || serve(&mine, &file, &wish, &wake));
        Self { state }
    }

    /// Asks for it, unless it is on its way already. What is in view goes `first`.
    pub fn ask(&self, want: Want, first: bool) {
        let mut state = lock(&self.state.0);
        if state.doing.as_ref() == Some(&want) || state.came.iter().any(|c| matches!(c, Came::Answer(w, _) if *w == want)) {
            return;
        }
        state.wants.retain(|w| *w != want);
        if first { state.wants.push_front(want) } else { state.wants.push_back(want) }
        drop(state);
        self.state.1.notify_one();
    }

    /// Leaves out what is not wanted any more.
    pub fn keep(&self, wanted: impl Fn(&Want) -> bool) {
        lock(&self.state.0).wants.retain(wanted);
    }

    pub fn take(&self) -> Vec<Came> {
        std::mem::take(&mut lock(&self.state.0).came)
    }
}

impl Drop for Writing {
    fn drop(&mut self) {
        let mut state = lock(&self.state.0);
        state.gone = true;
        if let Some(job) = state.job.take() {
            job.end();
        }
        drop(state);
        self.state.1.notify_one();
    }
}

fn serve((state, bell): &(Mutex<State>, Condvar), file: &std::path::Path, wish: &Wish, wake: &dyn Fn()) {
    let tell = |what: Came| {
        let mut state = lock(state);
        state.doing = None;
        state.came.push(what);
        drop(state);
        wake();
    };
    let begun = worker(false).and_then(|mut one| {
        {
            let mut state = lock(state);
            if state.gone {
                return Err(Trouble::Crashed);
            }
            state.job = Some(one.job.clone());
        }
        one.writing(file, wish).map(|facts| (one, facts))
    });
    let mut one = match begun {
        Ok((one, facts)) => {
            tell(Came::Open(Ok(facts)));
            one
        }
        Err(why) => return tell(Came::Open(Err(why))),
    };
    prepare();
    loop {
        let want = {
            let mut now = lock(state);
            loop {
                if now.gone {
                    return;
                }
                if let Some(want) = now.wants.pop_front() {
                    now.doing = Some(want.clone());
                    break want;
                }
                now = bell.wait(now).unwrap_or_else(|e| e.into_inner());
            }
        };
        let mut answer = one.answer(&want);
        if let Ok(Answer::Needs(names)) = &answer {
            answer = one.answer(&Want::Given(sheets_beside(file, names)));
        }
        // A list of colours may name pictures, so that it asks more than once, but not without end.
        for _ in 0..4 {
            let Ok(Answer::Files(names)) = &answer else { break };
            let files: Vec<_> = parts_beside(file, names).into_iter().map(|f| f.and_then(|f| one.give(&f).ok())).collect();
            answer = one.answer(&Want::Handed(files));
        }
        let lost = matches!(answer, Err(Trouble::Crashed | Trouble::TooLong));
        tell(Came::Answer(want, answer));
        if lost {
            return;
        }
    }
}
