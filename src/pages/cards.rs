//! Two cards in the corner of the window, each once and only while the program is being used. The first helps to turn on what many
//! people want and few find: folders that open here in place of File Explorer, and the Island. The second asks for a star on
//! GitHub. A card comes back only to somebody who chose "Later".

use super::explorer::settings;
use super::{contact, update};
use crate::explorer::stand_in;
use crate::icons::Icon;
use crate::job::Later;
use crate::model::Status;
use crate::{fluent, island, places, ui, win};
use eframe::egui::{self, Ui, vec2};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// So many seconds the program was used before each card comes, all times together.
const HELP: u64 = 2 * 60;
const STAR: u64 = 5 * 60;
/// No card comes right after the program was opened, nor soon after another one.
const CALM: Duration = Duration::from_secs(60);
const BETWEEN: Duration = Duration::from_secs(3 * 60);
/// "Later" is so many seconds later.
const LATER: u64 = 3 * 24 * 60 * 60;
/// Somebody who touched neither the mouse nor the keys for longer than this does something else.
const PAUSE: Duration = Duration::from_secs(10);
/// How much of the use may be forgotten when the program ends.
const STEP: u64 = 30;

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Which {
    Help,
    Star,
}

/// What is remembered of a card.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Card {
    done: bool,
    /// Not before this time, in seconds since 1970.
    from: u64,
}

impl Card {
    /// A clock that was set back must not keep it away for years.
    fn is_due(&self, now: u64) -> bool {
        !self.done && (now >= self.from || self.from - now > LATER)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    /// For how many seconds the program was used, until all cards had their time.
    used: u64,
    help: Card,
    star: Card,
}

impl Kept {
    fn file() -> PathBuf {
        places::data().join("cards.json")
    }

    fn load() -> Self {
        std::fs::read_to_string(Self::file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    /// Whether it could be written. Without that a card would come again and again.
    fn save(&self) -> bool {
        serde_json::to_vec(self).is_ok_and(|text| places::write_safely(&Self::file(), &text).is_ok())
    }

    fn card(&mut self, which: Which) -> &mut Card {
        match which {
            Which::Help => &mut self.help,
            Which::Star => &mut self.star,
        }
    }

    fn next(&self, now: u64) -> Option<Which> {
        if self.used >= HELP && self.help.is_due(now) {
            return Some(Which::Help);
        }
        (self.used >= STAR && self.star.is_due(now)).then_some(Which::Star)
    }
}

/// The time in which somebody really uses the window. Of a pause only the beginning counts.
#[derive(Default)]
struct Use {
    last: Option<Instant>,
    /// Since the program was opened.
    all: Duration,
    /// Not written down yet.
    new: Duration,
}

impl Use {
    fn touched(&mut self, now: Instant) {
        if let Some(last) = self.last {
            let time = now.saturating_duration_since(last).min(PAUSE);
            self.all += time;
            self.new += time;
        }
        self.last = Some(now);
    }
}

/// What the first card can turn on: folders that open here, and the Island.
type Two = [bool; 2];

#[derive(Default)]
pub struct Page {
    kept: Option<Kept>,
    using: Use,
    /// No card before the program was used for so long since it was opened.
    rest: Option<Duration>,
    open: Option<Which>,
    /// What was on when it was looked up for the first card. Only the rest is offered.
    found: Later<Option<Two>>,
    on: Two,
    trouble: Option<String>,
    tour: usize,
}

/// Somebody who went to the page of the program by himself is not asked for a star any more.
pub fn no_star() {
    let mut kept = Kept::load();
    if !kept.star.done {
        kept.star.done = true;
        kept.save();
    }
}

impl Page {
    /// `quiet` is while something else has the attention: a film, or a new version.
    /// True when folders open somewhere else now than before.
    pub fn show(&mut self, ctx: &egui::Context, quiet: bool) -> bool {
        if self.open.is_none() {
            self.open = self.due(ctx, quiet);
        }
        let mut turned = false;
        if let Some(which) = self.open.filter(|_| !quiet) {
            update::corner(ctx, "card", if which == Which::Help { 420.0 } else { 340.0 }, |ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                match which {
                    Which::Help => turned = self.help(ui),
                    Which::Star => self.star(ui),
                }
            });
        }
        turned
    }

    /// The card whose time has come. It is written down before it is seen, so that it cannot come twice.
    fn due(&mut self, ctx: &egui::Context, quiet: bool) -> Option<Which> {
        let kept = self.kept.get_or_insert_with(Kept::load);
        if kept.help.done && kept.star.done {
            return None;
        }
        // Only what is done in this window counts, and a card comes only then.
        let (busy, held) = ctx.input(|i| (i.focused && !i.events.is_empty(), i.pointer.any_down()));
        if !busy {
            return None;
        }
        self.using.touched(Instant::now());
        if kept.used < STAR {
            let new = self.using.new.as_secs();
            if new >= STEP || [HELP, STAR].iter().any(|at| kept.used < *at && kept.used + new >= *at) {
                // Another window may have shown one.
                let file = Kept::load();
                *kept = Kept { used: file.used.max(kept.used) + new, ..file };
                self.using.new = Duration::ZERO;
                kept.save();
            }
        }
        // Not in the middle of a word or a drag.
        if quiet || held || self.using.all < self.rest.unwrap_or(CALM) || ctx.egui_wants_keyboard_input() {
            return None;
        }
        kept.next(now())?;
        *kept = Kept::load();
        let which = kept.next(now())?;
        if which == Which::Help {
            let Some(found) = *self.found.get() else {
                self.found.look(ctx, || Some([stand_in::is_on(), island::Settings::load().on]));
                return None;
            };
            self.on = found;
            if found == [true; 2] || !crate::update::is_installed() {
                // Nothing to offer: a copy that was not installed must not take the place of anything.
                kept.help.done = true;
                kept.save();
                return None;
            }
        }
        kept.card(which).done = true;
        kept.save().then_some(which)
    }

    fn close(&mut self) {
        self.open = None;
        self.rest = Some(self.using.all + BETWEEN);
    }

    fn later(&mut self, which: Which) {
        if self.tour == 0 {
            let mut kept = Kept::load();
            *kept.card(which) = Card { done: false, from: now() + LATER };
            kept.save();
            self.kept = Some(kept);
        }
        self.found = Later::default();
        self.close();
    }

    fn help(&mut self, ui: &mut Ui) -> bool {
        let before = (*self.found.get()).unwrap_or_default();
        update::head(ui, 40.0, "Make Power Explorer yours", 16.0, "You can change this at any time.");
        ui.add_space(6.0);
        let mut turned = false;
        if !before[0] {
            let title = "Use this in place of File Explorer";
            let note = "Folders and drives open here, also with Windows+E.";
            if ui::setting(ui, Some(Icon::AppFiles), title, note, 60.0, |ui| fluent::switch(ui, &mut self.on[0], title)) {
                let on = self.on[0];
                // A program that is kept apart for a test leaves Windows alone.
                self.trouble = if places::is_apart() { None } else { settings::done(move || stand_in::turn(on)) };
                self.on[0] = on && self.trouble.is_none();
                turned = true;
            }
        }
        if !before[1] {
            let title = "Show the Island";
            let note = "A small live bar on your screen. It grows when something happens.";
            if ui::setting(ui, Some(Icon::AppIsland), title, note, 60.0, |ui| fluent::switch(ui, &mut self.on[1], title)) {
                let on = self.on[1];
                if !places::is_apart() {
                    std::thread::spawn(move || island::turn(on));
                }
            }
        }
        if let Some(why) = &self.trouble {
            ui::notice(ui, Status::Warn, why);
        }
        ui.add_space(8.0);
        ui.allocate_ui_with_layout(vec2(ui.available_width(), 32.0), ui::from_far(), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if self.on != before {
                if ui::primary(ui, "Done").clicked() {
                    self.close();
                }
            } else {
                self.not_now(ui, Which::Help);
            }
        });
        turned
    }

