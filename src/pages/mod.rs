//! One page per check. The shell in `app.rs` draws the frame around them.

pub mod archives;
mod auto;
mod body;
mod camera;
pub mod downloads;
pub mod explorer;
pub mod files;
pub mod island;
mod keyboard;
mod load;
pub mod player;
mod ports;
mod screen;
pub mod search;
mod sound;
mod touch;
pub mod contact;
pub mod cards;
pub mod update;
pub mod viewer;
pub mod wallpaper;
mod wireless;

use crate::i18n::tr;
use crate::icons::Icon;
use crate::model::{Outcome, Purpose, Results, Status, TestId};
use crate::prefs::Prefs;
use crate::probe::Probe;
use crate::ui;
pub use crate::ui::small;
use eframe::egui::{self, Ui};
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Nav {
    /// A tab with folders. It begins at a Home of its own.
    Files,
    /// The launcher: a tile for each app.
    Home,
    Overview,
    /// The first two steps of the guided check, which are not checks themselves.
    Prepare,
    Automatic,
    Test(TestId),
    Report,
    Settings,
    /// The apps beside the check of the computer.
    Space,
    Music,
    Video,
    Downloads,
    Archives,
    Viewer,
    Search,
    Island,
    Wallpaper,
}

impl Nav {
    /// The page that a word of the command line opens.
    pub fn of(word: &str) -> Self {
        match word {
            "music" => Nav::Music,
            "video" => Nav::Video,
            "downloads" => Nav::Downloads,
            "archives" => Nav::Archives,
            "viewer" => Nav::Viewer,
            // The last two are the apps it was made from.
            "space" | "big" | "copies" => Nav::Space,
            "check" => Nav::Overview,
            "search" => Nav::Search,
            "island" => Nav::Island,
            "wallpaper" => Nav::Wallpaper,
            "apps" => Nav::Home,
            _ => Nav::Files,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Nav::Files => "Files",
            Nav::Home => "All apps",
            Nav::Overview => "Overview",
            Nav::Prepare => "Get ready",
            Nav::Automatic => "Automatic checks",
            Nav::Test(id) => id.name(),
            Nav::Space => "Free up space",
            Nav::Music => "Music player",
            Nav::Video => "Video player",
            Nav::Downloads => "Download manager",
            Nav::Archives => "Archives",
            Nav::Viewer => "Viewer",
            Nav::Search => "Search",
            Nav::Island => "Island",
            Nav::Wallpaper => "Wallpapers",
            Nav::Report => "Report",
            Nav::Settings => "Settings",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Nav::Files => Icon::AppFiles,
            Nav::Home => Icon::Logo,
            Nav::Overview => Icon::Home,
            Nav::Prepare => Icon::Guide,
            Nav::Automatic => Icon::Automatic,
            Nav::Test(id) => id.icon(),
            Nav::Space => Icon::AppSpace,
            Nav::Music => Icon::AppMusic,
            Nav::Video => Icon::AppVideo,
            Nav::Downloads => Icon::AppDownloads,
            Nav::Archives => Icon::AppArchives,
            Nav::Viewer => Icon::AppViewer,
            Nav::Search => Icon::AppSearch,
            Nav::Island => Icon::AppIsland,
            Nav::Wallpaper => Icon::AppWallpaper,
            Nav::Report => Icon::Report,
            Nav::Settings => Icon::Settings,
        }
    }

    /// The icon of the app that the page belongs to, for its tab and for the search bar.
    pub fn app_icon(self) -> Icon {
        if self.in_check() { Icon::AppCheck } else { self.icon() }
    }

    /// The name of the app that the page belongs to.
    pub fn app_name(self) -> &'static str {
        if self.in_check() { "PC check" } else { self.name() }
    }

    /// A page of the PC check, which has the list of checks at its side.
    pub fn in_check(self) -> bool {
        matches!(self, Nav::Overview | Nav::Prepare | Nav::Automatic | Nav::Test(_) | Nav::Report)
    }
}

/// The guided check, in the order that disturbs the running checks least: closing the lid and
/// opening the BIOS belong to Body, so that comes last.
pub fn steps() -> Vec<Nav> {
    use TestId::*;
    let mut steps = vec![Nav::Prepare, Nav::Automatic];
    steps.extend([Screen, Keyboard, Touchpad, Touchscreen, Speakers, Microphone, Camera, Wireless, Ports, Body].map(Nav::Test));
    steps.retain(|s| *s != Nav::Test(Touchscreen) || touch::fingers() > 0);
    steps.push(Nav::Report);
    steps
}

