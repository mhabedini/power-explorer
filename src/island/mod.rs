//! The Island: a small live pill at the top of the screen, or wherever it was pulled, see `docs/design/island.md`. It is a program of
//! its own, so that it goes on when the window is closed, and so small that it may run all day.

pub mod drop;
mod face;
pub mod media;
mod paint;
mod place;
mod spotify;
mod state;
mod window;

pub use state::{Load, Loads, Packs};
pub use window::{picture, reload, run, tour};

use crate::downloads::ended::{self, Said, Teller};
use crate::downloads::{State, View};
use crate::{places, win};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub on: bool,
    /// It opens only when it is clicked, not when it is pointed at.
    pub by_click: bool,
    /// It stays in full over windows that reach its edge of the screen.
    pub above: bool,
    /// How far it was pulled from the middle of the screen, in ten thousandths of its width.
    pub aside: i32,
    /// How far it was pulled down, in ten thousandths: 0 hangs on the upper edge, 10,000 on the lower one.
    pub down: i32,
    /// The screen that it was pulled to, see `place::Screen`. 0 is the main one.
    pub screen: u64,
}

const RUN: &str = r"Microsoft\Windows\CurrentVersion\Run";
const RUN_NAME: &str = "Windows Toolbox Island";

impl Settings {
    fn file() -> PathBuf {
        places::data().join("island-settings.json")
    }

