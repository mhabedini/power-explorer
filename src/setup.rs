//! The window that installs the program, and the one that removes it.

use crate::fluent::{self, Words, line, within};
use crate::i18n;
use crate::icons::{self, Icon};
use crate::install::{self, Place};
use crate::prefs::{Language, Prefs, Theme};
use crate::ui;
use crate::{places, tour, win};
use eframe::egui::{self, Frame, Rect, ScrollArea, Sense, Stroke, Ui, Vec2, ViewportCommand, pos2, vec2};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

pub const SIZE: Vec2 = vec2(640.0, 470.0);

/// What the user accepts, put together by `build.rs`. An installation has the same text in a file.
const LICENCE: &str = include_str!(concat!(env!("OUT_DIR"), "/own-licence.txt"));

/// The licence for this narrow window: our own words above the GPL have longer lines than it has room for, so each of their
/// paragraphs becomes one line that is broken where it has to be. The GPL stays as it is.
fn licence() -> &'static str {
    static TEXT: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        let rule = "=".repeat(80);
        let (ours, gpl) = LICENCE.split_once(&rule).unwrap_or(("", LICENCE));
        let lines: Vec<&str> = ours.trim_end().lines().collect();
        let next = |i: usize| lines.get(i + 1).is_some_and(|l| !l.is_empty());
        let ours: String = lines.iter().enumerate().flat_map(|(i, l)| [*l, if l.len() > 80 && next(i) { " " } else { "\n" }]).collect();
        ours + "\n" + gpl
    });
    &TEXT
}

#[derive(Clone, Copy, PartialEq)]
pub enum What {
    Install,
    /// Started by an older version that is open: goes to work at once, and opens the new one.
    Update,
    Remove,
}

enum Stage {
    Ask,
    Working(Option<Receiver<Result<(), String>>>),
    Done,
    Failed(String),
}

pub struct Setup {
    what: What,
    stage: Stage,
    /// The version that is there already.
    had: Option<String>,
    desktop: bool,
    /// Also delete the settings and what the players remember.
    forget: bool,
    /// The user accepts the terms. An update from inside the program does not ask again.
    accepted: bool,
    /// The terms are open.
    reading: bool,
    prefs: Prefs,
    pictures: Option<Pictures>,
}

/// `--setup-tour folder [remove|update] [fa] [dark]` saves a picture of each stage and changes nothing.
pub struct Pictures {
    folder: PathBuf,
    at: usize,
    since: Instant,
    asked: bool,
    saved: Arc<AtomicUsize>,
}

/// Whether this file is the setup: it is the program under another name.
pub fn is_named_so() -> bool {
    std::env::current_exe().is_ok_and(|e| e.file_stem().is_some_and(|n| n.to_string_lossy().to_lowercase().contains("setup")))
}

impl Setup {
    pub fn new(ctx: &egui::Context, what: What, tour: Option<(&str, &[&str])>) -> Self {
        let prefs = match tour {
            Some((_, words)) => Prefs {
                language: Language::of_words(words),
                theme: if words.contains(&"dark") { Theme::Dark } else { Theme::Light },
            },
            None => Prefs::load(),
        };
        let pictures = tour.map(|(folder, _)| Pictures {
            folder: folder.into(),
            at: 0,
            since: Instant::now(),
            asked: false,
            saved: Arc::default(),
        });
        let mut setup = Self {
            what,
            stage: Stage::Ask,
            had: install::installed(),
            desktop: Place::everyone().is_some_and(|p| p.on_desktop()),
            forget: false,
            accepted: what != What::Install,
            reading: false,
            prefs,
            pictures,
        };
        setup.dress(ctx);
        if what == What::Update && setup.pictures.is_none() {
            setup.start(ctx);
        }
        setup
    }

    fn dress(&self, ctx: &egui::Context) {
        i18n::set(self.prefs.language);
        let dark = self.prefs.theme.is_dark();
        ui::install(ctx, dark);
        ctx.send_viewport_cmd(ViewportCommand::SetTheme(if dark { egui::SystemTheme::Dark } else { egui::SystemTheme::Light }));
    }

