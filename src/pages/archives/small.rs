//! The small window for work that comes from Explorer: how to pack or unpack, how far it is, and the
//! questions. It is a program of its own, so the main window stays as it is, or closed.

use super::sheets::{Asking, From, Making, Unpacking, leave_buttons, title};
use super::tasks;
use crate::archives::beside::{self, Call};
use crate::archives::queue::{self, After, Row, State, What, desk};
use crate::archives::settings::kept;
use crate::archives::shell::Act;
use crate::archives::worker::Task;
use crate::archives::{Answer, Keys, Question, unpack};
use crate::fluent::{Words, line, line_far};
use crate::i18n;
use crate::pages::downloads::bar_of;
use crate::prefs::{Language, Prefs, Theme};
use crate::{places, tray, ui, win};
use eframe::egui::{self, Frame, Key, Margin, Rect, ScrollArea, Sense, Ui, UiBuilder, UserAttentionType, ViewportCommand, vec2};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

/// The user has the window in front.
static SEEN: AtomicBool = AtomicBool::new(false);

const EDGE: f32 = 22.0;
/// For the choices, and for all else.
const WIDE: f32 = 664.0;
const NARROW: f32 = 540.0;

enum Stage {
    /// Explorer may still be handing over files.
    Wait(Receiver<Vec<PathBuf>>, Act),
    Unpack(Box<Unpacking>),
    Make(Box<Making>),
    Work,
}

/// The picture tour of it.
struct Pictures {
    folder: PathBuf,
    at: usize,
    since: Instant,
    asked: bool,
    saved: Arc<AtomicUsize>,
}

struct Small {
    stage: Stage,
    asking: Option<Asking>,
    /// Passwords to save once they have opened something.
    to_save: Vec<(From, String)>,
    /// The user wants to close it while something is worked on.
    leaving: bool,
    /// Since when the work is being stopped for that.
    stops: Option<Instant>,
    size: egui::Vec2,
    raised: bool,
    awake: bool,
    /// Windows was asked to point the user to it.
    called: bool,
    pictures: Option<Pictures>,
}

/// Does it, with a window only when there is something to ask or to see. With a `word`, more starts
/// with the same word may bring more files.
pub fn run(act: Act, files: Vec<PathBuf>, word: Option<&str>) -> Result<(), Box<dyn std::error::Error>> {
    let given = match word {
        Some(word) => match beside::crowd(&places::archives().join("crowd"), word, files) {
            Some(given) => given,
            None => return Ok(()),
        },
        None => {
            let (give, given) = channel();
            give.send(files)?;
            given
        }
    };
    let mut then = None;
    let stage = if matches!(act, Act::Ask | Act::Pack) {
        Stage::Wait(given, act)
    } else {
        then = order(given.recv()?, &act);
        // A small one is done before a window could be there.
        let since = Instant::now();
        while since.elapsed() < Duration::from_millis(600) && !is_clean(&desk().rows()) && !desk().rows().iter().any(|r| r.question.is_some()) {
            std::thread::sleep(Duration::from_millis(20));
        }
        if is_clean(&desk().rows()) {
            finish(then.as_deref(), true);
            return Ok(());
        }
        Stage::Work
    };
    window(stage, None, move |ctx| {
        tray::wakes(ctx);
        let shown = ctx.clone();
        beside::listen(move |call| match call {
            Call::Pause => desk().pause_all(),
            Call::GoOn => desk().go_on_all(),
            Call::Show => {
                shown.send_viewport_cmd(ViewportCommand::Minimized(false));
                shown.send_viewport_cmd(ViewportCommand::Focus);
                shown.request_repaint();
            }
        });
        std::thread::spawn(tell_island);
    })?;
    let rows = desk().rows();
    if !rows.is_empty() {
        crate::island::tell_packs(std::process::id(), &Default::default());
    }
    if is_clean(&rows) {
        finish(then.as_deref(), !SEEN.load(Relaxed));
    }
    Ok(())
}

