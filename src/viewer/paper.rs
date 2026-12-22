//! An open PDF, as the window sees it: pages are asked for, and come when they are ready. A process of its own reads it,
//! see `worker`. When a page brings that down, another one goes on with the next page.

use super::pdf::{MOST_PAGES, Plan};
use super::worker::{Job, Page, Want, Worker, lock, prepare, worker};
use super::{Result, Trouble};
use eframe::egui::ColorImage;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

pub enum Answer {
    /// It is open, or why not. A second time when the file is another one by now.
    Plan(Result<Plan>),
    Drawn(Want, Result<ColorImage>),
    Read(u32, Result<Page>),
}

#[derive(Default)]
struct State {
    /// The most wanted first.
    wants: Vec<Want>,
    doing: Option<Want>,
    answers: Vec<Answer>,
    job: Option<Arc<Job>>,
    gone: bool,
}

/// When this is dropped, nothing more is done for it.
pub struct Paper {
    state: Arc<(Mutex<State>, Condvar)>,
}

impl Paper {
    /// `wake` is called whenever there is an answer.
    pub fn open(file: PathBuf, password: String, wake: impl Fn() + Send + 'static) -> Self {
        let state: Arc<(Mutex<State>, Condvar)> = Arc::default();
        let mine = state.clone();
        std::thread::spawn(move || serve(&mine, &file, &password, &wake));
        Self { state }
    }

    /// What is wanted from now on, the most wanted first. What was asked for before and is not in it is left.
    pub fn want(&self, wants: Vec<Want>) {
        let mut state = lock(&self.state.0);
        let there = |w: &Want| {
            state.doing.as_ref() == Some(w)
                || state.answers.iter().any(|a| match (a, w) {
                    (Answer::Drawn(done, _), w) => done == w,
                    (Answer::Read(done, _), Want::Read(page)) => done == page,
                    _ => false,
                })
        };
        let wants: Vec<Want> = wants.into_iter().filter(|w| !there(w)).collect();
        let any = !wants.is_empty();
        state.wants = wants;
        drop(state);
        if any {
            self.state.1.notify_one();
        }
    }

    pub fn take(&self) -> Vec<Answer> {
        std::mem::take(&mut lock(&self.state.0).answers)
    }
}

impl Drop for Paper {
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

/// Opens the file in a new process, or in the one that waits.
fn begin(state: &Mutex<State>, file: &std::path::Path, password: &str) -> Result<(Worker, Plan)> {
    let mut one = worker(false)?;
    {
        let mut state = lock(state);
        if state.gone {
            return Err(Trouble::Crashed);
        }
        state.job = Some(one.job.clone());
    }
    let plan = one.paper(file, password)?;
    let good = |p: &[f32; 2]| p.iter().all(|n| n.is_finite() && (1.0..=200_000.0).contains(n));
    if plan.pages.is_empty() || plan.pages.len() > MOST_PAGES || !plan.pages.iter().all(good) { Err(Trouble::Crashed) } else { Ok((one, plan)) }
}

/// All pages as pictures, one after the other, whose longer sides have `most` points. For threads beside the window.
pub fn pictures(file: &std::path::Path, password: &str, most: f32, mut each: impl FnMut(u32, ColorImage) -> std::result::Result<(), String>) -> std::result::Result<(), String> {
    let mut one = worker(false).map_err(|why| why.text())?;
    let plan = one.paper(file, password).map_err(|why| why.text())?;
    for (page, size) in (0..).zip(&plan.pages) {
        let whole = super::pdf::points(*size, most);
        let image = one.draw(&Want::Draw { page, whole, part: [0, 0, whole[0], whole[1]] }).map_err(|why| why.text())?;
        each(page, image)?;
    }
    Ok(())
}

fn serve((state, bell): &(Mutex<State>, Condvar), file: &std::path::Path, password: &str, wake: &dyn Fn()) {
    /// Unused for so long, it gives back its memory. The next want opens the file again.
    const REST: Duration = Duration::from_secs(90);
    let tell = |answer: Answer| {
        let mut state = lock(state);
        state.doing = None;
        state.answers.push(answer);
        drop(state);
        wake();
    };
    let (mut open, known) = match begin(state, file, password) {
        Ok((one, plan)) => {
            tell(Answer::Plan(Ok(plan.clone())));
            (Some(one), plan)
        }
        Err(why) => return tell(Answer::Plan(Err(why))),
    };
    prepare();
    loop {
        let want = {
            let mut now = lock(state);
            loop {
                if now.gone {
                    return;
                }
                if !now.wants.is_empty() {
                    let want = now.wants.remove(0);
                    now.doing = Some(want);
                    break want;
                }
                if open.is_none() {
                    now = bell.wait(now).unwrap_or_else(|e| e.into_inner());
                    continue;
                }
                let (back, late) = bell.wait_timeout(now, REST).unwrap_or_else(|e| e.into_inner());
                now = back;
                if late.timed_out() && now.wants.is_empty() {
                    now.job = None;
                    open = None;
                }
            }
        };
        let mut one = match open.take() {
            Some(one) => one,
            None => match begin(state, file, password) {
                Ok((one, plan)) if plan == known => one,
                // Somebody wrote another file in its place. Whoever shows it begins anew.
                Ok((_, plan)) => return tell(Answer::Plan(Ok(plan))),
                Err(why) => return tell(Answer::Plan(Err(why))),
            },
        };
        let (answer, lost) = match want {
            Want::Draw { .. } => {
                let made = one.draw(&want);
                let lost = matches!(made, Err(Trouble::Crashed | Trouble::TooLong));
                (Answer::Drawn(want, made), lost)
            }
            Want::Read(page) => {
                let read = one.page(page);
                let lost = matches!(read, Err(Trouble::Crashed | Trouble::TooLong));
                (Answer::Read(page, read), lost)
            }
        };
        if !lost {
            open = Some(one);
        }
        tell(answer);
    }
}
