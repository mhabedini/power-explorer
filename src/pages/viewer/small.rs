//! A window for pictures alone, for files that are opened from Windows: it is there at once, and nothing of the
//! rest of the program starts with it.

use super::{Viewer, name_of};
use crate::i18n::{self, tr};
use crate::prefs::{Language, Prefs, Theme};
use crate::{tray, ui};
use eframe::egui::{self, Frame, Ui, ViewportCommand, vec2};
use std::path::PathBuf;
use std::time::{Duration, Instant};

struct Small {
    viewer: Viewer,
    title: String,
    full: bool,
    raised: bool,
    pictures: Option<Pictures>,
}

/// The picture tour of it.
struct Pictures {
    folder: PathBuf,
    since: Instant,
    asked: bool,
    saved: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

pub fn run(files: Vec<PathBuf>) -> Result<(), Box<dyn std::error::Error>> {
    window(files, Prefs::load(), None)
}

/// One picture of the window, with a file of `TOOLBOX_PICTURES`.
pub fn tour(folder: &str, words: &[&str]) -> Result<(), Box<dyn std::error::Error>> {
    let prefs = Prefs { language: if words.contains(&"fa") { Language::Farsi } else { Language::English }, theme: if words.contains(&"dark") { Theme::Dark } else { Theme::Light } };
    let file = std::env::var("TOOLBOX_PICTURES").ok().and_then(|f| crate::viewer::worker::beside(&PathBuf::from(f).join("a")).into_iter().next());
    window(file.into_iter().collect(), prefs, Some(Pictures { folder: folder.into(), since: Instant::now(), asked: false, saved: Default::default() }))
}

fn window(files: Vec<PathBuf>, prefs: Prefs, pictures: Option<Pictures>) -> Result<(), Box<dyn std::error::Error>> {
    // The picture is on its way while the window is still being made.
    crate::viewer::worker::prepare();
    let window = egui::ViewportBuilder::default().with_title("Power Explorer").with_inner_size(vec2(1100.0, 760.0)).with_min_inner_size(vec2(640.0, 420.0));
    let started = eframe::run_native(
        "Power Explorer viewer",
        crate::options(window),
        Box::new(move |cc| {
            let ctx = &cc.egui_ctx;
            i18n::set_farsi(prefs.language == Language::Farsi);
            let dark = prefs.theme.is_dark();
            ui::install(ctx, dark);
            ctx.send_viewport_cmd(ViewportCommand::SetTheme(if dark { egui::SystemTheme::Dark } else { egui::SystemTheme::Light }));
            tray::wakes(ctx);
            // Models need it.
            if let Some(gpu) = &cc.wgpu_render_state {
                super::shape::with(gpu);
            }
            let mut viewer = Viewer::default();
            viewer.open(ctx, files, 0);
            Ok(Box::new(Small { viewer, title: String::new(), full: false, raised: false, pictures }))
        }),
    );
    if let Err(e) = &started {
        crate::cannot_open(e);
    }
    Ok(started?)
}

impl Small {
    fn picture(&mut self, ctx: &egui::Context) {
        use std::sync::atomic::Ordering::Relaxed;
        let Some(shots) = &mut self.pictures else { return };
        ctx.request_repaint_after(Duration::from_millis(50));
        if !shots.asked && shots.since.elapsed() > Duration::from_millis(1500) {
            shots.asked = true;
            let (saved, path) = (shots.saved.clone(), shots.folder.join("viewer-window.png"));
            ctx.request_screenshot(move |image| {
                let _ = crate::tour::write_png(&path, &image);
                saved.store(true, Relaxed);
            });
        }
        if shots.saved.load(Relaxed) {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }
}

impl eframe::App for Small {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if !std::mem::replace(&mut self.raised, true) {
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        }
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_owned()).filter(|p| !p.as_os_str().is_empty()).collect());
        if !dropped.is_empty() {
            self.viewer.take(&ctx, dropped);
        }
        let title = self.viewer.file().map_or_else(|| tr("Viewer"), |f| name_of(f));
        if title != self.title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.title = title;
        }
        if self.viewer.fullscreen() != self.full {
            self.full = self.viewer.fullscreen();
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(self.full));
        }
        let ground = if self.full { egui::Color32::BLACK } else { ui::c().ground };
        egui::CentralPanel::no_frame().frame(Frame::new().fill(ground)).show(ui, |ui| if self.full { self.viewer.show_fullscreen(ui) } else { self.viewer.show(ui) });
        if self.viewer.escaped {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        self.picture(&ctx);
    }
}