    pub fn load() -> Self {
        std::fs::read_to_string(Self::file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    /// Saves them, and lets the Island know.
    pub fn keep(self) {
        if let Ok(text) = serde_json::to_string(&self) {
            let _ = places::write_safely(&Self::file(), text.as_bytes());
        }
        window::reload();
    }
}

/// Turns it on or off, now and with Windows.
pub fn turn(on: bool) {
    Settings { on, ..Settings::load() }.keep();
    if !places::is_apart() {
        let exe = std::env::current_exe().unwrap_or_default();
        let command = format!("\"{}\" --island", exe.display());
        win::set_own_string(RUN, RUN_NAME, on.then_some(&command));
    }
    if on { start() } else { window::end() }
}

/// Starts it when it is turned on and does not run, as after an update.
pub fn start() {
    if Settings::load().on && !window::runs() {
        let _ = crate::search::things::own(&["--island"]);
    }
}

/// Takes out what Windows was told, for when the program is removed.
pub fn forget_in_windows() {
    win::set_own_string(RUN, RUN_NAME, None);
}

/// What the main window tells the Island.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Told {
    Loads(Loads),
    /// A download is complete: its name, where it is, and how many files it was.
    Finished(String, PathBuf, usize),
    /// The work on archives in the main window, which is 0, or in the small one of this process.
    Packs(u32, Packs),
    /// An archive is done: what was done, its name, and what it opens.
    Packed(String, String, PathBuf),
    /// So many of this name have failed.
    Failed(String, usize),
}

/// Shows that a download is complete. False when there is no Island, or it is not to be seen now.
pub fn finished(said: &Said) -> bool {
    window::tell(&Told::Finished(said.name.clone(), said.file.clone(), said.files))
}

/// Shows that the work on an archive is done. False as with `finished`.
pub fn archive_done(what: &str, name: &str, file: &std::path::Path) -> bool {
    window::tell(&Told::Packed(what.into(), name.into(), file.into()))
}

/// Shows the work on archives of a window. False as with `finished`.
pub fn tell_packs(window: u32, packs: &Packs) -> bool {
    window::tell(&Told::Packs(window, packs.clone()))
}

/// A speed that follows the real one without jumping, as it is read at a glance.
fn calm(shown: u64, now: u64) -> u64 {
    let next = (shown * 7 + now * 3) / 10;
    // One that stands still comes to nothing.
    if now == 0 && next < 20_000 { 0 } else { next }
}

/// Tells the Island about the downloads for as long as the program runs. Only the first window does,
/// also one that became it later.
pub fn feed() {
    let mut feeder = Feeder::default();
    let mut looked = Instant::now();
    let mut teller = Teller::default();
    let mut packs: Option<Packs> = None;
    loop {
        std::thread::sleep(Duration::from_secs(1));
        for said in teller.step(ended::take(), &crate::downloads::manager().view(), Instant::now()) {
            // The thread of the window knows the language, and whether the Island is there.
            crate::tray::ask(crate::tray::Ask::Done(said));
        }
        // The Island asks for the window of whoever tells it something, so that comes first.
        if crate::tray::is_guest() || crate::tray::handle().is_none() {
            (feeder, packs) = (Feeder::default(), None);
            continue;
        }
        // It may have ended by itself.
        if looked.elapsed() > Duration::from_secs(30) {
            looked = Instant::now();
            start();
        }
        let now = Packs::of(&crate::archives::queue::desk().rows());
        if packs.as_ref() != Some(&now) && (now.count > 0 || packs.as_ref().is_some_and(|p| p.count > 0)) {
            packs = tell_packs(0, &now).then_some(now);
        }
        // Another window that became the first one has another list than before.
        feeder.step(crate::downloads::manager().view(), window::runs, window::tell);
    }
}

/// What the Island was told.
#[derive(Default)]
struct Feeder {
    before: Option<Arc<View>>,
    /// `None` when it has to be told anew.
    told: Option<Loads>,
    there: bool,
    ran: HashSet<String>,
}

impl Feeder {
    fn step(&mut self, view: Arc<View>, runs: impl Fn() -> bool, tell: impl Fn(&Told) -> bool) {
        // While nothing is downloaded the view stays the same one, and there is nothing to do.
        let same = self.before.as_ref().is_some_and(|b| Arc::ptr_eq(b, &view));
        if same && self.there && self.told.is_some() && !view.is_busy() {
            // It may have been started anew meanwhile.
            self.there = runs();
            return;
        }
        let was = std::mem::replace(&mut self.there, runs());
        self.before = Some(view.clone());
        if !self.there {
            self.told = None;
            return;
        }
        let mut failed: Vec<(String, usize)> = Vec::new();
        for row in &view.rows {
            if row.state.runs() {
                self.ran.insert(row.id.clone());
            } else if self.ran.remove(&row.id) && row.state == State::Failed && !row.from_player {
                let name = if row.group.is_empty() { &row.name } else { &row.group };
                match failed.iter_mut().find(|f| f.0 == *name) {
                    Some(f) => f.1 += 1,
                    None => failed.push((name.clone(), 1)),
                }
            }
        }
        for (name, files) in failed {
            tell(&Told::Failed(name, files));
        }
        let mut loads = Loads::of(&view);
        if let Some(told) = self.told.as_ref().filter(|t| t.running > 0 && loads.running > 0) {
            loads.down = calm(told.down, loads.down);
            for load in &mut loads.each {
                if let Some(before) = told.each.iter().find(|l| l.name == load.name) {
                    load.down = calm(before.down, load.down);
                }
            }
        }
        if !was || self.told.as_ref() != Some(&loads) {
            // What did not arrive is told again.
            self.told = tell(&Told::Loads(loads.clone())).then_some(loads);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::downloads::Row;
    use std::cell::{Cell, RefCell};

    #[test]
    fn a_removed_download_leaves_the_island_also_when_a_message_is_lost() {
        let paused = Arc::new(View { rows: vec![Row { id: "a".into(), name: "Film".into(), state: State::Paused, ..Default::default() }], ..Default::default() });
        let (empty, arrives, shown) = (Arc::new(View::default()), Cell::new(true), RefCell::new(Loads::default()));
        let mut feeder = Feeder::default();
        let mut step = |view: &Arc<View>| {
            feeder.step(view.clone(), || true, |told| {
                if let (true, Told::Loads(loads)) = (arrives.get(), told) {
                    *shown.borrow_mut() = loads.clone();
                }
                arrives.get()
            });
        };
        step(&paused);
        assert_eq!((shown.borrow().paused, shown.borrow().name.as_str()), (1, "Film"));
        arrives.set(false);
        step(&empty);
        assert_eq!(shown.borrow().paused, 1);
        arrives.set(true);
        // The list did not change since, but the Island does not know it yet.
        step(&empty);
        assert_eq!(*shown.borrow(), Loads::default());
    }

    #[test]
    fn every_running_download_is_told_but_not_one_that_nobody_has() {
        let row = |name: &str, state, have, size| Row { id: name.into(), name: name.into(), state, have, size, ..Default::default() };
        let rows = vec![row("a", State::Downloading, 50, Some(200)), row("b", State::Looking, 0, None), row("c", State::Starting, 0, None), row("d", State::Paused, 1, Some(2))];
        let loads = Loads::of(&View { rows, ..Default::default() });
        let each: Vec<_> = loads.each.iter().map(|l| (l.name.as_str(), l.share)).collect();
        assert_eq!((loads.running, loads.paused, each), (2, 1, vec![("a", Some(0.25)), ("c", None)]));
    }

    #[test]
    fn a_download_that_nobody_gives_any_more_says_so() {
        let row = |name: &str, group: &str, state| Row { id: name.into(), name: name.into(), group: group.into(), state, have: 50, size: Some(200), ..Default::default() };
        let of = |rows: Vec<Row>| Loads::of(&View { rows, ..Default::default() });
        let alone = of(vec![row("a", "", State::Looking)]);
        assert!(alone.looking && alone.each[0].looking && alone.running == 1);
        let both = of(vec![row("a", "", State::Looking), row("b", "", State::Downloading), row("c", "Trip", State::Looking), row("d", "Trip", State::Downloading)]);
        assert_eq!((both.looking, both.each.iter().map(|l| l.looking).collect::<Vec<_>>()), (false, vec![true, false, false]));
        assert!(!of(vec![row("a", "", State::Paused)]).looking && !Loads::default().looking);
    }

    #[test]
    fn a_group_is_one_thing() {
        let row = |n: usize, group: &str, state, have| Row { id: n.to_string(), name: n.to_string(), group: group.into(), state, done: state == State::Finished, have, size: Some(100), down: 5, ..Default::default() };
        let mut rows = vec![row(1, "Trip", State::Finished, 100), row(2, "Trip", State::Finished, 100), row(3, "Trip", State::Downloading, 50), row(4, "Trip", State::Downloading, 50)];
        rows.extend([row(5, "Trip", State::Waiting, 0), row(6, "", State::Downloading, 10), row(7, "Old", State::Finished, 100)]);
        let loads = Loads::of(&View { rows, ..Default::default() });
        let each: Vec<_> = loads.each.iter().map(|l| (l.name.as_str(), l.files, l.share, l.down)).collect();
        assert_eq!((loads.running, each), (2, vec![("Trip", Some((2, 5)), Some(0.6), 15), ("6", None, Some(0.1), 5)]));
    }

    #[test]
    fn a_shown_speed_is_calm_and_ends_at_nothing() {
        assert!(calm(1_000_000, 0) > 600_000, "a short gap is not shown as a stop");
        let settle = |from: u64, now: u64| (0..60).fold(from, |shown, _| calm(shown, now));
        assert_eq!(settle(50_000_000, 0), 0);
        assert!(settle(0, 1_000_000).abs_diff(1_000_000) < 1_000);
    }
}