    fn star(&mut self, ui: &mut Ui) {
        update::head(ui, 40.0, "Do you like Power Explorer?", 16.0, "It is free and open source.");
        ui.add_space(6.0);
        ui::paragraph(ui, "A star on GitHub helps others find it.");
        ui.add_space(8.0);
        ui.allocate_ui_with_layout(vec2(ui.available_width(), 32.0), ui::from_far(), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if ui::primary(ui, "Give it a star").clicked() {
                std::thread::spawn(|| win::with_shell(|| win::shell_open(contact::CODE)));
                self.close();
            }
            self.not_now(ui, Which::Star);
        });
    }

    fn not_now(&mut self, ui: &mut Ui, which: Which) {
        if ui::secondary(ui, "Later").clicked() {
            self.later(which);
        }
        ui.with_layout(ui::from_near(), |ui| {
            if ui::quiet(ui, None, "No, thanks", "").clicked() {
                self.close();
            }
        });
    }

    /// For the picture tour: the first card, the same with one thing turned on, and the second one. Nothing is remembered.
    pub fn tour_step(&mut self) {
        self.tour += 1;
        self.on = [self.tour == 2, false];
        self.open = Some(if self.tour < 3 { Which::Help } else { Which::Star });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000;

    #[test]
    fn only_real_use_counts() {
        let mut using = Use::default();
        let start = Instant::now();
        // A minute with something every second, an hour away, and a second more.
        for s in (0..=60).chain([3660, 3661]) {
            using.touched(start + Duration::from_secs(s));
        }
        assert_eq!(using.new, Duration::from_secs(60) + PAUSE + Duration::from_secs(1));
        assert_eq!(using.all, using.new);
    }

    #[test]
    fn each_card_comes_once_and_one_after_the_other() {
        let mut kept = Kept { used: HELP - 1, ..Kept::default() };
        assert_eq!(kept.next(NOW), None);
        kept.used = HELP;
        assert_eq!(kept.next(NOW), Some(Which::Help));
        kept.card(Which::Help).done = true;
        assert_eq!(kept.next(NOW), None);
        kept.used = STAR;
        assert_eq!(kept.next(NOW), Some(Which::Star));
        kept.card(Which::Star).done = true;
        let again: Kept = serde_json::from_str(&serde_json::to_string(&kept).unwrap()).unwrap();
        assert!(again == kept && again.next(NOW + 100 * LATER).is_none());
    }

    #[test]
    fn later_is_some_days_later() {
        let card = Card { done: false, from: NOW + LATER };
        assert!(!card.is_due(NOW) && !card.is_due(NOW + LATER - 1) && card.is_due(NOW + LATER));
        // The clock was set back by a year.
        assert!(card.is_due(NOW - 365 * 24 * 60 * 60));
        // The other card does not wait for it.
        assert_eq!(Kept { used: STAR, help: card, star: Card::default() }.next(NOW), Some(Which::Star));
    }
}