    fn start(&mut self, ctx: &egui::Context) {
        if !self.accepted {
            return;
        }
        let words = match (self.what, self.desktop) {
            (What::Remove, _) => "--remove",
            (_, true) => "--install --desktop",
            (_, false) => "--install",
        };
        let (tell, ended) = std::sync::mpsc::channel();
        let wake = ctx.clone();
        std::thread::spawn(move || {
            let _ = tell.send(install::as_admin(words));
            wake.request_repaint();
        });
        self.stage = Stage::Working(Some(ended));
    }

    fn page(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let p = ui::c();
        let whole = ui.max_rect();
        let foot = whole.with_min_y(whole.bottom() - 72.0);
        let body = whole.with_max_y(foot.top());
        ui.painter().rect_filled(foot, 0.0, p.card);
        ui.painter().hline(foot.x_range(), foot.top(), Stroke::new(1.0, fluent::edge(0.0)));

        within(ui, Rect::from_min_size(body.min + vec2(12.0, 10.0), vec2(body.width() - 24.0, 34.0)), ui::from_far(), |ui| {
            if let Some(language) = fluent::languages(ui, self.prefs.language) {
                self.prefs.language = language;
                if self.pictures.is_none() {
                    self.prefs.save();
                }
                self.dress(&ctx);
            }
        });

        if self.reading {
            return self.terms(ui, body, foot);
        }
        let (install, update) = (self.what != What::Remove, self.what == What::Update);
        let middle = body.center().x;
        let icon = Rect::from_center_size(pos2(middle, body.top() + 78.0), Vec2::splat(88.0));
        icons::paint(ui, Icon::Logo, icon);
        let (title, note) = match (&self.stage, install) {
            (Stage::Done, true) if update => ("Power Explorer is updated", ""),
            (Stage::Failed(_), true) if update => ("Power Explorer was not updated", ""),
            (Stage::Done, true) => ("Power Explorer is installed", "You find it in the Start menu."),
            (Stage::Done, false) => ("Power Explorer is removed", "The last file goes when Windows starts again."),
            (Stage::Failed(_), true) => ("Power Explorer was not installed", ""),
            (Stage::Failed(_), false) => ("Power Explorer was not removed", ""),
            (_, true) if update || self.had.is_some() => ("Update Power Explorer", "An open Power Explorer is closed first. Your settings and playlists stay."),
            (_, true) => ("Install Power Explorer", "Many tools for your computer, in one program."),
            (_, false) => ("Remove Power Explorer", "The program, its shortcuts and its background service."),
        };
        ui::centered(ui, pos2(middle, body.top() + 154.0), title, 24.0, true, p.ink);
        ui::centered(ui, pos2(middle, body.top() + 186.0), note, 14.0, false, p.muted);

        let below = Rect::from_min_max(pos2(body.left() + 40.0, body.top() + 214.0), body.max - vec2(40.0, 12.0));
        match &self.stage {
            Stage::Failed(why) => {
                within(ui, below, ui::column(), |ui| {
                    ui::notice(ui, crate::model::Status::Fail, why);
                });
            }
            _ if install => apps(ui, below.expand2(vec2(28.0, 0.0))),
            Stage::Ask => {
                let forget = &mut self.forget;
                fluent::middle(ui, "forget", below.center_top() + vec2(0.0, 40.0), 34.0, |ui| {
                    ui::tick(ui, forget, "Also delete my settings and what the players remember");
                });
                ui::centered(ui, below.center_top() + vec2(0.0, 74.0), "Reports in your Documents folder stay.", 12.5, false, p.muted);
            }
            _ => {}
        }
        if install && matches!(self.stage, Stage::Ask) {
            let asks = self.what == What::Install;
            let desktop = &mut self.desktop;
            fluent::middle(ui, "desktop", pos2(middle, body.bottom() - if asks { 60.0 } else { 34.0 }), 34.0, |ui| {
                ui::tick(ui, desktop, "Also put it on the desktop");
            });
            if asks {
                fluent::middle(ui, "terms", pos2(middle, body.bottom() - 26.0), 34.0, |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui::tick(ui, &mut self.accepted, "I accept the terms");
                    self.reading = ui::quiet(ui, Some('\u{E8A5}'), "Read the terms", "").clicked();
                });
            }
        }

