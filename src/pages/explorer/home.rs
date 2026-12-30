//! Home: the folders of the user, the drives, the apps, and what was opened last.

use super::browse::Browse;
use super::{Do, Explorer, Wish, app_icon, app_name};
use crate::explorer::list::Entry;
use crate::explorer::pins::{Drive, Pin};
use crate::explorer::place::Place;
use crate::files::size_text;
use crate::fluent::{self, Words, line, line_far};
use crate::i18n::{self, tr};
use crate::icons;
use crate::{ui, win};
use eframe::egui::{self, Color32, CursorIcon, Id, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};

const GAP: f32 = 10.0;

/// Cards of the same size in rows. `add` draws one.
fn cards<T>(ui: &mut Ui, all: &[T], least: f32, height: f32, mut add: impl FnMut(&mut Ui, Rect, &T)) {
    let width = ui.available_width();
    let columns = (((width + GAP) / (least + GAP)).floor() as usize).max(1);
    let each = (width - GAP * (columns - 1) as f32) / columns as f32;
    for row in all.chunks(columns) {
        let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        for (i, one) in row.iter().enumerate() {
            add(ui, ui::part(rect, i as f32 * (each + GAP), each), one);
        }
    }
}

fn section(ui: &mut Ui, name: &str) {
    ui.add_space(8.0);
    ui::text(ui, name, 15.0, true, ui::c().ink);
}

