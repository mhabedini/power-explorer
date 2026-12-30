//! The settings of the archives. Every change holds at once.

use super::sheets::pick_same;
use crate::archives::settings::{Settings, kept};
use crate::archives::{rar, shell};
use crate::fluent::{self, Words};
use crate::i18n::{self, tr};
use crate::model::Status;
use crate::{ui, win};
use eframe::egui::{self, DragValue, Margin, TextEdit, Ui, vec2};

pub struct SettingsPage {
    draft: Settings,
    password: String,
    name: String,
    trouble: Option<String>,
    menu: shell::Menu,
    types: bool,
    /// Windows is being asked about the menu.
    asked: Option<std::sync::mpsc::Receiver<Result<(), String>>>,
}

/// A card with a switch.
fn turn(ui: &mut Ui, title: &str, note: &str, on: &mut bool) -> bool {
    ui::setting(ui, None, title, note, 60.0, |ui| fluent::switch(ui, on, title))
}

fn group(ui: &mut Ui, name: &str) {
    ui.add_space(14.0);
    ui::text(ui, name, 16.0, true, ui::c().ink);
    ui.add_space(2.0);
}

impl SettingsPage {
    pub fn new() -> Self {
        Self { draft: (*kept().settings()).clone(), password: String::new(), name: String::new(), trouble: None, menu: shell::menu(), types: shell::has_types(), asked: None }
    }

    /// True when it is to be closed.
    pub fn show(&mut self, ui: &mut Ui) -> bool {
        let mut close = false;
        let before = self.draft.clone();
        fluent::page(ui, "archive settings", 860.0, |ui| {
            ui.horizontal(|ui| {
                let arrow = if i18n::rtl() { '\u{E72A}' } else { '\u{E72B}' };
                close = fluent::icon_button(ui, arrow, "Back to the archives", false).clicked();
                ui::text(ui, "Settings of the archives", 24.0, true, ui::c().ink);
            });
            ui.spacing_mut().item_spacing.y = 4.0;
            self.general(ui);
            self.windows(ui);
            self.downloads(ui);
            self.passwords(ui);
            self.presets(ui);
            group(ui, "RAR");
            let there = rar::program().is_some();
            ui::notice(ui, if there { Status::Pass } else { Status::Skipped }, if there {
                "WinRAR is on this computer. Its own program makes and changes RAR archives for you here."
            } else {
                "RAR archives open here. Only WinRAR may make them, so that choice shows once you have installed it."
            });
        });
        if self.draft != before {
            let new = self.draft.clone();
            kept().change(|s| *s = Settings { recent: s.recent.clone(), last: s.last.clone(), ..new });
        }
        close || ui.input(|i| i.key_pressed(egui::Key::Escape)) && ui.memory(|m| m.focused().is_none())
    }

    fn general(&mut self, ui: &mut Ui) {
        group(ui, "General");
        let s = &mut self.draft;
        turn(ui, "Show the folder afterwards", "Opens it when something was unpacked or packed.", &mut s.show_after);
        ui::setting(ui, None, "If a file is there already", "What you choose in the window for unpacking counts more.", 180.0, |ui| {
            pick_same(ui, &mut s.same, 170.0);
        });
        ui::setting(ui, None, "Archives at once", "The others wait for their turn.", 110.0, |ui| {
            ui.add_sized(vec2(84.0, 30.0), DragValue::new(&mut s.at_once).range(1..=4).speed(0.03));
        });
    }

