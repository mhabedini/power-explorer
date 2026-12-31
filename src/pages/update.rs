//! What the user sees of a new version: a button in the top bar and once a card, both of which open the window that tells what
//! is new and installs it, and the part in the settings.

use crate::archives::queue::desk;
use crate::files::size_text;
use crate::fluent::{self, Words, line};
use crate::icons::{self, Icon};
use crate::model::Status;
use crate::update::{self, Change, Kind, Next, Stage, View};
use crate::{i18n, ui, win};
use eframe::egui::{self, Align2, Rect, ScrollArea, Sense, Stroke, Ui, Vec2, pos2, vec2};

const DOWN: char = '\u{E896}';
const STAR: char = '\u{E735}';
const WIDE: f32 = 560.0;

#[derive(Default)]
pub struct Page {
    /// The window is open.
    open: bool,
    /// At which made-up state the picture tour is.
    step: usize,
}

fn heading(kind: Kind) -> (&'static str, char) {
    match kind {
        Kind::New => ("New features", STAR),
        Kind::Better => ("Improved", '\u{E74A}'),
        Kind::Fixed => ("Fixed", '\u{E73E}'),
    }
}

impl Page {
    pub fn open(&mut self) {
        self.open = true;
        update::told();
    }

    /// In the top bar, as long as there is something to tell.
    pub fn button(&mut self, ui: &mut Ui) {
        let Some(fresh) = update::news() else { return };
        let p = ui::c();
        let (text, symbol) = if fresh { ("What is new", STAR) } else { ("Update", DOWN) };
        let laid = fluent::fitted(ui, &Words::ours(text), 13.0, true, p.on_accent, 220.0);
        let (rect, response) = ui.allocate_exact_size(vec2(laid.0.size().x + 40.0, 28.0), Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, i18n::tr(text)));
        let fill = if response.hovered() { ui::mix(p.accent, p.ground, 0.12) } else { p.accent };
        ui.painter().rect_filled(rect, 14.0, fill);
        ui::glyph(ui, ui::part(rect, 11.0, 14.0).center(), symbol, 12.0, p.on_accent);
        let size = laid.0.size();
        ui::draw_as_is(ui, Rect::from_center_size(ui::part(rect, 29.0, size.x).center(), size), laid);
        if response.has_focus() {
            ui::focus_ring(ui, rect);
        }
        ui.add_space(6.0);
        if response.clicked() {
            self.open();
        }
    }

    /// The window, and before it the card at the bottom that tells once of a new version. `quiet` is while a film plays.
    pub fn show(&mut self, ctx: &egui::Context, quiet: bool) {
        if self.open {
            return self.window(ctx);
        }
        if quiet || !update::is_untold() {
            return;
        }
        let Some(next) = update::view().next else { return };
        corner(ctx, "update card", 340.0, |ui| self.card(ui, &next));
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    fn card(&mut self, ui: &mut Ui, next: &Next) {
        let p = ui::c();
        ui.spacing_mut().item_spacing.y = 4.0;
        head(ui, 40.0, &format!("Version {} is here", next.version), 16.0, if has_new(next) { "With new features" } else { "Improvements and fixes" });
        ui.add_space(6.0);
        let titles: Vec<&str> = next.of(Kind::New).map(|c| if c.title.is_empty() { &c.text } else { &c.title }).map(String::as_str).collect();
        for title in titles.iter().take(3) {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
            ui::glyph(ui, ui::part(rect, 13.0, 14.0).center(), STAR, 11.0, p.accent);
            fluent::line_written(ui, ui::part(rect, 52.0, rect.width() - 52.0).with_min_y(rect.top() + 2.0), title, 13.5, p.ink);
        }
        ui.add_space(8.0);
        ui.allocate_ui_with_layout(vec2(ui.available_width(), 32.0), ui::from_far(), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if ui::primary(ui, "See what is new").clicked() {
                self.open();
            }
            if ui::secondary(ui, "Later").clicked() {
                update::told();
            }
        });
    }

    fn window(&mut self, ctx: &egui::Context) {
        let view = update::view();
        let Some(next) = &view.next else {
            self.open = false;
            return;
        };
        let mut close = false;
        let away = fluent::dialog(ctx, "update", WIDE, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            if view.fresh {
                head(ui, 56.0, &format!("What is new in version {}", next.version), 20.0, "You have this version now.");
            } else {
                let note = format!("You have version {}. The download is {}.", env!("CARGO_PKG_VERSION"), size_text(next.size));
                head(ui, 56.0, &format!("Version {} is here", next.version), 20.0, &note);
            }
            ui.add_space(6.0);
            let room = (ctx.content_rect().height() - 330.0).clamp(120.0, 420.0);
            ScrollArea::vertical().max_height(room).show(ui, |ui| {
                ui.set_width(ui.available_width() - 14.0);
                ui.with_layout(ui::column(), |ui| list(ui, next));
            });
            ui.add_space(8.0);
            close = foot(ui, &view, next);
        });
        // While it is downloaded or installed, a click beside the window does nothing.
        let works = matches!(view.stage, Stage::Loading(_) | Stage::Installing);
        if close || away && !works {
            self.open = false;
            update::seen();
        }
    }

    /// The part in the settings.
    pub fn settings(&mut self, ui: &mut Ui) {
        let view = update::view();
        ui::section(ui, "Updates");
        let offered = view.next.as_ref().filter(|_| !view.fresh);
        let note = match (&view.stage, offered) {
            (Stage::Asking, _) => "Asking GitHub…".to_owned(),
            (Stage::Unanswered(why), _) => why.clone(),
            (_, Some(next)) => format!("Version {} is here", next.version),
            _ if view.asked > 0 => "This is the newest version.".to_owned(),
            _ => "Not looked for a newer one yet.".to_owned(),
        };
        let title = format!("Power Explorer {}", env!("CARGO_PKG_VERSION"));
        ui::setting(ui, Some(Icon::Logo), &title, &note, 190.0, |ui| {
            if offered.is_some() {
                if ui::primary(ui, "See what is new").clicked() {
                    self.open();
                }
            } else {
                ui.add_enabled_ui(view.stage != Stage::Asking, |ui| {
                    if ui::secondary(ui, "Check now").clicked() {
                        update::look(true);
                    }
                });
            }
        });
        let mut on = view.look;
        let note = "Once a day it asks GitHub for the newest version. Nothing about you or this computer is sent along.";
        ui::setting(ui, Some(Icon::AppDownloads), "Look for new versions", note, 60.0, |ui| {
            if fluent::switch(ui, &mut on, "Look for new versions") {
                update::set_look(on);
            }
        });
    }

    /// The next made-up state for the picture tour.
    pub fn tour_step(&mut self) {
        // First the card, and the window from the second one on.
        update::pretend(if self.step == 0 { usize::MAX } else { self.step - 1 });
        self.open = (1..=5).contains(&self.step);
        self.step += 1;
    }
}