fn card(ui: &Ui, rect: Rect, id: Id, name: &str) -> Response {
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    fluent::card(ui, rect, &response);
    if response.has_focus() {
        ui::focus_ring(ui, rect);
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

impl Explorer {
    pub(super) fn home(&mut self, ui: &mut Ui, tab: u64, browse: &mut Browse) {
        let quick = self.quick.get().clone();
        let drives = self.drives.get().clone();
        let devices = self.devices.get().clone();
        fluent::page(ui, "explorer home", 1160.0, |ui| {
            ui.spacing_mut().item_spacing.y = GAP;
            self.apps_part(ui);
            section(ui, "Folders");
            cards(ui, &quick.pins, 210.0, 64.0, |ui, rect, pin| self.pin_card(ui, rect, tab, browse, pin));
            section(ui, "Drives");
            let all: Vec<Result<&Drive, &Place>> = drives.iter().map(Ok).chain(devices.iter().map(Err)).collect();
            cards(ui, &all, 260.0, 84.0, |ui, rect, one| match one {
                Ok(drive) => self.drive_card(ui, rect, tab, browse, drive),
                Err(device) => self.device_card(ui, rect, tab, browse, device),
            });
            if !quick.recent.is_empty() {
                section(ui, "Opened last");
                ui.spacing_mut().item_spacing.y = 0.0;
                let p = ui::c();
                let count = quick.recent.len().min(12);
                let (sheet, _) = ui.allocate_exact_size(vec2(ui.available_width(), count as f32 * 40.0 + 8.0), Sense::hover());
                ui.painter().rect(sheet, fluent::ROUND, p.card, Stroke::new(1.0, p.card_line), StrokeKind::Inside);
                for (n, entry) in quick.recent.iter().take(count).enumerate() {
                    let row = Rect::from_min_size(sheet.min + vec2(4.0, 4.0 + n as f32 * 40.0), vec2(sheet.width() - 8.0, 40.0));
                    self.recent_row(ui, row, tab, browse, entry);
                }
            }
        });
    }

    fn apps_part(&mut self, ui: &mut Ui) {
        let p = ui::c();
        let apps = self.apps.clone();
        cards(ui, &apps, 210.0, 60.0, |ui, rect, app| {
            let name = app_name(app.nav);
            let response = card(ui, rect, Id::unique(("home app", name)), &tr(name));
            let icon = Rect::from_center_size(ui::part(rect, 14.0, 34.0).center(), Vec2::splat(34.0));
            icons::paint(ui, app_icon(app.nav), icon);
            let text = ui::part(rect, 60.0, rect.width() - 72.0);
            line(ui, text.with_min_y(rect.top() + 11.0), &Words::ours(name), 14.0, true, p.ink);
            line(ui, text.with_min_y(rect.top() + 32.0), &app.note, 12.0, false, if app.live { p.accent } else { p.muted });
            if response.clicked() || response.middle_clicked() {
                self.wishes.push(Wish::Go(app.nav));
            }
        });
    }

    fn pin_card(&mut self, ui: &mut Ui, rect: Rect, tab: u64, browse: &mut Browse, pin: &Pin) {
        let p = ui::c();
        let ctx = ui.ctx().clone();
        let place = Place::Folder(pin.path.clone());
        let response = card(ui, rect, Id::unique(("home pin", &pin.path)), &pin.name);
        if self.offer(rect.intersect(ui.clip_rect()), &pin.path) {
            ui.painter().rect_stroke(rect, fluent::ROUND, Stroke::new(2.0, p.accent), StrokeKind::Inside);
        }
        let entry = Entry { path: pin.path.clone(), name: pin.name.clone(), dir: true, own: true, ..Entry::default() };
        if let Some(icon) = self.pictures.icon(&ctx, &entry, 40.0) {
            fluent::picture(ui, Rect::from_center_size(ui::part(rect, 12.0, 40.0).center(), Vec2::splat(40.0)), &icon, 0.0, Color32::WHITE);
        }
        let text = ui::part(rect, 64.0, rect.width() - 72.0);
        line(ui, text.with_min_y(rect.top() + 13.0), &Words::Name(i18n::own_way(&pin.name)), 14.0, false, p.ink);
        let above = crate::explorer::folder_of(&pin.path).unwrap_or_default();
        line(ui, text.with_min_y(rect.top() + 34.0), &Words::Name(i18n::whole(&above)), 12.0, false, p.muted);
        self.clicked_place(&ctx, tab, browse, &place, Some(pin.pinned), &response);
    }

    fn clicked_place(&mut self, ctx: &egui::Context, tab: u64, browse: &mut Browse, place: &Place, pinned: Option<bool>, response: &Response) {
        if response.middle_clicked() || response.clicked() && ctx.input(|i| i.modifiers.command) {
            self.wishes.push(Wish::Tab(place.clone(), false));
        } else if response.clicked() {
            self.act(ctx, tab, browse, Do::GoTo(place.clone()));
        }
        if response.secondary_clicked() {
            let at = response.interact_pointer_pos().or_else(|| ctx.pointer_latest_pos()).unwrap_or_default();
            self.open_place_menu(ctx, tab, place, pinned, at);
        }
    }

    /// A drive and how full it is.
    fn drive_card(&mut self, ui: &mut Ui, rect: Rect, tab: u64, browse: &mut Browse, drive: &Drive) {
        let p = ui::c();
        let ctx = ui.ctx().clone();
        let place = Place::Folder(drive.root());
        let name = match drive.name() {
            Words::Ours(t) => tr(&t),
            Words::Name(t) => t,
        };
        let response = card(ui, rect, Id::unique(("home drive", drive.letter)), &name);
        if self.offer(rect.intersect(ui.clip_rect()), &drive.root()) {
            ui.painter().rect_stroke(rect, fluent::ROUND, Stroke::new(2.0, p.accent), StrokeKind::Inside);
        }
        if let Some(icon) = self.icon_of(&ctx, &place, 44.0) {
            fluent::picture(ui, Rect::from_center_size(ui::part(rect, 14.0, 44.0).center(), Vec2::splat(44.0)), &icon, 0.0, Color32::WHITE);
        }
        let text = ui::part(rect, 72.0, rect.width() - 88.0);
        line(ui, text.with_min_y(rect.top() + 14.0), &Words::Name(name), 14.0, false, p.ink);
        if drive.total > 0 {
            let full = 1.0 - drive.free as f32 / drive.total as f32;
            let bar = Rect::from_min_size(pos2(text.left(), rect.top() + 39.0), vec2(text.width(), 5.0));
            ui.painter().rect_filled(bar, 2.5, p.ink.gamma_multiply(0.12));
            // Red when nearly full, as Explorer shows it.
            ui.painter().rect_filled(ui::filled(bar, bar.width() * full), 2.5, if full > 0.9 { p.fail } else { p.accent });
            line(ui, text.with_min_y(rect.top() + 52.0), &Words::Ours(format!("{} free of {}", size_text(drive.free), size_text(drive.total))), 12.0, false, p.muted);
        } else {
            line(ui, text.with_min_y(rect.top() + 40.0), &Words::ours("Nothing is in it"), 12.0, false, p.muted);
        }
        self.clicked_place(&ctx, tab, browse, &place, None, &response);
    }

    /// A phone or a camera.
    fn device_card(&mut self, ui: &mut Ui, rect: Rect, tab: u64, browse: &mut Browse, device: &Place) {
        let ctx = ui.ctx().clone();
        let name = device.name();
        let response = card(ui, rect, Id::unique(("home device", device)), &name);
        if let Some(icon) = self.icon_of(&ctx, device, 44.0) {
            fluent::picture(ui, Rect::from_center_size(ui::part(rect, 14.0, 44.0).center(), Vec2::splat(44.0)), &icon, 0.0, Color32::WHITE);
        }
        let text = ui::part(rect, 72.0, rect.width() - 88.0);
        line(ui, text.with_min_y(rect.center().y - 10.0), &Words::Name(name), 14.0, false, ui::c().ink);
        self.clicked_place(&ctx, tab, browse, device, None, &response);
    }

    fn recent_row(&mut self, ui: &mut Ui, rect: Rect, tab: u64, browse: &Browse, entry: &Entry) {
        let p = ui::c();
        let ctx = ui.ctx().clone();
        let response = ui.interact(rect, Id::unique(("home recent", &entry.path)), Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &entry.name));
        if response.hovered() {
            ui.painter().rect_filled(rect, 5.0, p.subtle);
        }
        if response.has_focus() {
            ui::focus_ring(ui, rect.shrink(2.0));
        }
        if let Some(icon) = self.pictures.icon(&ctx, entry, 22.0) {
            fluent::picture(ui, Rect::from_center_size(ui::part(rect, 12.0, 22.0).center(), Vec2::splat(22.0)), &icon, 0.0, Color32::WHITE);
        }
        let endings = crate::explorer::settings::face().endings;
        let row = |start: f32, width: f32| ui::part(rect, start, width).with_min_y(rect.center().y - 9.0);
        let half = (rect.width() - 170.0) * 0.5;
        line(ui, row(46.0, half - 56.0), &Words::Name(i18n::own_way(entry.shown(endings))), 13.5, false, p.ink);
        line(ui, row(half, half - 10.0), &Words::Name(i18n::whole(&entry.from)), 12.5, false, p.muted);
        line_far(ui, row(rect.width() - 160.0, 148.0), &Words::Name(i18n::numerals(&win::local_time(entry.time))), 12.5, false, p.muted);
        if response.clicked() {
            self.open_files(vec![entry.path.clone()], browse);
        }
        if response.secondary_clicked() {
            let at = response.interact_pointer_pos().or_else(|| ctx.pointer_latest_pos()).unwrap_or_default();
            self.open_file_menu(&ctx, tab, entry, at);
        }
    }
}
