//! The rows around the list: where it is and the search, the buttons, and the foot.

use super::browse::Browse;
use super::menus::{Menu, SIZES, sort_rows, view_rows};
use super::popup::Row;
use super::{Do, Explorer, Wish, archives};
use crate::archives::shell::Act;
use crate::explorer::place::Place;
use crate::explorer::settings::{Face, How};
use crate::explorer::{clip, pins, work};
use crate::files::size_text;
use crate::fluent::{self, Words, line, line_far, within};
use crate::i18n::{self, tr};
use crate::icons::{self, Icon};
use crate::ui;
use crate::widths::Pane;
use eframe::egui::{self, Align2, Id, Key, Margin, Rect, Sense, Stroke, StrokeKind, TextEdit, Ui, Vec2, vec2};
use std::sync::atomic::Ordering::Relaxed;

pub(super) const SEARCH: Pane = Pane::new("explorer-search", 230.0, 120.0);
/// The address keeps so much beside the search.
const WAY: f32 = 260.0;

impl Explorer {
    // --- Where it is ---

    pub(super) fn address_row(&mut self, ui: &mut Ui, rect: Rect, tab: u64, browse: &mut Browse, face: &Face) {
        let ctx = ui.ctx().clone();
        let row = rect.shrink2(vec2(10.0, 0.0));
        let button = |ui: &Ui, start: f32, sign: char, hint: &str, on: bool| {
            let at = Rect::from_center_size(ui::part(row, start, 34.0).center(), Vec2::splat(34.0));
            if on {
                return fluent::icon_at(ui, at, Id::unique(("address button", tab, hint)), sign, hint).clicked();
            }
            ui::glyph(ui, at.center(), sign, 13.0, ui::mix(ui::c().ground, ui::c().ink, 0.36));
            false
        };
        if button(ui, 0.0, '\u{E90C}', if face.side { "Hide the side" } else { "Show the side" }, true) {
            self.act(&ctx, tab, browse, Do::Side);
        }
        if button(ui, 38.0, '\u{E74A}', "Up (Alt+Up)", browse.place.above().is_some()) {
            browse.up(&ctx);
        }
        if button(ui, 76.0, '\u{E72C}', "Look again (F5)", true) {
            self.act(&ctx, tab, browse, Do::Refresh);
        }
        let start = 118.0;
        let search = SEARCH.wide(row.width() - start, WAY);
        let way = Rect::from_center_size(ui::part(row, start, row.width() - start - search - 10.0).center(), vec2(row.width() - start - search - 10.0, 34.0));
        self.way(ui, way, tab, browse);
        let field = Rect::from_center_size(ui::part(row, row.width() - search, search).center(), vec2(search, 34.0));
        self.search_field(ui, field, tab, browse);
        SEARCH.handle(ui, field, true, row.width() - start, WAY);
    }