fn has_new(next: &Next) -> bool {
    next.of(Kind::New).next().is_some()
}

/// A card in the lower corner of the window, over everything else.
pub fn corner(ctx: &egui::Context, name: &str, width: f32, add: impl FnOnce(&mut Ui)) {
    let far = if i18n::rtl() { Align2::LEFT_BOTTOM } else { Align2::RIGHT_BOTTOM };
    let away = vec2(if i18n::rtl() { 20.0 } else { -20.0 }, -20.0);
    egui::Area::new(egui::Id::unique(name)).anchor(far, away).order(egui::Order::Foreground).show(ctx, |ui| {
        let p = ui::c();
        let frame = egui::Frame::new().fill(p.card).stroke(Stroke::new(1.0, fluent::edge(0.5))).corner_radius(fluent::ROUND).inner_margin(18);
        let frame = frame.shadow(egui::Shadow { offset: [0, 6], blur: 22, spread: 0, color: egui::Color32::from_black_alpha(60) });
        frame.show(ui, |ui| {
            ui.set_width(width);
            ui.with_layout(ui::column(), add);
        });
    });
}

/// The sign of the program with a heading and a line below it.
pub fn head(ui: &mut Ui, side: f32, title: &str, size: f32, note: &str) {
    let p = ui::c();
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), side), Sense::hover());
    icons::paint(ui, Icon::Logo, Rect::from_center_size(ui::part(rect, 0.0, side).center(), Vec2::splat(side)));
    let text = ui::part(rect, side + 12.0, rect.width() - side - 12.0);
    let first = line(ui, text.with_min_y(rect.center().y - size - 3.0), &Words::ours(title), size, true, p.ink);
    line(ui, text.with_min_y(first.bottom() + 1.0), &Words::ours(note), 13.0, false, p.muted);
}