/// Things a page asks the shell to do.
pub enum Command {
    Go(Nav),
    StartGuide,
    /// What the computer is checked for. The page asks for it first.
    Check(Purpose),
    LeaveGuide,
    CheckEverything,
    StopRun,
    SetPrefs(Prefs),
    RestartAsAdmin,
}

pub struct Cx<'a> {
    pub results: &'a mut Results,
    pub probes: &'a BTreeMap<TestId, Probe>,
    pub admin: bool,
    /// The load test that is running, if any. Two at once would spoil both.
    pub busy: Option<TestId>,
    /// Checks that are running or will run by themselves.
    pub pending: &'a [TestId],
    /// Where the guided check leads to from here, while it is on.
    pub guide: Option<Way>,
    pub commands: &'a mut Vec<Command>,
}

#[derive(Clone, Copy)]
pub struct Way {
    pub back: Option<Nav>,
    pub next: Option<Nav>,
}

/// What a hands-on page noticed, used to fill in the result when the buyer decides.
#[derive(Default)]
pub struct Evidence {
    /// Something was actually tried on this page.
    pub tried: bool,
    pub good: String,
    pub problems: Vec<String>,
    pub details: Vec<(String, String)>,
}

pub trait Page {
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx);

    /// Called every frame, also while another page is open.
    fn tick(&mut self, _cx: &mut Cx) {}
    fn enter(&mut self, _ctx: &egui::Context) {}
    fn leave(&mut self) {}

    /// Starts the page's main action, for the automatic checks and the tour.
    fn start(&mut self) {}
    /// Ends what `start` began, early.
    fn stop(&mut self) {}
    fn running(&self) -> bool {
        false
    }

    /// While true, the page covers the whole screen through `show_fullscreen`.
    fn fullscreen(&self) -> bool {
        false
    }
    fn show_fullscreen(&mut self, _ui: &mut Ui) {}

    /// False for pages that need the scroll wheel for themselves.
    fn scrolls(&self) -> bool {
        true
    }

    /// `Some` on pages where the buyer decides, which adds the decision buttons.
    fn evidence(&self) -> Option<Evidence> {
        None
    }
}

pub fn all() -> BTreeMap<TestId, Box<dyn Page>> {
    TestId::all()
        .map(|id| {
            let page: Box<dyn Page> = match id {
                TestId::Specs => Box::new(auto::Specs),
                TestId::Battery => Box::new(auto::BatteryPage::default()),
                TestId::Storage => Box::new(auto::Storage),
                TestId::Ownership => Box::new(auto::Ownership),
                TestId::Screen => Box::new(screen::Screen::default()),
                TestId::Keyboard => Box::new(keyboard::Keyboard::default()),
                TestId::Touchpad => Box::new(touch::Touchpad::default()),
                TestId::Touchscreen => Box::new(touch::Touchscreen::default()),
                TestId::Speakers => Box::new(sound::Speakers::default()),
                TestId::Microphone => Box::new(sound::Microphone::default()),
                TestId::Camera => Box::new(camera::Camera::default()),
                TestId::Ports => Box::new(ports::Ports::default()),
                TestId::Wireless => Box::new(wireless::Wireless::default()),
                TestId::Body => Box::new(body::Body::default()),
                TestId::Processor | TestId::Graphics | TestId::Memory | TestId::DriveSpeed => {
                    Box::new(load::Load::new(id))
                }
            };
            (id, page)
        })
        .collect()
}

/// The check to suggest after this one: the next without a result, wrapping round. Those that
/// run by themselves are left out.
pub fn next_open(results: &Results, after: Option<TestId>, pending: &[TestId]) -> Option<TestId> {
    let ids: Vec<_> = TestId::all().collect();
    let start = after.and_then(|id| ids.iter().position(|i| *i == id)).map_or(0, |i| i + 1);
    (0..ids.len())
        .map(|n| ids[(start + n) % ids.len()])
        .find(|id| results.status(*id).is_none() && !pending.contains(id))
}

