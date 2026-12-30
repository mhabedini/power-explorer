//! The windows for new downloads. Each is a window of its own, so that the program and the other
//! ones can be used while it is open.

use super::Downloads;
use super::add::Add;
use crate::i18n::{self, tr};
use crate::media::links;
use crate::tray::Handed;
use crate::{icons, ui, win};
use eframe::egui::{self, Key, Margin, SystemTheme, Ui, ViewportBuilder, ViewportCommand, ViewportId, vec2};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// What the window and the page both know.
struct Inside {
    add: Add,
    over: bool,
    dark: Option<bool>,
    title: String,
}

struct Sheet {
    window: ViewportId,
    inside: Arc<Mutex<Inside>>,
}

#[derive(Default)]
pub struct Sheets {
    made: u64,
    open: Vec<Sheet>,
}

fn lock(inside: &Mutex<Inside>) -> MutexGuard<'_, Inside> {
    inside.lock().unwrap_or_else(|e| e.into_inner())
}

impl Sheets {
    /// Opens a window with these in it. One that has the same link already comes to the front.
    pub fn open(&mut self, ctx: &egui::Context, all: Vec<Handed>) {
        let [first, ..] = &all[..] else { return };
        let known = self.open.iter().find(|s| if first.link.trim().is_empty() { lock(&s.inside).add.is_empty() } else { all.len() == 1 && lock(&s.inside).add.has(&first.link) });
        if let Some(sheet) = known {
            ctx.send_viewport_cmd_to(sheet.window, ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd_to(sheet.window, ViewportCommand::Focus);
            return ctx.request_repaint();
        }
        let mut add = Add::new();
        all.into_iter().for_each(|what| add.take(ctx, what));
        self.made += 1;
        let inside = Inside { add, over: false, dark: None, title: String::new() };
        self.open.push(Sheet { window: ViewportId::from_hash_of(("new download", self.made)), inside: Arc::new(Mutex::new(inside)) });
        ctx.request_repaint();
    }

    pub fn has(&self, link: &str) -> bool {
        self.open.iter().any(|s| lock(&s.inside).add.has(link))
    }

    #[cfg(test)]
    pub fn count(&self) -> usize {
        self.open.len()
    }

    /// For the picture tour.
    pub fn first(&mut self, act: impl FnOnce(&mut Add)) {
        if let Some(sheet) = self.open.first() {
            act(&mut lock(&sheet.inside).add);
        }
    }

    /// For the picture tour.
    pub fn take_first(&mut self) -> Option<Add> {
        let sheet = (!self.open.is_empty()).then(|| self.open.remove(0))?;
        let mut inside = lock(&sheet.inside);
        inside.over = true;
        Some(std::mem::replace(&mut inside.add, Add::new()))
    }

    /// Keeps the windows open, whichever page is shown. Gives what is to be played.
    pub fn show(&mut self, ctx: &egui::Context) -> Option<String> {
        let mut play = None;
        self.open.retain(|sheet| {
            let mut inside = lock(&sheet.inside);
            if inside.over {
                play = inside.add.play.take().or(play.take());
            }
            !inside.over
        });
        for sheet in &self.open {
            let window = ViewportBuilder::default()
                .with_title(tr("Add downloads"))
                .with_inner_size(vec2(744.0, 640.0))
                .with_min_inner_size(vec2(600.0, 460.0))
                .with_clamp_size_to_monitor_size(true)
                .with_icon(icon());
            let inside = sheet.inside.clone();
            ctx.show_viewport_deferred(sheet.window, window, move |ui, _| fill(ui, &mut lock(&inside)));
        }
        play
    }
}

pub(super) fn icon() -> Arc<egui::IconData> {
    static ICON: std::sync::OnceLock<Arc<egui::IconData>> = std::sync::OnceLock::new();
    ICON.get_or_init(|| Arc::new(icons::for_window())).clone()
}

fn fill(ui: &mut Ui, inside: &mut Inside) {
    let ctx = ui.ctx().clone();
    if inside.over {
        return ctx.request_repaint_of(ViewportId::ROOT);
    }
    dress(&ctx, &mut inside.dark);
    let title = inside.add.name().map_or_else(|| tr("Add downloads"), |name| i18n::whole(&name));
    if inside.title != title {
        ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
        inside.title = title;
    }
    let dropped: Vec<String> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_string_lossy().into_owned()).filter(|p| links::is_torrent_file(p)).collect());
    for link in dropped {
        inside.add.take(&ctx, Handed { link, ..Default::default() });
    }
    // An open menu takes this key first.
    let menu = egui::Popup::is_any_open(&ctx);
    let mut over = ctx.input(|i| i.viewport().close_requested() || !menu && i.key_pressed(Key::Escape));
    egui::CentralPanel::no_frame().frame(egui::Frame::new().fill(ui::c().card).inner_margin(Margin { left: 22, right: 22, top: 16, bottom: 18 })).show(ui, |ui| {
        ui.with_layout(ui::column(), |ui| over |= inside.add.show(ui));
    });
    hand_copied(&ctx);
    if over {
        inside.over = true;
        ctx.request_repaint_of(ViewportId::ROOT);
    }
}