    fn windows(&mut self, ui: &mut Ui) {
        group(ui, "Windows");
        if let Some(done) = self.asked.as_ref().and_then(|a| a.try_recv().ok()) {
            (self.asked, self.trouble, self.menu) = (None, done.err(), shell::menu());
        }
        let mut on = self.menu != shell::Menu::Off;
        ui.add_enabled_ui(self.asked.is_none(), |ui| {
            if turn(ui, "Entries in the right-click menu", "Unpack here, unpack to a folder and pack. Windows asks once for your permission.", &mut on) {
                let (tell, hear) = std::sync::mpsc::channel();
                self.asked = Some(hear);
                let ctx = ui.ctx().clone();
                std::thread::spawn(move || {
                    let _ = tell.send(win::with_shell(|| if on { shell::add_menu() } else { shell::remove_menu() }));
                    ctx.request_repaint();
                });
            }
        });
        if self.asked.is_some() {
            ui::working(ui, "Windows is being asked");
        }
        if self.menu == shell::Menu::Old {
            ui::notice(ui, Status::Skipped, "The entries are below Show more options in the menu. Windows did not allow them in its first part.");
        }
        if turn(ui, "Offer this program for archives", "Windows then lists Power Archives for ZIP, RAR, 7z and the others.", &mut self.types) {
            self.trouble = if self.types { shell::add_types() } else { shell::remove_types() }.err();
            self.types = shell::has_types();
        }
        if self.types {
            ui::setting(ui, None, "Open archives with this program", "Windows opens its settings. Only you can choose there.", 110.0, |ui| {
                if ui::secondary(ui, "Choose").clicked() {
                    let _ = win::shell_open("ms-settings:defaultapps?registeredAppUser=Power%20Archives");
                }
            });
        }
        if let Some(why) = &self.trouble {
            ui::notice(ui, Status::Fail, why);
        }
    }

    fn downloads(&mut self, ui: &mut Ui) {
        group(ui, "Downloads");
        let s = &mut self.draft;
        turn(ui, "Unpack finished downloads", "An archive from the download manager is unpacked into a folder beside it.", &mut s.downloads);
        if s.downloads {
            turn(ui, "Then move the archive to the Recycle Bin", "Only when everything came out whole.", &mut s.downloads_recycle);
        }
    }

    fn passwords(&mut self, ui: &mut Ui) {
        group(ui, "Saved passwords");
        ui::small(ui, "They are tried by themselves on archives with a password. Only you can read them, on this computer.");
        let mut gone = None;
        for (i, name) in kept().password_names().iter().enumerate() {
            let shown = if name.is_empty() { tr("Without a name") } else { i18n::whole(name) };
            ui::panel(ui, |ui| {
                ui.horizontal(|ui| {
                    ui::as_is(ui, &shown, 14.0, false, ui::c().ink);
                    ui::as_is(ui, "••••••••", 14.0, false, ui::c().muted);
                    ui.with_layout(ui::from_far(), |ui| {
                        if ui.push_id(i, |ui| fluent::icon_button(ui, '\u{E74D}', "Delete this password", false).clicked()).inner {
                            gone = Some(i);
                        }
                    });
                });
            });
        }
        if let Some(i) = gone {
            kept().drop_password(i);
        }
        ui::panel(ui, |ui| {
            ui.horizontal(|ui| {
                let field = |ui: &mut Ui, text: &mut String, hint: &str, secret| {
                    ui::text(ui, hint, 13.5, false, ui::c().muted);
                    ui.add(TextEdit::singleline(text).password(secret).margin(Margin::symmetric(8, 7)).desired_width(180.0)).widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, tr(hint)));
                };
                field(ui, &mut self.password, "Password", true);
                field(ui, &mut self.name, "Name", false);
                ui.add_enabled_ui(!self.password.is_empty(), |ui| {
                    if ui::secondary(ui, "Add").clicked() {
                        kept().save_password(&self.name, &self.password);
                        (self.password, self.name) = Default::default();
                    }
                });
            });
        });
    }

    fn presets(&mut self, ui: &mut Ui) {
        group(ui, "Presets for packing");
        if self.draft.presets.is_empty() {
            ui::small(ui, "You have none of your own yet. Choose the options while packing, then Save as a preset.");
        }
        let mut gone = None;
        for (i, preset) in self.draft.presets.iter().enumerate() {
            ui::setting(ui, None, &i18n::whole(&preset.name), "", 200.0, |ui| {
                if ui.push_id(("preset", i), |ui| fluent::icon_button(ui, '\u{E74D}', "Delete this preset", false).clicked()).inner {
                    gone = Some(i);
                }
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), egui::Sense::hover());
                fluent::line_far(ui, rect.with_min_y(rect.top() + 6.0), &Words::Name(preset.making.kind.name().into()), 13.0, false, ui::c().muted);
            });
        }
        if let Some(i) = gone {
            self.draft.presets.remove(i);
        }
    }
}