/// The bar under a check: the result so far, a note, and the buttons that settle it.
/// `detour` is the step to return to when the guide is on but does not lead through this page.
pub fn footer(ui: &mut Ui, id: TestId, evidence: Option<Evidence>, detour: Option<Nav>, cx: &mut Cx) {
    let open = next_open(cx.results, Some(id), cx.pending).filter(|n| *n != id);
    let current = cx.results.outcomes.get(&id).cloned();
    if let Some(o) = &current {
        ui::notice(ui, o.status, &o.summary);
    } else if let Some(why) = cx.results.open.get(&id) {
        ui::notice(ui, Status::Skipped, why);
    }
    if current.as_ref().is_some_and(|o| matches!(o.status, Status::Warn | Status::Fail)) {
        let note = cx.results.notes.entry(id).or_default();
        ui.add(
            egui::TextEdit::singleline(note)
                .hint_text(tr("Add a note for the report"))
                .align(egui::Align2([ui::near(), egui::Align::Center]))
                .margin(egui::Margin::symmetric(10, 7))
                .desired_width(f32::INFINITY),
        );
    }
    let onward = match cx.guide {
        Some(way) => way.next,
        None => detour.or(open.map(Nav::Test)),
    };
    // After a self-test that found nothing wrong, the buyer's own judgement comes first.
    let fine = current.as_ref().is_none_or(|o| o.status == Status::Pass);
    let lead = fine && !cx.results.by_hand.contains(&id);
    let leading = lead && evidence.as_ref().is_some_and(|e| e.tried);
    ui.horizontal(|ui| {
        if let Some(back) = cx.guide.and_then(|way| way.back)
            && ui::secondary(ui, "Back").clicked()
        {
            cx.commands.push(Command::Go(back));
        }
        if let Some(e) = evidence {
            let lead = lead && e.tried;
            let finish = |status, summary: String, details: Vec<_>| Outcome { status, summary, details };
            let works = if lead { ui::primary(ui, "It works") } else { ui::secondary(ui, "It works") };
            if works.clicked() {
                // Faults ticked on the page win over the button.
                let (status, text) = if e.problems.is_empty() {
                    (Status::Pass, e.good.clone())
                } else {
                    (Status::Warn, e.problems.join(" "))
                };
                // A ticked fault that was already judged serious stays serious.
                let judged = current.as_ref().is_some_and(|o| o.status == Status::Fail);
                if status == Status::Pass || !judged {
                    cx.results.decide(id, finish(status, text, e.details.clone()));
                }
                if status == Status::Pass && let Some(next) = onward {
                    cx.commands.push(Command::Go(next));
                }
            }
            if ui::secondary(ui, "It has a problem").clicked() {
                let text = if e.problems.is_empty() {
                    format!("{} has a problem.", id.name())
                } else {
                    e.problems.join(" ")
                };
                cx.results.decide(id, finish(Status::Fail, text, e.details));
            }
            if ui::secondary(ui, "Skip").clicked() {
                let text = "Not tested, or not on this computer.".to_owned();
                cx.results.decide(id, finish(Status::Skipped, text, Vec::new()));
                if let Some(next) = onward {
                    cx.commands.push(Command::Go(next));
                }
            }
        }
        let settled = current.is_some() && cx.busy != Some(id);
        if settled || detour.is_some() {
            let next = onward.unwrap_or(if cx.pending.is_empty() { Nav::Report } else { Nav::Overview });
            let text = match detour {
                Some(step) => format!("Back to the guide: {}", step.name()),
                None => format!("Next: {}", next.name()),
            };
            ui.with_layout(ui::from_far(), |ui| {
                let go = if leading { ui::secondary(ui, &text) } else { ui::primary(ui, &text) };
                if go.clicked() {
                    cx.commands.push(Command::Go(next));
                }
            });
        }
    });
}

/// Lets the buyer tick faults they can see. The ticked ones become the finding.
#[derive(Default)]
pub struct Faults(Vec<bool>);

impl Faults {
    pub fn show(&mut self, ui: &mut Ui, options: &[&str]) {
        self.0.resize(options.len(), false);
        for (on, text) in self.0.iter_mut().zip(options) {
            ui::check(ui, on, text);
        }
    }

    pub fn ticked(&self, options: &[&str]) -> Vec<String> {
        self.0
            .iter()
            .zip(options)
            .filter(|(on, _)| **on)
            .map(|(_, text)| format!("{text}."))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_open_skips_finished_checks_and_wraps() {
        let mut r = Results::default();
        assert_eq!(next_open(&r, None, &[]), Some(TestId::Specs));
        assert_eq!(next_open(&r, Some(TestId::DriveSpeed), &[]), Some(TestId::Specs));
        assert_eq!(next_open(&r, None, &[TestId::Specs]), Some(TestId::Battery));
        r.set(TestId::Specs, Outcome::new(Status::Pass, ""));
        assert_eq!(next_open(&r, Some(TestId::DriveSpeed), &[]), Some(TestId::Battery));
        for id in TestId::all() {
            r.set(id, Outcome::new(Status::Pass, ""));
        }
        assert_eq!(next_open(&r, None, &[]), None);
    }
}