/// The bar with the title is drawn by Windows, in the colours of the program.
fn dress(ctx: &egui::Context, shown: &mut Option<bool>) {
    let dark = ui::c().dark;
    if shown.replace(dark) != Some(dark) {
        ctx.send_viewport_cmd(ViewportCommand::SetTheme(if dark { SystemTheme::Dark } else { SystemTheme::Light }));
    }
}

/// The library keeps what is copied to itself, unlike in the first window.
fn hand_copied(ctx: &egui::Context) {
    ctx.output_mut(|o| {
        o.commands.retain(|c| match c {
            egui::OutputCommand::CopyText(text) => {
                win::copy_text(text);
                false
            }
            _ => true,
        });
    });
}

/// The page of the downloads, for the window of the program and for one of its own beside a film.
#[derive(Clone, Default)]
pub struct Shared {
    page: Arc<Mutex<Downloads>>,
    beside: Arc<Mutex<Beside>>,
}

#[derive(Default)]
struct Beside {
    open: bool,
    dark: Option<bool>,
}

impl Shared {
    pub fn lock(&self) -> MutexGuard<'_, Downloads> {
        self.page.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn window() -> ViewportId {
        ViewportId::from_hash_of("downloads beside")
    }

    pub fn open_beside(&self, ctx: &egui::Context) {
        let mut beside = self.beside.lock().unwrap_or_else(|e| e.into_inner());
        if !std::mem::replace(&mut beside.open, true) {
            beside.dark = None;
        }
        ctx.send_viewport_cmd_to(Self::window(), ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd_to(Self::window(), ViewportCommand::Focus);
        ctx.request_repaint();
    }

    /// Keeps that window open, until the page is `shown` in the first one.
    pub fn show_beside(&self, ctx: &egui::Context, shown: bool) {
        let mut beside = self.beside.lock().unwrap_or_else(|e| e.into_inner());
        beside.open &= !shown;
        if !beside.open {
            return;
        }
        let window = ViewportBuilder::default()
            .with_title(tr("Download manager"))
            .with_inner_size(vec2(1060.0, 680.0))
            .with_min_inner_size(vec2(860.0, 520.0))
            .with_clamp_size_to_monitor_size(true)
            .with_icon(icon());
        let all = self.clone();
        ctx.show_viewport_deferred(Self::window(), window, move |ui, _| all.fill(ui));
    }

    fn fill(&self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let mut beside = self.beside.lock().unwrap_or_else(|e| e.into_inner());
        dress(&ctx, &mut beside.dark);
        egui::CentralPanel::no_frame().frame(egui::Frame::new().fill(ui::c().ground).inner_margin(Margin { left: 0, right: 0, top: 10, bottom: 0 })).show(ui, |ui| {
            let mut page = self.lock();
            if let Some(link) = page.show(ui) {
                page.play_now(link);
                ctx.request_repaint_of(ViewportId::ROOT);
            }
        });
        hand_copied(&ctx);
        // The list only wakes the first window.
        ctx.request_repaint_after(Duration::from_millis(500));
        if ctx.input(|i| i.viewport().close_requested()) {
            beside.open = false;
            ctx.request_repaint_of(ViewportId::ROOT);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_download_has_its_own_window() {
        let ctx = egui::Context::default();
        let link = |link: &str| vec![Handed { link: link.into(), ..Default::default() }];
        let mut sheets = Sheets::default();
        sheets.open(&ctx, link("https://a.example/one.zip"));
        sheets.open(&ctx, link("https://a.example/two.zip"));
        sheets.open(&ctx, link(""));
        assert_eq!(sheets.count(), 3);
        // Asked for again, the window that is there is meant.
        sheets.open(&ctx, link("https://a.example/one.zip"));
        sheets.open(&ctx, link(""));
        assert_eq!(sheets.count(), 3);
        assert!(sheets.has("https://a.example/two.zip") && !sheets.has("https://a.example/three.zip"));
        // What is dropped together stays together.
        sheets.open(&ctx, ["https://a.example/3.zip", "https://a.example/4.zip"].into_iter().flat_map(link).collect());
        assert_eq!(sheets.count(), 4);
        // One is closed, and the others stay.
        lock(&sheets.open[0].inside).over = true;
        lock(&sheets.open[0].inside).add.play = Some("x".into());
        ctx.set_embed_viewports(false);
        let mut play = None;
        let _ = ctx.run_ui(egui::RawInput::default(), |ui| play = sheets.show(ui.ctx()).or(play.take()));
        assert_eq!((sheets.count(), play.as_deref()), (3, Some("x")));
        assert!(!sheets.has("https://a.example/one.zip"));
    }
}