/// The pictures of it, with made-up work.
pub fn tour(folder: &str, words: &[&str]) -> Result<(), Box<dyn std::error::Error>> {
    let prefs = Prefs { language: if words.contains(&"fa") { Language::Farsi } else { Language::English }, theme: if words.contains(&"dark") { Theme::Dark } else { Theme::Light } };
    let stage = Stage::Unpack(Box::new(Unpacking::new(vec!["C:\\Users\\Holiday photos.rar".into()], None, String::new(), None)));
    let pictures = Pictures { folder: folder.into(), at: 0, since: Instant::now(), asked: false, saved: Arc::default() };
    window(stage, Some((pictures, prefs)), |_| {})
}

fn window(stage: Stage, tour: Option<(Pictures, Prefs)>, begin: impl FnOnce(&egui::Context) + 'static) -> Result<(), Box<dyn std::error::Error>> {
    // About as large as it will be. It fits itself to what is in it.
    let size = match &stage {
        Stage::Unpack(_) => vec2(WIDE, 380.0),
        Stage::Wait(_, Act::Ask) => vec2(WIDE, 380.0),
        Stage::Make(_) | Stage::Wait(..) => vec2(WIDE, 470.0),
        Stage::Work => vec2(NARROW, 210.0),
    };
    let window = egui::ViewportBuilder::default().with_title("Power Explorer").with_inner_size(size).with_resizable(false).with_maximize_button(false);
    let (pictures, prefs) = tour.map_or_else(|| (None, Prefs::load()), |(p, w)| (Some(p), w));
    let started = eframe::run_native(
        "Power Explorer archives",
        crate::options(window),
        Box::new(move |cc| {
            let ctx = &cc.egui_ctx;
            i18n::set_farsi(prefs.language == Language::Farsi);
            let dark = prefs.theme.is_dark();
            ui::install(ctx, dark);
            ctx.send_viewport_cmd(ViewportCommand::SetTheme(if dark { egui::SystemTheme::Dark } else { egui::SystemTheme::Light }));
            begin(ctx);
            Ok(Box::new(Small { stage, asking: None, to_save: Vec::new(), leaving: false, stops: None, size, raised: false, awake: false, called: false, pictures }))
        }),
    );
    if let Err(e) = &started {
        crate::cannot_open(e);
    }
    Ok(started?)
}

/// Gives the work to the queue. The folder to show when all is done, if that is not left to the queue.
fn order(files: Vec<PathBuf>, act: &Act) -> Option<PathBuf> {
    let s = kept().settings();
    let one = files.len() == 1;
    let above = files.first().and_then(|f| f.parent()).map(Path::to_owned).unwrap_or_default();
    let (to, own_folder) = match act {
        Act::Here => (None, false),
        Act::Own => (None, true),
        Act::To(to) => (Some(to.clone()), false),
        Act::PackAs(kind) => {
            Making::new(files).at_once(*kind);
            return None;
        }
        Act::Test => {
            for archive in files {
                desk().add(Task::Test { archive, keys: Keys::default() }, After::default());
            }
            return None;
        }
        Act::Open | Act::Ask | Act::Pack => return None,
    };
    for archive in files {
        let to = to.clone().or_else(|| archive.parent().map(Path::to_owned)).unwrap_or_default();
        let order = unpack::Order { archive, to, items: None, base: String::new(), own_folder, same: s.same, keep_damaged: false, keys: Keys::default() };
        desk().add(Task::Unpack(order), After { show: s.show_after && one, ..After::default() });
    }
    // One window of Explorer for all of them is enough.
    (s.show_after && !one).then(|| to.unwrap_or(above))
}

/// Everything went as it should, and there is nothing to read about it.
fn is_clean(rows: &[Row]) -> bool {
    !rows.is_empty() && rows.iter().all(|r| matches!(r.state, State::Done | State::Stopped) && !matches!(r.what, What::Test | What::Sums))
}

