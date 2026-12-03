//! The page of the search: turning it on, its keys, and how far the drives are.

use crate::fluent::{self, Words};
use crate::i18n;
use crate::icons::Icon;
use crate::job::Later;
use crate::model::Status;
use crate::search::bar::{self, Keys, Settings};
use crate::search::{DriveState, State, sums};
use crate::{service, ui};
use eframe::egui::{self, Sense, Stroke, StrokeKind, Ui, vec2};
use std::time::{Duration, Instant};

/// How the search is right now. Found out on another thread.
#[derive(Clone, PartialEq, Debug)]
pub struct Now {
    pub settings: Settings,
    /// `None` when the service does not answer.
    pub state: Option<State>,
    /// Whether the keys open the bar. `None` when it does not run.
    pub works: Option<bool>,
}

impl Now {
    fn look() -> Self {
        let state = match service::state() {
            service::State::Running(s) => Some(s.search),
            _ => None,
        };
        Self { settings: Settings::load(), state, works: bar::keys_work() }
    }
}

#[derive(Default)]
pub struct Page {
    now: Later<Option<Now>>,
    looked: Option<Instant>,
}

impl Page {
    pub fn enter(&mut self) {
        self.looked = None;
    }

    pub fn is_on(&mut self) -> bool {
        self.now.get().as_ref().is_some_and(|n| n.settings.on)
    }

    pub fn keys(&mut self) -> Keys {
        self.now.get().as_ref().map(|n| n.settings.keys).unwrap_or_default()
    }

    /// Looks again when what is known is older than this.
    pub fn refresh(&mut self, ctx: &egui::Context, after: Duration) {
        if self.looked.is_none_or(|t| t.elapsed() > after) {
            self.looked = Some(Instant::now());
            self.now.look(ctx, || Some(Now::look()));
        }
    }