        let row = foot.shrink2(vec2(24.0, 0.0));
        let mut close = false;
        within(ui, row, ui::from_far(), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            match &self.stage {
                Stage::Working(_) => {
                    ui::working(ui, if install { "Installing…" } else { "Removing…" });
                }
                Stage::Done if install => {
                    if ui::primary(ui, "Open Power Explorer").clicked() {
                        close = opened();
                    }
                    close |= ui::secondary(ui, "Close").clicked();
                }
                Stage::Done => close = ui::primary(ui, "Close").clicked(),
                Stage::Ask | Stage::Failed(_) => {
                    let again = matches!(self.stage, Stage::Failed(_));
                    let name = match (again, install) {
                        (true, _) => "Try again",
                        (_, true) if update || self.had.is_some() => "Update",
                        (_, true) => "Install",
                        (_, false) => "Remove",
                    };
                    if ui.add_enabled_ui(self.accepted, |ui| ui::primary(ui, name).clicked()).inner {
                        self.start(&ctx);
                    }
                    // It may have been closed already for the update.
                    if update && again && ui::secondary(ui, "Open Power Explorer").clicked() {
                        close = opened();
                    }
                    close |= ui::secondary(ui, "Cancel").clicked();
                }
            }
        });
        if matches!(self.stage, Stage::Ask) {
            let text = Rect::from_min_size(ui::part(row, 0.0, row.width() - 210.0).min + vec2(0.0, 17.0), vec2(row.width() - 210.0, 40.0));
            let who = if install { "For everyone who uses this computer." } else { "It goes for everyone who uses this computer." };
            line(ui, text, &Words::ours(who), 12.5, false, p.ink);
            line(ui, text.with_min_y(text.top() + 19.0), &Words::ours("Windows asks for permission first."), 12.5, false, p.muted);
        }
        if close {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }

    /// What the user accepts: in a few words, then the licence itself.
    fn terms(&mut self, ui: &mut Ui, body: Rect, foot: Rect) {
        let p = ui::c();
        let inner = Rect::from_min_max(body.min + vec2(28.0, 0.0), body.max - vec2(28.0, 0.0));
        line(ui, ui::part(inner, 0.0, inner.width() - 180.0).with_min_y(body.top() + 20.0), &Words::ours("The terms"), 22.0, true, p.ink);
        within(ui, inner.with_min_y(body.top() + 62.0), ui::column(), |ui| {
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                ui.set_width(ui.available_width() - 14.0);
                ui.with_layout(ui::column(), |ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    for text in TERMS {
                        ui::label(ui, text);
                    }
                    ui.add_space(4.0);
                    ui::text(ui, "What counts is the licence itself, the GNU General Public License 3, in English:", 13.0, false, p.muted);
                    // It has lines of its own, and stands from left to right in every language.
                    let laid = ui::own_way_galley(ui, licence(), 12.5, false, p.ink, ui.available_width());
                    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), laid.0.size().y + 12.0), Sense::hover());
                    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, licence()));
                    ui::draw_as_is(ui, rect, laid);
                });
            });
        });
        within(ui, foot.shrink2(vec2(24.0, 0.0)), ui::from_far(), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if ui::primary(ui, "I accept the terms").clicked() {
                (self.accepted, self.reading) = (true, false);
            }
            if ui::secondary(ui, "Back").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.reading = false;
            }
        });
    }

    /// Goes through the stages for the pictures, without doing anything.
    fn picture(&mut self, ctx: &egui::Context) {
        let Some(shots) = &mut self.pictures else { return };
        ctx.request_repaint_after(Duration::from_millis(50));
        if !shots.asked && shots.since.elapsed() > Duration::from_millis(400) {
            shots.asked = true;
            let (saved, path) = (shots.saved.clone(), shots.folder.join(format!("setup-{}.png", shots.at)));
            ctx.request_screenshot(move |image| {
                if let Err(e) = tour::write_png(&path, &image) {
                    eprintln!("{}: {e}", path.display());
                }
                saved.fetch_add(1, Relaxed);
            });
        }
        if shots.saved.load(Relaxed) > shots.at {
            (shots.at, shots.asked, shots.since) = (shots.at + 1, false, Instant::now());
            self.stage = match shots.at {
                1 => Stage::Working(None),
                2 => Stage::Done,
                3 => Stage::Failed("The files of the program could not be changed: Access is denied".into()),
                4 if self.what == What::Install => {
                    self.reading = true;
                    Stage::Ask
                }
                _ => {
                    let _ = std::fs::write(shots.folder.join("setup-untranslated.txt"), i18n::missing().join("\n"));
                    return ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            };
        }
    }
}