/// What comes after work that went well.
fn finish(then: Option<&Path>, unseen: bool) {
    let rows = desk().rows();
    let done: Vec<&Row> = rows.iter().filter(|r| r.state == State::Done).collect();
    if let Some(folder) = then.filter(|_| !done.is_empty() && !places::is_apart()) {
        let _ = crate::explorer::reveal(&folder.to_string_lossy());
    }
    queue::shown();
    if unseen && let Some(last) = done.last() {
        crate::island::archive_done(last.what.done(), &last.name, &last.report.as_ref().map(|r| r.to.clone()).unwrap_or_default());
    }
}

/// The Island shows this work, too.
fn tell_island() {
    let mut told = crate::island::Packs::default();
    loop {
        std::thread::sleep(Duration::from_millis(700));
        let now = crate::island::Packs::of(&desk().rows());
        if now != told && crate::island::tell_packs(std::process::id(), &now) {
            told = now;
        }
    }
}

impl Small {
    fn mind(&mut self, ctx: &egui::Context) {
        if let Stage::Wait(given, act) = &self.stage
            && let Ok(files) = given.try_recv()
        {
            self.stage = match act {
                Act::Pack => Stage::Make(Box::new(Making::new(files))),
                _ => Stage::Unpack(Box::new(Unpacking::new(files, None, String::new(), None))),
            };
        }
        super::save_passwords(&mut self.to_save);
        let busy = desk().is_busy();
        if busy != self.awake {
            self.awake = busy;
            win::keep_awake(busy, false);
        }
        if matches!(self.stage, Stage::Wait(..)) || desk().has_open() > 0 {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        if let Some(since) = self.stops {
            // What was half done is cleared away first.
            if desk().has_open() == 0 || since.elapsed() > Duration::from_secs(6) {
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            return;
        }
        if ctx.input(|i| i.viewport().close_requested()) && desk().has_open() > 0 {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.leaving = true;
        }
        if !matches!(self.stage, Stage::Work) {
            return;
        }
        let rows = desk().rows();
        if is_clean(&rows) {
            return ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        self.leaving &= desk().has_open() > 0;
        // It waits for the user, who may be somewhere else.
        let waits = desk().has_open() == 0 || rows.iter().any(|r| r.question.is_some());
        if waits && !self.called && !ctx.input(|i| i.focused) {
            ctx.send_viewport_cmd(ViewportCommand::RequestUserAttention(UserAttentionType::Informational));
        }
        self.called = waits;
    }

    fn page(&mut self, ui: &mut Ui, back: bool) {
        ui.spacing_mut().item_spacing.y = 6.0;
        let ctx = ui.ctx().clone();
        let close = || ctx.send_viewport_cmd(ViewportCommand::Close);
        let rows = desk().rows();
        if self.stops.is_some() {
            return title(ui, "Stopping", "");
        }
        if self.leaving {
            ui::text(ui, "Archives are still being worked on", 18.0, true, ui::c().ink);
            ui::paragraph(ui, "If you close the window now, this work stops. What was there before stays as it is.");
            match leave_buttons(ui) {
                Some(true) => {
                    rows.iter().for_each(|r| desk().stop(r.id));
                    self.stops = Some(Instant::now());
                }
                Some(false) => self.leaving = false,
                None => self.leaving &= !back,
            }
            return;
        }
        let waiting = rows.iter().find_map(|r| Some((r.id, &r.name, r.question.clone()?)));
        if let Some((id, name, question)) = waiting {
            return self.ask(ui, id, name, question, back);
        }
        self.asking = None;
        let room = ctx.input(|i| i.viewport().monitor_size).map_or(800.0, |s| s.y);
        let answer = match &mut self.stage {
            Stage::Wait(..) => None,
            Stage::Unpack(unpacking) => unpacking.show(ui),
            Stage::Make(making) => making.show(ui, (room - 360.0).max(240.0)),
            Stage::Work => return work(ui, &rows, back),
        };
        match answer.or(back.then_some(false)) {
            Some(true) => match std::mem::replace(&mut self.stage, Stage::Work) {
                Stage::Unpack(unpacking) => unpacking.start(),
                Stage::Make(making) => making.start(),
                _ => {}
            },
            Some(false) => close(),
            None => {}
        }
    }

    fn ask(&mut self, ui: &mut Ui, id: u64, name: &str, question: Question, back: bool) {
        let from = From::Desk(id);
        let asking = match &mut self.asking {
            Some(asking) if asking.is(from, &question) => asking,
            other => other.insert(Asking::new(from, question)),
        };
        let Some(answer) = asking.show(ui, name).or(back.then_some(Answer::No)) else { return };
        self.to_save.retain(|(f, _)| *f != from);
        if let Answer::Password(password) = &answer
            && asking.save
        {
            self.to_save.push((from, password.clone()));
        }
        self.asking = None;
        desk().answer(id, answer);
    }

    /// Makes the window as large as what is in it, around the same middle.
    fn fit(&mut self, ctx: &egui::Context, height: f32) {
        let wide = matches!(self.stage, Stage::Unpack(_) | Stage::Make(_) | Stage::Wait(..)) && !self.leaving && self.asking.is_none();
        let height = if matches!(self.stage, Stage::Wait(..)) { self.size.y } else { (height + 2.0 * EDGE).ceil() };
        let size = vec2(if wide { WIDE } else { NARROW }, height);
        if (size - self.size).abs().max_elem() < 1.0 {
            return;
        }
        if let Some(outer) = ctx.input(|i| i.viewport().outer_rect) {
            let mut at = outer.min - (size - self.size) / 2.0;
            // The top bar has to stay on the screen.
            if outer.top() >= 0.0 {
                at.y = at.y.max(8.0);
            }
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(at));
        }
        self.size = size;
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
    }

    fn picture(&mut self, ctx: &egui::Context) {
        let Some(shots) = &mut self.pictures else { return };
        ctx.request_repaint_after(Duration::from_millis(50));
        if !shots.asked && shots.since.elapsed() > Duration::from_millis(700) {
            shots.asked = true;
            let (saved, path) = (shots.saved.clone(), shots.folder.join(format!("small-{}.png", shots.at)));
            ctx.request_screenshot(move |image| {
                let _ = crate::tour::write_png(&path, &image);
                saved.fetch_add(1, Relaxed);
            });
        }
        if shots.saved.load(Relaxed) <= shots.at {
            return;
        }
        (shots.at, shots.asked, shots.since) = (shots.at + 1, false, Instant::now());
        let rows = tasks::made_up();
        let asks = |question| Row { state: State::Asks, question: Some(question), ..rows[0].clone() };
        let archive = rows[0].name.clone();
        let time = 1_790_000_000;
        match shots.at {
            1 => self.stage = Stage::Make(Box::new(Making::for_tour("C:\\Users".into()))),
            2 => {
                if let Stage::Make(making) = &mut self.stage {
                    making.more();
                }
            }
            3 => {
                self.stage = Stage::Work;
                desk().show_made_up(vec![rows[3].clone()]);
            }
            4 => desk().show_made_up(vec![rows[2].clone()]),
            5 => desk().show_made_up(vec![rows[1].clone()]),
            6 => desk().show_made_up(vec![rows[3].clone(), rows[4].clone(), rows[5].clone()]),
            7 => desk().show_made_up(vec![asks(Question::Password { archive, again: true })]),
            8 => desk().show_made_up(vec![asks(Question::Exists { path: "C:\\Users\\Garden\\Garden video.mp4".into(), old: (410 << 20, time), new: (Some(420 << 20), Some(time + 90_000)) })]),
            9 => self.leaving = true,
            _ => {
                desk().show_made_up(Vec::new());
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
    }
}

impl eframe::App for Small {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.pictures.is_none() {
            self.mind(&ctx);
        }
        SEEN.store(ctx.input(|i| i.focused), Relaxed);
        if !std::mem::replace(&mut self.raised, true) {
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        }
        // In an open list it closes only the list.
        let back = !egui::Popup::is_any_open(&ctx) && ctx.input(|i| i.key_pressed(Key::Escape));
        let mut height = 0.0;
        egui::CentralPanel::no_frame().frame(Frame::new().fill(ui::c().card).inner_margin(Margin::same(EDGE as i8))).show(ui, |ui| {
            // As high as it wants to be, whatever the window is now.
            let place = Rect::from_min_size(ui.max_rect().min, vec2(ui.max_rect().width(), 4000.0));
            let inside = ui.scope_builder(UiBuilder::new().max_rect(place).layout(ui::column()), |ui| self.page(ui, back));
            height = inside.response.rect.height();
        });
        self.fit(&ctx, height);
        self.picture(&ctx);
    }
}

// --- The work ---

fn work(ui: &mut Ui, rows: &[Row], back: bool) {
    let open = rows.iter().filter(|r| !r.state.is_over()).count();
    match rows {
        [row] if open == 1 => return one(ui, row),
        [row] => title(ui, if row.state == State::Failed { "That did not work" } else { row.what.done() }, ""),
        _ if open > 0 => title(ui, &format!("{open} in progress"), ""),
        _ => title(ui, "Everything is done", ""),
    }
    ScrollArea::vertical().max_height(380.0).auto_shrink([false, true]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        for row in rows {
            ui.push_id(row.id, |ui| tasks::task(ui, row, true));
        }
    });
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        if open > 0 {
            pause_button(ui, rows);
            if ui::secondary(ui, "Stop").clicked() {
                rows.iter().for_each(|r| desk().stop(r.id));
            }
            return;
        }
        let enter = ui.input(|i| i.key_pressed(Key::Enter)) && ui.memory(|m| m.focused().is_none());
        if ui::primary(ui, "Close").clicked() || enter || back {
            ui.ctx().send_viewport_cmd(ViewportCommand::Close);
        }
    });
}