    /// Does something that takes a moment, then looks at what came of it.
    fn change(&mut self, ctx: &egui::Context, what: impl FnOnce() + Send + 'static) {
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            what();
            ctx.request_repaint();
        });
        self.looked = Some(Instant::now());
    }

    pub fn show(&mut self, ui: &mut Ui, tour: Option<usize>) {
        let ctx = ui.ctx().clone();
        self.refresh(&ctx, Duration::from_millis(900));
        ctx.request_repaint_after(Duration::from_secs(1));
        let now = match tour {
            Some(at) => Some(made_up(at)),
            None => self.now.get().clone(),
        };
        ui::title_with(ui, Some(Icon::AppSearch), "Search", "Find any file or app while you type, from anywhere in Windows.");
        let Some(now) = now else { return };
        if now.settings.on { self.on(ui, &ctx, &now) } else { self.off(ui, &ctx, &now) }
        self.what_it_knows(ui);
    }

    fn off(&mut self, ui: &mut Ui, ctx: &egui::Context, now: &Now) {
        ui::panel(ui, |ui| {
            ui::text(ui, "Before you turn it on", 16.0, true, ui::c().ink);
            ui::step(ui, true, "The names of the files on your drives are read once, and then only what changes.");
            ui::step(ui, true, "Only names. What is in your files is never opened.");
            ui::step(ui, true, "Everything stays on this computer. Each user finds only what they may open.");
            ui.add_space(4.0);
            if ui::primary(ui, "Turn on").clicked() {
                self.change(ctx, || {
                    bar::turn(true);
                    std::thread::sleep(Duration::from_millis(600));
                    bar::open();
                });
            }
        });
        if now.state.is_none() {
            ui::notice(ui, Status::Warn, "The background service does not run, so files cannot be found yet. Run the setup again to repair it. Apps, sums and actions work without it.");
        }
    }

    fn on(&mut self, ui: &mut Ui, ctx: &egui::Context, now: &Now) {
        if now.works == Some(false) {
            ui::notice(ui, Status::Warn, "Another program already uses these keys. Choose others below.");
        }
        ui.spacing_mut().item_spacing.y = 4.0;
        ui::setting(ui, Some(Icon::AppSearch), "The search is on", "It starts with Windows and waits for its keys.", 250.0, |ui| {
            if ui::secondary(ui, "Turn off").clicked() {
                self.change(ctx, || {
                    bar::turn(false);
                });
            }
            if ui::primary(ui, "Open it").clicked() {
                self.change(ctx, || {
                    bar::start();
                    bar::open();
                });
            }
        });
        ui::setting(ui, Some(Icon::Keyboard), "Keys that open it", "They work in every program.", 390.0, |ui| {
            let mut at = Keys::ALL.iter().position(|k| *k == now.settings.keys).unwrap_or(0);
            if ui::choice(ui, &Keys::ALL.map(Keys::name), &mut at) {
                self.change(ctx, move || bar::set_keys(Keys::ALL[at]));
            }
        });
        ui::section(ui, "Your drives");
        match &now.state {
            None => ui::notice(ui, Status::Warn, "The background service does not run, so files cannot be found yet. Run the setup again to repair it. Apps, sums and actions work without it."),
            Some(state) if !state.on => {
                ui::setting(ui, Some(Icon::Storage), "The names of your files are not kept yet", "Without them only apps, sums and actions are found.", 200.0, |ui| {
                    if ui::primary(ui, "Find files too").clicked() {
                        self.change(ctx, || {
                            service::set_search(true);
                        });
                    }
                });
            }
            Some(state) if state.drives.is_empty() => ui::working(ui, "Looking for drives"),
            Some(state) => state.drives.iter().for_each(|d| drive(ui, d)),
        }
    }

    fn what_it_knows(&self, ui: &mut Ui) {
        ui::section(ui, "Things to type");
        ui::panel(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            for (typed, what) in [
                ("report 2026", "Files and folders with all of these words in their name"),
                ("vsc", "An app by its name or by its first letters"),
                ("1250 * 12%", "A sum, worked out while you type"),
                ("25 km to mi", "Lengths, weights, temperatures, speeds, sizes and times"),
                ("shut down", "What the computer can do: sleep, lock, restart, dark colours, a screenshot"),
            ] {
                let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
                let p = ui::c();
                let cap = ui::part(row, 0.0, 150.0).shrink2(vec2(0.0, 1.0));
                ui.painter().rect(cap, 5.0, p.control, Stroke::new(1.0, p.control_line), StrokeKind::Inside);
                let typed = Words::Name(i18n::whole(typed));
                fluent::line(ui, cap.shrink2(vec2(10.0, 0.0)).with_min_y(cap.top() + 5.0), &typed, 13.0, false, p.ink);
                let text = ui::part(row, 166.0, row.width() - 166.0);
                fluent::line(ui, text.with_min_y(row.top() + 6.0), &Words::ours(what), 13.5, false, p.muted);
            }
        });
    }
}

fn drive(ui: &mut Ui, d: &DriveState) {
    let title = format!("Drive {}", i18n::whole(&format!("{}:", d.letter)));
    let names = sums::count(d.names);
    let (note, state) = match (d.problem, d.reading) {
        (Some(code), _) if d.names == 0 => (format!("Windows did not let it be read (code {code})."), "Not read"),
        (_, true) => (format!("{names} names so far"), "Being read"),
        _ => (format!("{names} names"), "Ready"),
    };
    ui::setting(ui, Some(Icon::Storage), &title, &note, 140.0, |ui| {
        if d.reading {
            let (rect, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
            ui::spinner_at(ui, rect.center(), 16.0);
        }
        ui::text(ui, state, 14.0, false, if d.problem.is_some() && d.names == 0 { ui::c().fail } else { ui::c().muted });
    });
}

/// For the picture tour: off, being read, and with what can go wrong.
fn made_up(at: usize) -> Now {
    let drive = |letter, names, reading, problem| DriveState { letter, names, reading, problem };
    let state = |drives| Some(State { on: true, drives });
    let settings = Settings { on: at > 0, ..Settings::default() };
    match at {
        0 => Now { settings, state: Some(State::default()), works: None },
        1 => Now { settings, state: state(vec![drive('C', 812_406, false, None), drive('D', 96_000, true, None)]), works: Some(true) },
        _ => Now { settings, state: state(vec![drive('C', 812_406, false, None), drive('E', 0, false, Some(5))]), works: Some(false) },
    }
}
