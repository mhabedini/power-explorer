//! The explorer on the page of the settings.

use crate::explorer::{in_windows::{self, Reach}, settings, stand_in};
use crate::fluent;
use crate::icons::Icon;
use crate::job::Later;
use crate::model::Status;
use crate::viewer::offer;
use crate::{ui, win};
use eframe::egui::Ui;

#[derive(Default)]
pub struct Section {
    /// Whether folders open here. `None` until it was looked up.
    on: Later<Option<bool>>,
    /// The same for the preview pane of File Explorer.
    preview: Later<Option<Reach>>,
    /// And for the Viewer in "Open with".
    offered: Later<Option<bool>>,
    asked: bool,
    trouble: Option<String>,
}

/// Beside the window, which waits a moment for it. What went wrong comes back.
pub fn done(change: impl FnOnce() -> Result<(), String> + Send + 'static) -> Option<String> {
    let (tell, news) = std::sync::mpsc::channel();
    std::thread::spawn(move || tell.send(change()));
    news.recv_timeout(std::time::Duration::from_secs(5)).ok()?.err()
}

impl Section {
    pub fn show(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if !std::mem::replace(&mut self.asked, true) {
            self.on.look(&ctx, || Some(stand_in::is_on()));
            self.preview.look(&ctx, || Some(in_windows::reach()));
            self.offered.look(&ctx, || Some(offer::is_on()));
        }
        ui::section(ui, "Files");
        if let Some(mut on) = *self.on.get() {
            let note = "Folders and drives open here instead of in File Explorer, also with Windows+E. The desktop, the taskbar, and the windows where other programs open or save a file stay as they are.";
            let turned = ui::setting(ui, Some(Icon::AppFiles), "Use this in place of File Explorer", note, 70.0, |ui| fluent::switch(ui, &mut on, "Use this in place of File Explorer"));
            if turned {
                self.trouble = done(move || stand_in::turn(on));
                self.on.look(&ctx, || Some(stand_in::is_on()));
            }
        }
        if let Some(before) = *self.preview.get() {
            let mut on = before != Reach::Nothing;
            let title = "Show files in the preview of File Explorer";
            let note = "For files that have no preview there yet: Office, Markdown, code, books, databases, 3D models and more. Alt+P opens the preview pane.";
            let mut turned = ui::setting(ui, Some(Icon::AppViewer), title, note, 70.0, |ui| fluent::switch(ui, &mut on, title));
            let mut all = before == Reach::All;
            if on && !turned {
                let title = "Also where it has a preview already";
                let note = "Pictures, PDFs, plain texts and web pages, for example. What was there before comes back when this is turned off.";
                turned = ui::setting(ui, None, title, note, 70.0, |ui| fluent::switch(ui, &mut all, title));
            }
            if turned {
                let to = if !on { Reach::Nothing } else if all { Reach::All } else { Reach::Gaps };
                self.trouble = done(move || in_windows::turn(to));
                self.preview.look(&ctx, || Some(in_windows::reach()));
            }
        }
        if let Some(mut on) = *self.offered.get() {
            let title = "Offer the Viewer for its files";
            let note = "Windows then lists Power Viewer in Open with, for pictures, PDFs, Office files, books and the others.";
            if ui::setting(ui, Some(Icon::AppViewer), title, note, 70.0, |ui| fluent::switch(ui, &mut on, title)) {
                self.trouble = done(move || offer::turn(on));
                self.offered.look(&ctx, || Some(offer::is_on()));
            } else if on {
                ui::setting(ui, None, "Open files with the Viewer", "Windows opens its settings. Only you can choose there.", 110.0, |ui| {
                    if ui::secondary(ui, "Choose").clicked() {
                        let _ = win::shell_open("ms-settings:defaultapps?registeredAppUser=Power%20Viewer");
                    }
                });
            }
        }
        if let Some(why) = &self.trouble {
            ui::notice(ui, Status::Warn, why);
        }
        let before = settings::get();
        let mut now = before.clone();
        let mut line = |icon, title: &str, note: &str, on: &mut bool| {
            ui::setting(ui, Some(icon), title, note, 70.0, |ui| fluent::switch(ui, on, title));
        };
        line(Icon::AppVideo, "Open files in our own tabs", "Films, music, pictures, PDFs, archives and torrents. Everything else opens with the program that Windows has for it.", &mut now.ours);
        line(Icon::Home, "Open the last tabs again", "Otherwise the program begins at Home.", &mut now.again);
        line(Icon::Guide, "Show hidden files", "", &mut now.hidden);
        line(Icon::Report, "Show the ends of names", "Such as .txt or .jpg.", &mut now.endings);
        if now != before {
            settings::change(|s| (s.ours, s.again, s.hidden, s.endings) = (now.ours, now.again, now.hidden, now.endings));
        }
    }
}