fn pause_button(ui: &mut Ui, rows: &[Row]) {
    let has = |state| rows.iter().any(|r| r.state == state);
    if has(State::Works) {
        if ui::secondary(ui, "Pause").clicked() {
            desk().pause_all();
        }
    } else if has(State::Paused) && ui::primary(ui, "Go on").clicked() {
        desk().go_on_all();
    }
}

/// A single one gets the whole window.
fn one(ui: &mut Ui, row: &Row) {
    let p = ui::c();
    title(ui, &tasks::state_text(row), &i18n::whole(&row.name));
    let mut place = |height| ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover()).0;
    let (first, bar, last) = (place(20.0), place(8.0), place(22.0));
    let share = line_far(ui, first, &Words::Ours(format!("{}%", (row.share() * 100.0).floor())), 13.0, true, p.ink);
    line(ui, ui::part(first, 0.0, first.width() - share.width() - 12.0), &Words::Name(i18n::whole(&row.at)), 13.0, false, p.muted);
    bar_of(ui, bar.shrink2(vec2(0.0, 1.0)), row.share(), tasks::color_of(row.state));
    line(ui, last.with_min_y(last.top() + 2.0), &Words::Name(tasks::pace(row)), 13.0, false, p.muted);
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        pause_button(ui, std::slice::from_ref(row));
        if ui::secondary(ui, "Stop").clicked() {
            desk().stop(row.id);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_stays_when_there_is_something_to_read() {
        let rows = tasks::made_up();
        let one = |state, what| vec![Row { state, what, ..rows[0].clone() }];
        assert!(is_clean(&one(State::Done, What::Unpack)) && is_clean(&one(State::Stopped, What::Make)));
        for (state, what) in [(State::Done, What::Test), (State::Warned, What::Unpack), (State::Failed, What::Make), (State::Works, What::Make), (State::Asks, What::Unpack)] {
            assert!(!is_clean(&one(state, what)), "{state:?} {what:?}");
        }
        assert!(!is_clean(&[]) && !is_clean(&rows));
    }
}