    /// The way to the folder, each part of which can be clicked, or the address as text.
    fn way(&mut self, ui: &mut Ui, rect: Rect, tab: u64, browse: &mut Browse) {
        let p = ui::c();
        let ctx = ui.ctx().clone();
        if browse.address.is_some() {
            return self.address_field(ui, rect, tab, browse);
        }
        let ground = ui.interact(rect, Id::unique(("way", tab)), Sense::click());
        ground.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr("Type an address (Ctrl+L)")));
        ui.painter().rect(rect, 5.0, p.control, Stroke::new(1.0, if ground.hovered() { p.muted.gamma_multiply(0.5) } else { p.control_line }), StrokeKind::Inside);
        let mut parts: Vec<(Place, String)> = vec![(Place::Home, tr("Home"))];
        if browse.place != Place::Home {
            parts = browse.place.way().into_iter().map(|p| (p.clone(), p.name())).collect();
        }
        // The first ones give way to those that say more.
        let widths: Vec<f32> = parts.iter().enumerate().map(|(i, (_, n))| ui::as_is_galley(ui, n, 13.5, i + 1 == parts.len(), p.ink, f32::INFINITY).0.size().x.ceil().min(220.0) + 14.0 + 16.0).collect();
        let room = rect.width() - 34.0 - 30.0;
        let mut first = 0;
        while first + 1 < parts.len() && widths[first..].iter().sum::<f32>() + if first > 0 { 30.0 } else { 0.0 } > room {
            first += 1;
        }
        let icon = Rect::from_center_size(ui::part(rect, 9.0, 18.0).center(), Vec2::splat(18.0));
        match self.icon_of(&ctx, &browse.place, 18.0) {
            Some(t) => fluent::picture(ui, icon, &t, 0.0, egui::Color32::WHITE),
            None => icons::paint(ui, Icon::Home, icon),
        }
        let mut start = 32.0;
        let mut go = None;
        if first > 0 {
            let at = ui::part(rect, start, 28.0).shrink2(vec2(1.0, 3.0));
            let response = fluent::icon_at(ui, at, Id::unique(("way more", tab)), '\u{E712}', "The folders above");
            if response.clicked() {
                let rows = parts[..first].iter().rev().map(|(place, name)| Row::named(name, Do::GoTo(place.clone()))).collect();
                self.menu = Some(Menu::plain(tab, at.left_bottom() + vec2(0.0, 4.0), rows));
            }
            start += 30.0;
        }
        let last = parts.len() - 1;
        for (i, (place, name)) in parts.iter().enumerate().skip(first) {
            let width = widths[i] - 16.0;
            let at = ui::part(rect, start, width.min((rect.width() - start - 24.0).max(20.0))).shrink2(vec2(0.0, 3.0));
            let response = ui.interact(at, Id::unique(("way part", tab, i)), Sense::click());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
            let into = place.folder().is_some_and(|f| self.offer(at, f));
            if into || response.hovered() {
                ui.painter().rect_filled(at, 4.0, if into { ui::mix(p.control, p.accent, 0.3) } else { p.ink.gamma_multiply(0.07) });
            }
            line(ui, ui::part(at, 7.0, at.width() - 12.0).with_min_y(at.center().y - 9.5), &Words::Name(i18n::own_way(name)), 13.5, i == last, p.ink);
            if response.has_focus() {
                ui::focus_ring(ui, at);
            }
            if response.middle_clicked() {
                self.wishes.push(Wish::Tab(place.clone(), false));
            } else if response.clicked() {
                // The last one is where it is already.
                if i == last { browse.address = Some(browse.place.address()) } else { go = Some(place.clone()) }
                browse.focus_address = i == last;
            }
            start += width;
            // What lies beside the next one, as in Explorer.
            if i < last || place.folder().is_some() {
                let arrow = ui::part(rect, start, 16.0).shrink2(vec2(0.0, 5.0));
                let response = ui.interact(arrow, Id::unique(("way arrow", tab, i)), Sense::CLICK);
                if response.hovered() {
                    ui.painter().rect_filled(arrow, 4.0, p.ink.gamma_multiply(0.07));
                }
                ui::glyph(ui, arrow.center(), if i18n::rtl() { '\u{E76B}' } else { '\u{E76C}' }, 8.0, p.muted);
                if response.clicked() {
                    self.below_menu(tab, browse, place, arrow.left_bottom() + vec2(0.0, 6.0));
                }
                start += 16.0;
            }
        }
        if let Some(place) = go {
            browse.go(&ctx, place);
        }
        if ground.clicked() {
            (browse.address, browse.focus_address) = (Some(browse.place.address()), true);
        }
    }

    /// The folders in one of the way.
    fn below_menu(&mut self, tab: u64, browse: &Browse, place: &Place, at: egui::Pos2) {
        let rows: Vec<Row> = match place {
            Place::Folder(path) => {
                let hidden = crate::explorer::settings::face().hidden;
                pins::folders_in(path, hidden).into_iter().take(400).map(|(name, path)| Row::named(&name, Do::GoTo(Place::Folder(path)))).collect()
            }
            _ if *place == Place::pc() => {
                let devices = self.devices.get().iter().map(|d| Row::named(&d.name(), Do::GoTo(d.clone())));
                self.drives.get().iter().map(|d| Row::words(d.name(), Do::GoTo(Place::Folder(d.root())))).chain(devices).collect()
            }
            _ => Vec::new(),
        };
        if !rows.is_empty() && !browse.is_slow() {
            self.menu = Some(Menu::plain(tab, at, rows));
        }
    }

    fn address_field(&mut self, ui: &mut Ui, rect: Rect, tab: u64, browse: &mut Browse) {
        let ctx = ui.ctx().clone();
        let id = Id::unique(("address", tab));
        let Some(text) = &mut browse.address else { return };
        let field = TextEdit::singleline(text).id(id).hint_text(tr("A folder, a file or an address")).margin(Margin::symmetric(12, 8)).desired_width(rect.width());
        let output = within(ui, rect, egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui::color_fields(ui);
            field.show(ui)
        });
        let response = output.response;
        if std::mem::take(&mut browse.focus_address) {
            response.request_focus();
            let mut state = output.state;
            let end = text.chars().count();
            state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(end))));
            state.store(&ctx, id);
            ctx.request_repaint();
        } else if ui.input(|i| i.key_pressed(Key::Escape)) {
            browse.address = None;
        } else if response.lost_focus() {
            if ui.input(|i| i.key_pressed(Key::Enter)) {
                let typed = text.clone();
                self.go_to(&ctx, browse, &typed);
                // Not found: it can be put right.
                if browse.address.is_some() {
                    response.request_focus();
                }
            } else {
                browse.address = None;
            }
        }
    }

    fn search_field(&mut self, ui: &mut Ui, rect: Rect, tab: u64, browse: &mut Browse) {
        let ctx = ui.ctx().clone();
        let p = ui::c();
        // On Home the search goes over the whole computer, which has a bar of its own.
        if browse.place == Place::Home {
            let response = ui.interact(rect, Id::unique(("search all", tab)), Sense::click());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr("Search the computer")));
            ui.painter().rect(rect, 5.0, if response.hovered() { p.control_hover } else { p.control }, Stroke::new(1.0, p.control_line), StrokeKind::Inside);
            ui::glyph(ui, ui::part(rect, 10.0, 14.0).center(), '\u{E721}', 13.0, p.muted);
            line(ui, ui::part(rect, 34.0, rect.width() - 44.0).with_min_y(rect.center().y - 9.5), &Words::ours("Search the computer"), 13.5, false, p.muted);
            if response.has_focus() {
                ui::focus_ring(ui, rect);
            }
            if response.clicked() || std::mem::take(&mut browse.focus_search) {
                self.wishes.push(Wish::Search);
            }
            return;
        }
        let hint = tr("Search in this folder");
        let clear = !browse.typed.is_empty();
        // Room for the sign before the words, and for the cross after them.
        let (near, far) = (32, 30);
        let margin = if i18n::rtl() { Margin { left: far, right: near, top: 8, bottom: 8 } } else { Margin { left: near, right: far, top: 8, bottom: 8 } };
        let field = TextEdit::singleline(&mut browse.typed).id(Id::unique(("search in", tab))).hint_text(hint).align(Align2([ui::near(), egui::Align::Center])).margin(margin).desired_width(rect.width());
        let response = within(ui, rect, ui::from_near(), |ui| {
            ui::color_fields(ui);
            ui.add(field)
        });
        ui::glyph(ui, ui::part(rect, 10.0, 14.0).center(), '\u{E721}', 13.0, p.muted);
        if std::mem::take(&mut browse.focus_search) {
            response.request_focus();
        }
        if response.changed() {
            browse.typed_anew();
        }
        if clear {
            let at = Rect::from_center_size(ui::part(rect, rect.width() - 30.0, 26.0).center(), Vec2::splat(26.0));
            if fluent::icon_at(ui, at, Id::unique(("clear search", tab)), '\u{E711}', "Clear").clicked() {
                browse.typed.clear();
                browse.typed_anew();
            }
        }
        // Down goes from the field into what was found.
        if response.has_focus() && ui.input(|i| i.key_pressed(Key::ArrowDown)) && !browse.flat.is_empty() {
            response.surrender_focus();
            browse.choose(0, false, false);
            ctx.request_repaint();
        }
    }

    // --- The buttons ---

    pub(super) fn command_row(&mut self, ui: &mut Ui, rect: Rect, tab: u64, browse: &mut Browse, face: &Face) {
        let ctx = ui.ctx().clone();
        let (some, view) = (!browse.chosen.is_empty(), browse.view(face));
        let takes = browse.place.takes_files();
        let bin = browse.place.is_bin();
        let mut does = None;
        let mut menu = None;
        within(ui, rect.shrink2(vec2(8.0, 0.0)), ui::from_near(), |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            if bin {
                if enabled(ui, some, |ui| ui::quiet(ui, Some('\u{E777}'), "Put back", "")) {
                    does = Some(Do::Restore);
                }
                if enabled(ui, some, |ui| ui::quiet(ui, Some('\u{E74D}'), "Delete for good", "")) {
                    does = Some(Do::Destroy);
                }
                if enabled(ui, !browse.all.is_empty(), |ui| ui::quiet(ui, Some('\u{E894}'), "Empty Recycle Bin", "")) {
                    does = Some(Do::EmptyBin);
                }
            } else {
                if takes {
                    if ui::quiet(ui, Some('\u{E8F4}'), "New folder", "Ctrl+Shift+N").clicked() {
                        does = Some(Do::NewFolder);
                    }
                    divider(ui);
                }
                let files = takes || browse.place == Place::network();
                for (sign, hint, what, on) in [
                    ('\u{E8C6}', "Cut (Ctrl+X)", Do::Cut, some),
                    ('\u{E8C8}', "Copy (Ctrl+C)", Do::Copy, some),
                    ('\u{E77F}', "Paste (Ctrl+V)", Do::Paste, takes && (clip::has_files() || clip::has_contents())),
                    ('\u{E8AC}', "Rename (F2)", Do::Rename, some && files),
                    ('\u{E72D}', "Share", Do::Share, some && files),
                    ('\u{E74D}', "Delete (Del)", Do::Bin, some && files),
                ] {
                    if enabled(ui, on, |ui| fluent::icon_button(ui, sign, hint, false)) {
                        does = Some(what);
                    }
                }
                if let Some(what) = work::can()[0].filter(|_| takes) {
                    let hint = format!("Undo: {}", tr(what));
                    if fluent::icon_button(ui, '\u{E7A7}', &hint, false).clicked() {
                        does = Some(Do::Undo);
                    }
                }
                let picked = if some && browse.chosen.len() < 50 { browse.picked() } else { Vec::new() };
                if !picked.is_empty() && picked.iter().all(|e| !e.dir && archives::is_archive(&e.path)) {
                    divider(ui);
                    if ui::quiet(ui, Some('\u{E7B8}'), "Unpack", "Asks where to").clicked() {
                        does = Some(Do::Archive(Act::Ask));
                    }
                }
            }
            divider(ui);
            let sort = ui::quiet(ui, Some('\u{E8CB}'), "Sort", "");
            if sort.clicked() {
                menu = Some((sort.rect, sort_rows(&view, face)));
            }
            let sign = SIZES.iter().find(|s| s.0 == view.how).map_or('\u{E8A9}', |s| s.2);
            let show = ui::quiet(ui, Some(sign), "View", "");
            if show.clicked() {
                menu = Some((show.rect, view_rows(&view, face)));
            }
            ui.with_layout(ui::from_far(), |ui| {
                if fluent::icon_button(ui, '\u{E8A0}', "Preview (Alt+P)", face.preview).clicked() {
                    does = Some(Do::Preview);
                }
            });
        });
        if let Some((under, rows)) = menu {
            let at = if i18n::rtl() { under.right_bottom() } else { under.left_bottom() };
            self.menu = Some(Menu::plain(tab, at + vec2(0.0, 4.0), rows));
        }
        if let Some(does) = does {
            self.act(&ctx, tab, browse, does);
        }
    }

    // --- The foot ---

    pub(super) fn foot(&mut self, ui: &mut Ui, rect: Rect, browse: &mut Browse, face: &Face) {
        let p = ui::c();
        let row = rect.shrink2(vec2(14.0, 0.0));
        let view = browse.view(face);
        let text = |start: f32, width: f32| ui::part(row, start, width).with_min_y(row.center().y - 8.5);
        let mut parts = Vec::new();
        if browse.goes_below() {
            match &browse.finder {
                Some(f) if f.done => parts.push(tr(&format!("{} found", browse.flat.len()))),
                Some(f) => parts.push(tr(&format!("Searching: {} found in {} folders", browse.flat.len(), f.folders.load(Relaxed)))),
                None => {}
            }
        } else if browse.ready {
            parts.push(tr(&if browse.flat.len() == 1 { "1 thing".to_owned() } else { format!("{} things", browse.flat.len()) }));
        }
        let chosen = browse.chosen.len();
        if chosen > 0 {
            let picked = browse.picked();
            let size: u64 = picked.iter().map(|e| e.size).sum();
            let dirs = picked.iter().any(|e| e.dir);
            parts.push(tr(&if dirs || size == 0 { format!("{chosen} chosen") } else { format!("{chosen} chosen, {}", size_text(size)) }));
        }
        let right = 74.0;
        let told = self.told.as_ref().map(|t| t.text.clone());
        let said = match &told {
            Some(why) => line(ui, text(0.0, row.width() - right), &Words::ours(why.clone()), 12.5, true, p.fail),
            None => line(ui, text(0.0, row.width() - right - 190.0), &Words::Name(parts.join("   ")), 12.5, false, p.muted),
        };
        if work::is_busy() && told.is_none() {
            let at = ui::part(row, said.width() + 14.0, 16.0).center();
            ui::spinner_at(ui, at, 13.0);
        }
        if told.is_none()
            && let Some(letter) = browse.place.folder().and_then(|f| f.chars().next())
            && let Some(drive) = self.drives.get().iter().find(|d| d.letter == letter.to_ascii_uppercase() && d.total > 0)
        {
            line_far(ui, text(row.width() - right - 180.0, 170.0), &Words::Ours(format!("{} free", size_text(drive.free))), 12.5, false, p.muted);
        }
        for (i, (how, sign, hint)) in [(How::Details, '\u{E9D5}', "Details"), (How::Icons(128), '\u{E8B9}', "Large pictures")].into_iter().enumerate() {
            let at = Rect::from_center_size(ui::part(row, row.width() - 60.0 + i as f32 * 30.0, 28.0).center(), Vec2::splat(26.0));
            if view.how == how {
                ui.painter().rect_filled(at, 4.0, p.ink.gamma_multiply(0.08));
            }
            if fluent::icon_at(ui, at, Id::unique(("foot", i)), sign, hint).clicked() {
                browse.set_view(face, |v| v.how = how);
            }
        }
    }
}

fn enabled(ui: &mut Ui, on: bool, add: impl FnOnce(&mut Ui) -> egui::Response) -> bool {
    ui.add_enabled_ui(on, |ui| add(ui).clicked()).inner && on
}

fn divider(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(9.0, 22.0), Sense::hover());
    ui.painter().vline(rect.center().x, rect.y_range(), Stroke::new(1.0, ui::c().line));
}