impl eframe::App for Setup {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let ended = match &self.stage {
            Stage::Working(Some(ended)) => ended.try_recv().ok(),
            _ => None,
        };
        match ended {
            Some(Ok(())) => {
                if self.what == What::Remove {
                    crate::downloads::forget_in_windows();
                    crate::search::bar::forget_in_windows();
                    crate::island::forget_in_windows();
                    crate::wallpaper::forget_in_windows();
                    crate::archives::shell::forget();
                    crate::explorer::stand_in::forget();
                    crate::explorer::in_windows::forget();
                    crate::viewer::offer::forget();
                }
                if self.what == What::Remove && self.forget {
                    places::forget();
                }
                self.stage = Stage::Done;
                if self.what == What::Update && opened() {
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            }
            Some(Err(why)) => self.stage = Stage::Failed(why),
            None => {}
        }
        egui::CentralPanel::no_frame().frame(Frame::new().fill(ui::c().ground)).show(ui, |ui| self.page(ui));
        self.picture(&ctx);
    }
}

/// The licence in a few words.
const TERMS: [&str; 4] = [
    "Power Explorer is free. You may use it for anything, also at work.",
    "You may copy it, pass it on and change it. Whoever passes it on must offer its code under the same licence.",
    "It comes without any warranty, and you use it at your own risk.",
    "What you download, copy and share with it is your own responsibility.",
];

/// Opens the installed program. False when it cannot be, which is told.
fn opened() -> bool {
    install::open().inspect_err(|e| win::show_error(e)).is_ok()
}

/// Six of the tools, each with its icon and name.
fn apps(ui: &mut Ui, rect: Rect) {
    let p = ui::c();
    let list = [
        (Icon::AppCheck, "PC check"),
        (Icon::AppFiles, "Files"),
        (Icon::AppViewer, "Viewer"),
        (Icon::AppMusic, "Music player"),
        (Icon::AppVideo, "Video player"),
        (Icon::AppArchives, "Archives"),
    ];
    let each = rect.width() / list.len() as f32;
    for (i, (icon, name)) in list.into_iter().enumerate() {
        let cell = ui::part(rect, i as f32 * each, each);
        icons::paint(ui, icon, Rect::from_center_size(pos2(cell.center().x, rect.top() + 36.0), Vec2::splat(48.0)));
        ui::centered(ui, pos2(cell.center().x, rect.top() + 78.0), name, 12.5, false, p.ink);
    }
    ui.allocate_rect(rect, Sense::hover());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_terms_have_the_whole_licence() {
        let words = |t: &str| t.replace(&"=".repeat(80), "").split_whitespace().map(str::to_owned).collect::<Vec<_>>();
        assert_eq!(words(licence()), words(LICENCE), "only the ends of lines are other ones");
        assert!(licence().contains("GNU GENERAL PUBLIC LICENSE") && licence().contains("Additional permission"));
        let (ours, gpl) = licence().split_once("GNU GENERAL PUBLIC LICENSE").unwrap();
        assert!(gpl.lines().all(|l| l.len() <= 80), "the GPL keeps its lines");
        assert!(ours.lines().any(|l| l.len() > 200), "a paragraph is one line");
    }
}