/// Everything that changed. It is written in English, and stands from left to right in every language.
fn list(ui: &mut Ui, next: &Next) {
    let p = ui::c();
    ui.spacing_mut().item_spacing.y = 6.0;
    for kind in Kind::ALL {
        let all: Vec<&Change> = next.of(kind).collect();
        if all.is_empty() {
            continue;
        }
        let (name, symbol) = heading(kind);
        let color = match kind {
            Kind::New => p.accent,
            Kind::Better => ui::status_color(Status::Pass),
            Kind::Fixed => p.muted,
        };
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
        ui::glyph(ui, ui::part(rect, 0.0, 16.0).center(), symbol, 13.0, color);
        line(ui, ui::part(rect, 24.0, rect.width() - 24.0).with_min_y(rect.top() + 4.0), &Words::ours(name), 14.0, true, color);
        for change in all {
            entry(ui, change);
        }
        ui.add_space(4.0);
    }
    if next.changes.is_empty() {
        ui::paragraph(ui, "What changed stands on the page of this version.");
    }
}

fn entry(ui: &mut Ui, change: &Change) {
    let p = ui::c();
    let width = ui.available_width() - 24.0;
    let title = (!change.title.is_empty()).then(|| ui::own_way_galley(ui, &change.title, 14.0, true, p.ink, width));
    let text = (!change.text.is_empty()).then(|| ui::own_way_galley(ui, &change.text, 14.0, false, if title.is_some() { p.muted } else { p.ink }, width));
    let height: f32 = title.iter().chain(&text).map(|(g, _)| g.size().y).sum();
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), height + 4.0), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, format!("{} {}", change.title, change.text)));
    let mut place = ui::part(rect, 24.0, width);
    for laid in title.into_iter().chain(text) {
        let high = laid.0.size().y;
        let own = if laid.1 { place } else { Rect::from_min_size(pos2(if i18n::rtl() { place.right() - laid.0.size().x } else { place.left() }, place.top()), laid.0.size()) };
        ui::draw_as_is(ui, own, laid);
        place = place.with_min_y(place.top() + high);
    }
}

/// What can be done about it, and how far it is. True when the window is to close.
fn foot(ui: &mut Ui, view: &View, next: &Next) -> bool {
    let p = ui::c();
    let mut close = false;
    let installed = update::is_installed();
    let packing = desk().has_open() > 0;
    match &view.stage {
        _ if view.fresh => {}
        Stage::Loading(got) => {
            ui::text(ui, "Downloading the new version…", 14.0, false, p.ink);
            ui::bar(ui, *got as f32 / next.size.max(1) as f32, p.accent);
            ui::text(ui, &format!("{} of {}", size_text(*got), size_text(next.size)), 13.0, false, p.muted);
        }
        Stage::Installing => ui::working(ui, "The setup is open. Power Explorer closes, and opens again by itself."),
        _ if !installed => ui::small(ui, "This copy was not installed, so it cannot replace itself. The setup is on GitHub."),
        _ if packing => ui::notice(ui, Status::Warn, "Your archives are still being worked on. Update when that is done."),
        Stage::Failed(why) => ui::notice(ui, Status::Fail, why),
        _ => ui::small(ui, "Windows asks for permission first. Power Explorer closes for a moment and opens again. Your settings, playlists and downloads stay."),
    }
    ui.add_space(6.0);
    ui.allocate_ui_with_layout(vec2(ui.available_width(), 34.0), ui::from_far(), |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        match &view.stage {
            _ if view.fresh => close = ui::primary(ui, "Close").clicked(),
            Stage::Loading(_) => {
                if ui::secondary(ui, "Cancel").clicked() {
                    update::stop();
                }
            }
            Stage::Installing => {}
            stage => {
                if !installed {
                    if ui::primary(ui, "Open the page").clicked() {
                        let _ = win::shell_open(&next.page);
                    }
                } else {
                    ui.add_enabled_ui(!packing, |ui| {
                        if ui::primary(ui, if matches!(stage, Stage::Failed(_)) { "Try again" } else { "Update now" }).clicked() {
                            update::go();
                        }
                    });
                }
                close = ui::secondary(ui, "Later").clicked();
            }
        }
        if (installed || view.fresh) && !matches!(view.stage, Stage::Loading(_) | Stage::Installing) {
            ui.with_layout(ui::from_near(), |ui| {
                if ui::quiet(ui, Some('\u{E8A7}'), "See it on GitHub", "").clicked() {
                    let _ = win::shell_open(&next.page);
                }
            });
        }
    });
    close
}
