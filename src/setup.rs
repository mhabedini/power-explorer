//! The window that installs the program, and the one that removes it.

use crate::fluent::{self, Words, line, within};
use crate::i18n;
use crate::icons::{self, Icon};
use crate::install::{self, Place};
use crate::prefs::{Language, Prefs, Theme};
use crate::ui;
use crate::{places, tour, win};
use eframe::egui::{self, Frame, Rect, Sense, Stroke, Ui, Vec2, ViewportCommand, pos2, vec2};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

pub const SIZE: Vec2 = vec2(640.0, 470.0);

#[derive(Clone, Copy, PartialEq)]
pub enum What {
    Install,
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
    prefs: Prefs,
    pictures: Option<Pictures>,
}

/// `--setup-tour folder [remove] [fa] [dark]` saves a picture of each stage and changes nothing.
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
                language: if words.contains(&"fa") { Language::Farsi } else { Language::English },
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
        let setup = Self {
            what,
            stage: Stage::Ask,
            had: install::installed(),
            desktop: Place::everyone().is_some_and(|p| p.on_desktop()),
            forget: false,
            prefs,
            pictures,
        };
        setup.dress(ctx);
        setup
    }

    fn dress(&self, ctx: &egui::Context) {
        i18n::set_farsi(self.prefs.language == Language::Farsi);
        let dark = self.prefs.theme.is_dark();
        ui::install(ctx, dark);
        ctx.send_viewport_cmd(ViewportCommand::SetTheme(if dark { egui::SystemTheme::Dark } else { egui::SystemTheme::Light }));
    }

    fn start(&mut self, ctx: &egui::Context) {
        let words = match (self.what, self.desktop) {
            (What::Install, true) => "--install --desktop",
            (What::Install, false) => "--install",
            (What::Remove, _) => "--remove",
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
            let farsi = self.prefs.language == Language::Farsi;
            if ui::quiet(ui, None, if farsi { "English" } else { "فارسی" }, "").clicked() {
                self.prefs.language = if farsi { Language::English } else { Language::Farsi };
                if self.pictures.is_none() {
                    self.prefs.save();
                }
                self.dress(&ctx);
            }
        });

        let install = self.what == What::Install;
        let middle = body.center().x;
        let icon = Rect::from_center_size(pos2(middle, body.top() + 78.0), Vec2::splat(88.0));
        icons::paint(ui, Icon::Logo, icon);
        let (title, note) = match (&self.stage, install) {
            (Stage::Done, true) => ("Power Explorer is installed", "You find it in the Start menu."),
            (Stage::Done, false) => ("Power Explorer is removed", "The last file goes when Windows starts again."),
            (Stage::Failed(_), true) => ("Power Explorer was not installed", ""),
            (Stage::Failed(_), false) => ("Power Explorer was not removed", ""),
            (_, true) if self.had.is_some() => ("Update Power Explorer", "An open Power Explorer is closed first. Your settings and playlists stay."),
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
            let desktop = &mut self.desktop;
            fluent::middle(ui, "desktop", pos2(middle, body.bottom() - 34.0), 34.0, |ui| {
                ui::tick(ui, desktop, "Also put it on the desktop");
            });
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
                        match install::open() {
                            Ok(()) => close = true,
                            Err(e) => win::show_error(&e),
                        }
                    }
                    close |= ui::secondary(ui, "Close").clicked();
                }
                Stage::Done => close = ui::primary(ui, "Close").clicked(),
                Stage::Ask | Stage::Failed(_) => {
                    let again = matches!(self.stage, Stage::Failed(_));
                    let name = match (again, install) {
                        (true, _) => "Try again",
                        (_, true) if self.had.is_some() => "Update",
                        (_, true) => "Install",
                        (_, false) => "Remove",
                    };
                    if ui::primary(ui, name).clicked() {
                        self.start(&ctx);
                    }
                    close = ui::secondary(ui, "Cancel").clicked();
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
            }
            Some(Err(why)) => self.stage = Stage::Failed(why),
            None => {}
        }
        egui::CentralPanel::no_frame().frame(Frame::new().fill(ui::c().ground)).show(ui, |ui| self.page(ui));
        self.picture(&ctx);
    }
}

/// Six of the tools, each with its icon and name.
fn apps(ui: &mut Ui, rect: Rect) {
    let p = ui::c();
    let list = [
        (Icon::AppCheck, "Laptop check"),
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
