//! The list of a folder: with details, only names, or pictures. Only what is in view is drawn, so that
//! a folder with a hundred thousand files is as quick as a small one.

use super::browse::{Browse, Grid, clicked};
use super::{Do, Explorer};
use crate::explorer::drag;
use crate::explorer::columns::{ALL, Table};
use crate::explorer::list::{By, Entry, kind};
use crate::explorer::settings::{self, Face, How};
use crate::explorer::{clip, menu};
use crate::files::size_text;
use crate::fluent::{self, Words, line, line_far, within};
use crate::i18n::{self, tr};
use crate::{frame, ui, win};
use eframe::egui::{self, Color32, Context, CursorIcon, Id, Key, Margin, PointerButton, Pos2, Rect, Response, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, TextureHandle, Ui, Vec2, pos2, vec2};
use std::time::Duration;

const HEAD: f32 = 32.0;
const ROW: f32 = 32.0;
const PAD: f32 = 12.0;

pub fn list_id(tab: u64) -> Id {
    Id::unique(("explorer list", tab))
}

/// Where a thing was drawn last, for a menu that is opened with the keys.
pub fn on_screen(ctx: &Context, tab: u64, browse: &Browse, n: usize) -> Option<Rect> {
    let origin: Pos2 = ctx.data(|d| d.get_temp(list_id(tab).with("origin")))?;
    let rect = browse.grid.rect(n)?.translate(origin.to_vec2());
    let view: Rect = ctx.data(|d| d.get_temp(list_id(tab).with("view")))?;
    Some(rect).filter(|r| view.intersects(*r)).map(|r| r.with_max_x(r.min.x + r.width().min(240.0)))
}

struct Column {
    by: By,
    name: &'static str,
    start: f32,
    width: f32,
}

/// Between two columns.
const GAP: f32 = 12.0;

/// The columns as they are shown in so much room. Each is as wide as the user made it, and what is left stays empty. Only
/// while nobody has changed them, the name gives way so that all can be seen.
fn table(browse: &Browse, face: &Face, width: f32) -> Table {
    let Some(table) = face.table else {
        let usual = Table::default();
        let others: f32 = usual.shown().iter().filter(|c| c.0 != By::Name && is_shown(browse, c.0)).map(|c| c.1).sum();
        return usual.widened(By::Name, (width - 2.0 * PAD - others).clamp(180.0, usual.shown()[0].1));
    };
    table
}

fn is_shown(browse: &Browse, by: By) -> bool {
    by != By::From || browse.goes_below() || browse.place.is_bin()
}

/// Where each of them is, and how wide all are together.
fn columns(browse: &Browse, table: &Table) -> (Vec<Column>, f32) {
    let mut start = PAD;
    let all = table.shown().iter().filter(|c| is_shown(browse, c.0)).map(|(by, wide)| {
        let name = match by {
            By::From if browse.place.is_bin() => "It was in",
            _ => ALL.iter().find(|a| a.0 == *by).map_or("", |a| a.1),
        };
        start += wide;
        Column { by: *by, name, start: start - wide, width: wide - GAP }
    }).collect();
    (all, start + PAD)
}

/// Numbers stand at the far side, one below the other.
fn is_far(by: By) -> bool {
    matches!(by, By::Size | By::Length)
}

/// What stands in a column, besides the name.
fn words(browse: &Browse, entry: &Entry, by: By) -> Option<Words> {
    let time = |t: u64| (t > 0).then(|| Words::Name(i18n::numerals(&win::local_time(t))));
    let own = |t: &str| (!t.trim().is_empty()).then(|| Words::Name(i18n::own_way(t.trim())));
    let known = if by.is_inside() { browse.facts.get(entry) } else { None };
    match by {
        By::Name => None,
        By::From => Some(Words::Name(i18n::whole(&browse.from_here(entry)))),
        By::Changed => time(entry.time),
        By::Made => time(entry.made),
        By::Opened => time(entry.opened),
        By::Kind => Some(Words::Name(kind(entry))),
        By::Size => (!entry.dir).then(|| Words::Ours(size_text(entry.size))),
        By::Ending => own(&entry.ending()),
        By::Points => known?.points.map(|[w, h]| Words::Name(i18n::numerals(&format!("{w} × {h}")))),
        By::Length => Some(known?.length).filter(|l| *l > 0).map(|l| Words::Name(i18n::numerals(&crate::pages::player::clock(l as f64 / 1e7)))),
        By::Taken => time(known?.taken),
        By::Title => own(&known?.title),
        By::Artist => own(&known?.artist),
        By::Album => own(&known?.album),
    }
}

/// The widest thing that is in view in a column, with its name and the room around it.
fn fitting(ui: &Ui, browse: &Browse, face: &Face, column: &Column) -> f32 {
    let wide = |text: &Words, size: f32| fluent::fitted(ui, text, size, false, Color32::WHITE, f32::INFINITY).0.size().x;
    let least = wide(&Words::ours(column.name), 12.5) + ui::SORT_MARK + 6.0;
    let things = browse.in_view.iter().filter_map(|n| browse.at(*n)).map(|entry| match column.by {
        By::Name => 32.0 + wide(&Words::Name(i18n::own_way(entry.shown(face.endings))), 13.5),
        by => words(browse, entry, by).map_or(0.0, |w| wide(&w, 12.5)) + if is_far(by) { 6.0 } else { 0.0 },
    });
    things.fold(least, f32::max).ceil() + GAP + 2.0
}


/// How far the columns can be moved. The button behind the last one is reached too.
fn beyond(wide: f32, room: f32) -> f32 {
    if wide <= room { 0.0 } else { wide + 18.0 - room }
}

/// Moves the columns when they are wider than the list: with the wheel and Shift, with two fingers, or with the bar.
fn sideways(ui: &mut Ui, rect: Rect, tab: u64, browse: &mut Browse, wide: f32) {
    let over = beyond(wide, rect.width());
    if over == 0.0 {
        browse.aside = 0.0;
        return;
    }
    let turn = if i18n::farsi() { -1.0 } else { 1.0 };
    if ui.rect_contains_pointer(rect) {
        browse.aside -= ui.input(|i| i.smooth_scroll_delta().x) * turn;
    }
    let track = Rect::from_min_max(pos2(rect.left() + 4.0, rect.bottom() - 11.0), pos2(rect.right() - 14.0, rect.bottom() - 1.0));
    let long = (track.width() * rect.width() / (wide + 18.0)).max(30.0);
    let free = (track.width() - long).max(1.0);
    let response = ui.interact(track, list_id(tab).with("sideways"), Sense::CLICK | Sense::DRAG);
    if response.is_pointer_button_down_on()
        && let Some(at) = response.interact_pointer_pos()
    {
        let along = if i18n::farsi() { track.right() - at.x } else { at.x - track.left() };
        browse.aside = (along - long / 2.0) / free * over;
    }
    browse.aside = browse.aside.clamp(0.0, over);
    let p = ui::c();
    let held = response.hovered() || response.is_pointer_button_down_on();
    let bar = ui::part(track, browse.aside / over * free, long);
    ui.painter().rect_filled(bar.shrink2(vec2(0.0, if held { 2.0 } else { 3.5 })), 3.0, p.muted.gamma_multiply(if held { 0.9 } else { 0.5 }));
}

fn cell_of(how: How) -> (Vec2, f32) {
    match how {
        How::Details => (vec2(200.0, ROW), 2.0),
        How::List => (vec2(230.0, 30.0), 3.0),
        How::Icons(side) => {
            let side = f32::from(side);
            (vec2((side + 20.0).max(96.0), side + 52.0), 6.0)
        }
    }
}

impl Explorer {
    pub(super) fn list(&mut self, ui: &mut Ui, rect: Rect, tab: u64, browse: &mut Browse, face: &Face) {
        let ctx = ui.ctx().clone();
        let view = browse.view(face);
        // The folder that is shown takes files, but what is drawn over it comes first.
        let into = browse.target().filter(|_| !browse.goes_below());
        let whole = into.as_ref().is_some_and(|f| self.offer(rect, f));
        if let Some(why) = browse.trouble {
            return self.in_the_middle(ui, rect, '\u{E783}', why.text(), "", Some(("Look again", Do::Refresh)), tab, browse);
        }
        let mut body = rect;
        let details = view.how == How::Details;
        let mut table = table(browse, face, rect.width());
        if details {
            body.min.y += HEAD;
            browse.aside = browse.aside.min(beyond(columns(browse, &table).1, rect.width()));
            within(ui, rect.with_max_y(body.min.y), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_clip_rect(rect.with_max_y(body.min.y + 1.0).intersect(ui.clip_rect()));
                self.heading(ui, rect.with_max_y(body.min.y), tab, browse, face, &mut table);
            });
        } else {
            browse.aside = 0.0;
        }
        let (columns, wide) = if details { columns(browse, &table) } else { (Vec::new(), rect.width()) };
        if browse.flat.is_empty() {
            self.empty(ui, body, tab, browse);
        }
        let (cell, gap) = cell_of(view.how);
        let id = list_id(tab);
        within(ui, body, egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.set_clip_rect(body.intersect(ui.clip_rect()));
            ScrollArea::vertical().id_salt(("files", tab, browse.visit)).auto_shrink(false).show_viewport(ui, |ui, seen| {
                let width = ui.available_width();
                // The rows are as wide as their columns. The sheet goes on beside them, to be clicked and drawn on.
                browse.grid = Grid::new(&browse.groups, if details { wide } else { width }, seen.height(), cell, gap, details, i18n::farsi());
                let height = (browse.grid.height + if browse.flat.is_empty() { 0.0 } else { 24.0 }).max(seen.height());
                let (space, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
                let origin = match details {
                    true if i18n::farsi() => pos2(space.right() - wide + browse.aside, space.top()),
                    _ => space.min - vec2(browse.aside, 0.0),
                };
                let view_rect = body.intersect(ui.clip_rect());
                let ground = ui.interact(view_rect, id, Sense::click_and_drag());
                ground.widget_info(|| egui::WidgetInfo::labeled(egui::Role::List, true, browse.title()));
                ui.memory_mut(|m| m.set_focus_lock_filter(id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() }));
                ctx.data_mut(|d| {
                    d.insert_temp(id.with("origin"), origin);
                    d.insert_temp(id.with("view"), view_rect);
                });
                let there = browse.ready || browse.goes_below();
                if let Some(to) = browse.scroll_to.take_if(|_| there)
                    && let Some(at) = browse.place_of(&to).and_then(|n| browse.grid.rect(n))
                {
                    ui.scroll_to_rect(at.translate(origin.to_vec2()).expand(gap + 4.0), None);
                }
                self.on_ground(ui, &ground, origin, tab, browse, face);
                self.group_heads(ui, origin, seen, browse);
                browse.in_view = browse.grid.rows_between(seen.top(), seen.bottom());
                for n in browse.in_view.clone() {
                    let (Some(entry), Some(at)) = (browse.at(n).cloned(), browse.grid.rect(n)) else { continue };
                    let at = at.translate(origin.to_vec2());
                    self.thing(ui, at, n, &entry, tab, browse, face, view.how, &columns);
                }
                self.edges(ui, view_rect, browse);
                if let Some(marquee) = &browse.marquee {
                    let p = ui::c();
                    let frame = Rect::from_two_pos(marquee.from, marquee.to).translate(origin.to_vec2()).intersect(view_rect);
                    ui.painter().rect(frame, 2.0, p.accent.gamma_multiply(0.14), Stroke::new(1.0, p.accent), StrokeKind::Inside);
                }
                if ground.has_focus() {
                    ui::focus_ring(ui, view_rect.shrink(4.0));
                }
            });
        });
        if details {
            sideways(ui, rect, tab, browse, wide);
        }
        // The wheel with Ctrl makes them larger or smaller.
        let turns: f32 = ctx.input(|i| i.events.iter().map(|e| match e {
            egui::Event::MouseWheel { delta, modifiers, .. } if modifiers.command => delta.y,
            _ => 0.0,
        }).sum());
        if turns != 0.0 && ui.rect_contains_pointer(rect) && !browse.goes_below() {
            let how = next_size(view.how, turns > 0.0);
            browse.set_view(face, |v| v.how = how);
        }
        // What is let go goes into this folder, and not into one that is shown in it.
        if whole && matches!(&self.target, drag::Target::Folder(f) if Some(f) == into.as_ref()) {
            ui.painter().rect_stroke(rect.shrink(3.0), 6.0, Stroke::new(2.0, ui::c().accent), StrokeKind::Inside);
        }
    }

    /// Nothing is under the mouse but the sheet.
    fn on_ground(&mut self, ui: &Ui, ground: &Response, origin: Pos2, tab: u64, browse: &mut Browse, face: &Face) {
        let ctx = ui.ctx();
        let (origin_of, now, down, add) = ctx.input(|i| (i.pointer.press_origin(), i.pointer.latest_pos(), i.pointer.primary_down(), i.modifiers.command));
        if ground.drag_started_by(PointerButton::Primary)
            && let Some(at) = origin_of
        {
            browse.begin_marquee(at - origin.to_vec2(), add);
        }
        if browse.marquee.is_some() {
            match now {
                Some(at) if down => browse.move_marquee(at - origin.to_vec2()),
                _ => browse.marquee = None,
            }
        }
        if ground.clicked() && !add {
            browse.chosen.clear();
        }
        if ground.secondary_clicked() {
            let at = ground.interact_pointer_pos().or(now).unwrap_or_default();
            browse.chosen.clear();
            if ctx.input(|i| i.modifiers.shift) {
                self.act(ctx, tab, browse, Do::More);
            } else {
                self.open_menu(ctx, tab, browse, face, at, false);
            }
        }
    }

    /// The list moves on while something is dragged to its upper or lower edge.
    fn edges(&self, ui: &Ui, view: Rect, browse: &Browse) {
        let at = self.over().or_else(|| browse.marquee.as_ref().and_then(|_| ui.input(|i| i.pointer.latest_pos())));
        let Some(at) = at.filter(|a| view.x_range().contains(a.x)) else { return };
        const NEAR: f32 = 26.0;
        let speed = ((view.top() + NEAR - at.y).max(0.0) - (at.y - view.bottom() + NEAR).max(0.0)).clamp(-60.0, 60.0);
        if speed != 0.0 {
            ui.scroll_with_delta(vec2(0.0, speed * 0.35));
            ui.ctx().request_repaint_after(Duration::from_millis(16));
        }
    }

    fn group_heads(&self, ui: &Ui, origin: Pos2, seen: Rect, browse: &Browse) {
        if browse.grid.head == 0.0 {
            return;
        }
        let p = ui::c();
        for ((name, all), part) in browse.groups.iter().zip(&browse.grid.groups) {
            if part.top > seen.bottom() || part.top + browse.grid.head < seen.top() {
                continue;
            }
            let row = Rect::from_min_size(origin + vec2(0.0, part.top), vec2(browse.grid.width, browse.grid.head));
            let text = ui::part(row, PAD, row.width() - 2.0 * PAD).with_min_y(row.top() + 12.0);
            // Neither a letter nor the kinds that Windows names are translated.
            let own = browse.view(&settings::face()).group == crate::explorer::list::Group::Kind && name != "Folders";
            let name = if own || name.chars().count() == 1 { Words::Name(name.clone()) } else { Words::ours(name.clone()) };
            let at = line(ui, text, &name, 13.5, true, p.ink);
            let rest = ui::part(text, at.width() + 8.0, 80.0);
            let count = line(ui, rest.with_min_y(rest.top() + 1.0), &Words::Name(i18n::numerals(&all.len().to_string())), 12.5, false, p.muted);
            let from = at.width() + count.width() + 20.0;
            let rule = ui::part(text, from, (text.width() - from).max(0.0));
            ui.painter().hline(rule.x_range(), at.center().y, Stroke::new(1.0, p.line));
        }
    }

    /// The names of the columns, which sort the list. They are made wider at their edges, and dragged to another place.
    fn heading(&mut self, ui: &mut Ui, view_rect: Rect, tab: u64, browse: &mut Browse, face: &Face, table: &mut Table) {
        let p = ui::c();
        ui.painter().hline(view_rect.x_range(), view_rect.bottom(), Stroke::new(1.0, p.line));
        let view = browse.view(face);
        let (all, wide) = columns(browse, table);
        let rect = ui::part(view_rect, -browse.aside, wide.max(1.0));
        let before = *table;
        let mut menu_at = None;
        for (n, column) in all.iter().enumerate() {
            let cell = ui::part(rect, column.start, column.width);
            let response = ui.interact(cell, list_id(tab).with(("sort", column.name)), Sense::CLICK | Sense::DRAG);
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr(column.name)));
            if response.hovered() {
                ui.painter().rect_filled(cell.shrink2(vec2(0.0, 4.0)).expand2(vec2(6.0, 0.0)), 4.0, p.subtle);
            }
            let on = view.by == column.by;
            let far = is_far(column.by);
            // The mark keeps its room, however narrow the column is.
            let edge = if far { 6.0 } else { 0.0 };
            let room = (cell.width() - edge - if on { ui::SORT_MARK } else { 0.0 }).max(0.0);
            let place = ui::part(cell, if far { cell.width() - edge - room } else { 0.0 }, room).with_min_y(rect.top() + 7.0);
            let color = if on { p.ink } else { p.muted };
            let name = Words::ours(column.name);
            let at = if far { line_far(ui, place, &name, 12.5, on, color) } else { line(ui, place, &name, 12.5, on, color) };
            if on {
                let x = if i18n::farsi() != far { at.left() - 13.0 } else { at.right() + 13.0 };
                ui::sort_mark(ui.painter(), pos2(x, at.center().y), 12.5, view.down);
            }
            if response.has_focus() {
                ui::focus_ring(ui, cell.shrink2(vec2(0.0, 4.0)));
            }
            if response.clicked() {
                browse.set_view(face, |v| clicked(v, column.by));
            }
            if response.secondary_clicked() {
                menu_at = response.interact_pointer_pos();
            }
            // It takes the place of its neighbour once the mouse is past the middle of that one. The name stays first.
            if response.dragged_by(PointerButton::Primary)
                && column.by != By::Name
                && let Some(at) = response.interact_pointer_pos()
            {
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                ui.painter().rect_stroke(cell.shrink2(vec2(0.0, 4.0)).expand2(vec2(6.0, 0.0)), 4.0, Stroke::new(1.0, p.accent), StrokeKind::Inside);
                let along = if i18n::farsi() { rect.right() - at.x } else { at.x - rect.left() };
                let middle = |c: &Column| c.start + c.width / 2.0;
                let past = all.get(n + 1).filter(|next| along > middle(next)).or_else(|| all.get(n - 1).filter(|last| last.by != By::Name && along < middle(last)));
                if let Some(other) = past {
                    *table = table.swapped(column.by, other.by);
                }
            }
            // Its far edge. A double click makes it as wide as what is in it.
            let edge = ui::part(rect, column.start + column.width, GAP - 2.0);
            let grip = ui.interact(edge, list_id(tab).with(("wide", column.name)), Sense::CLICK | Sense::DRAG).on_hover_and_drag_cursor(CursorIcon::ResizeHorizontal);
            let held = grip.hovered() || grip.dragged();
            ui.painter().vline(edge.center().x, edge.shrink2(vec2(0.0, if held { 6.0 } else { 9.0 })).y_range(), Stroke::new(1.0, if held { p.accent } else { p.line }));
            if grip.dragged() {
                let by = grip.drag_delta().x * if i18n::farsi() { -1.0 } else { 1.0 };
                *table = table.widened(column.by, column.width + GAP + by);
            }
            if grip.double_clicked() {
                *table = table.widened(column.by, fitting(ui, browse, face, column));
            }
        }
        // The rest of the line, and a button that shows that there is more to choose from.
        let rest = ui::part(view_rect, wide - browse.aside, (view_rect.width() - wide + browse.aside).max(0.0));
        if rest.width() > 8.0 {
            let response = ui.interact(rest, list_id(tab).with("no column"), Sense::click());
            menu_at = menu_at.or(response.secondary_clicked().then(|| response.interact_pointer_pos()).flatten());
        }
        let plus = ui::part(rect, wide - PAD + 2.0, 24.0).shrink2(vec2(0.0, 4.0));
        let button = ui.interact(plus, list_id(tab).with("more columns"), Sense::click());
        button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr("Choose the columns")));
        if button.hovered() {
            ui.painter().rect_filled(plus, 4.0, p.subtle);
        }
        if button.has_focus() {
            ui::focus_ring(ui, plus);
        }
        ui::glyph(ui, plus.center(), '\u{E710}', 11.0, p.muted);
        if button.clicked() {
            menu_at = Some(if i18n::farsi() { plus.right_bottom() } else { plus.left_bottom() });
        }
        ui::tip(button, "Choose the columns");
        if let Some(at) = menu_at {
            let mut rows = super::menus::column_rows(face);
            rows.push(super::popup::Row::more('\u{E8CB}', "Sort", super::menus::sort_rows(&view, face)));
            self.menu = Some(super::menus::Menu::plain(tab, at, rows));
        }
        if *table != before {
            settings::change(|s| s.table = table.shown().to_vec());
            ui.ctx().request_repaint();
        }
    }

    // --- One thing ---

    #[allow(clippy::too_many_arguments)]
    fn thing(&mut self, ui: &mut Ui, rect: Rect, n: usize, entry: &Entry, tab: u64, browse: &mut Browse, face: &Face, how: How, columns: &[Column]) {
        let p = ui::c();
        let ctx = ui.ctx().clone();
        let response = ui.interact(rect, list_id(tab).with(&entry.path), Sense::CLICK | Sense::DRAG);
        let chosen = browse.chosen.contains(&entry.path);
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, chosen, entry.shown(face.endings)));
        let into = entry.dir && !browse.place.is_bin() && self.offer(rect.intersect(ui.clip_rect()), &entry.path);
        let quiet = browse.marquee.is_some() || self.over().is_some() || self.has_menu();
        let fill = match () {
            _ if into => ui::mix(p.card, p.accent, 0.3),
            _ if chosen && response.hovered() && !quiet => ui::mix(p.card, p.accent, 0.26),
            _ if chosen => ui::mix(p.card, p.accent, 0.18),
            _ if response.hovered() && !quiet => ui::mix(p.card, p.ink, 0.045),
            _ => Color32::TRANSPARENT,
        };
        if fill != Color32::TRANSPARENT {
            ui.painter().rect_filled(rect, 4.0, fill);
        }
        // The frame of the keys, when it is not where the choice is.
        let framed = browse.last.as_ref() == Some(&entry.path) && (!chosen || browse.chosen.len() > 1);
        if framed && !browse.chosen.is_empty() {
            ui.painter().rect_stroke(rect.shrink(0.5), 4.0, Stroke::new(1.0, p.muted), StrokeKind::Inside);
        }
        let pale = entry.hidden || self.cut.contains(&entry.path);
        let naming = browse.renaming.as_ref().is_some_and(|r| r.path == entry.path);
        // How far the name goes, for what is dragged by it.
        let (name_at, cut) = match how {
            How::Details => self.details(ui, rect, entry, browse, face, columns, pale, naming),
            How::List => self.small(ui, rect, entry, face, pale, naming),
            How::Icons(side) => self.large(ui, rect, entry, face, f32::from(side), pale, naming),
        };
        if naming {
            self.name_field(ui, name_at, tab, browse, face);
            return;
        }
        if browse.marquee.is_some() {
            return;
        }
        self.clicks(&ctx, &response, n, entry, tab, browse, face, how, name_at);
        if !quiet && !response.is_pointer_button_down_on() && (cut || how != How::Details) {
            response.on_hover_ui(|ui| {
                ui.set_max_width(420.0);
                ui::in_theme(|| {
                    ui::as_is(ui, &i18n::own_way(entry.shown(face.endings)), 13.0, false, ui::c().ink);
                    let about = about(entry);
                    ui::as_is(ui, &about, 12.0, false, ui::c().muted);
                });
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn clicks(&mut self, ctx: &Context, response: &Response, n: usize, entry: &Entry, tab: u64, browse: &mut Browse, face: &Face, how: How, name_at: Rect) {
        let (with, pressed) = ctx.input(|i| (i.modifiers, i.pointer.primary_pressed()));
        let chosen = browse.chosen.contains(&entry.path);
        // It is chosen as the button goes down, so that it can be dragged at once. Several that are
        // chosen stay so until the button goes up, as they may be dragged together.
        if response.is_pointer_button_down_on() && pressed {
            browse.fresh = !chosen || with.shift;
            if browse.fresh {
                browse.choose(n, with.command, with.shift);
            }
        }
        for button in [PointerButton::Primary, PointerButton::Secondary] {
            if !response.drag_started_by(button) {
                continue;
            }
            let from = ctx.input(|i| i.pointer.press_origin()).unwrap_or_default();
            // The room beside a name draws a frame, as in Explorer.
            if how == How::Details && browse.fresh && button == PointerButton::Primary && !name_at.expand2(vec2(34.0, 40.0)).contains(from) {
                let origin: Pos2 = ctx.data(|d| d.get_temp(list_id(tab).with("origin"))).unwrap_or_default();
                return browse.begin_marquee(from - origin.to_vec2(), with.command);
            }
            if !browse.chosen.contains(&entry.path) {
                browse.choose(n, false, false);
            }
            if let Some(window) = crate::tray::handle() {
                drag::start(browse.whats(), window);
            }
            return;
        }
        if response.double_clicked() {
            return self.open_picked(ctx, browse, false);
        }
        if response.clicked() && !std::mem::take(&mut browse.fresh) {
            browse.choose(n, with.command, with.shift);
        }
        if response.middle_clicked() && entry.dir {
            self.open_entries(ctx, browse, vec![entry.clone()], true);
        }
        if response.secondary_clicked() {
            if !chosen {
                browse.choose(n, false, false);
            }
            let at = response.interact_pointer_pos().or_else(|| ctx.pointer_latest_pos()).unwrap_or_default();
            if with.shift {
                let (of, at) = (menu::Of::Things(browse.whats()), menu::on_screen(at, ctx.pixels_per_point()));
                frame::later(move || menu::show(&of, at, true));
            } else {
                self.open_menu(ctx, tab, browse, face, at, true);
            }
        }
    }

    fn paint_icon(&mut self, ui: &Ui, rect: Rect, entry: &Entry, pale: bool) {
        let tint = Color32::WHITE.gamma_multiply(if pale { 0.5 } else { 1.0 });
        if let Some(icon) = self.pictures.icon(ui.ctx(), entry, rect.width()) {
            paint(ui, rect, &icon, tint);
        }
        if entry.link || entry.id.is_none() && entry.ending() == "lnk" {
            // The arrow of a shortcut.
            let p = ui::c();
            let side = (rect.width() * 0.4).clamp(9.0, 22.0);
            let mark = Rect::from_min_size(pos2(rect.left(), rect.bottom() - side), Vec2::splat(side));
            ui.painter().rect(mark, 2.0, Color32::WHITE, Stroke::new(1.0, p.control_line), StrokeKind::Inside);
            ui::glyph(ui, mark.center(), '\u{E8AD}', side * 0.62, Color32::from_rgb(0x00, 0x67, 0xC0));
        }
        if entry.far {
            ui::glyph(ui, rect.right_bottom() - Vec2::splat(4.0), '\u{E753}', (rect.width() * 0.4).clamp(9.0, 20.0), ui::c().accent);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn details(&mut self, ui: &mut Ui, rect: Rect, entry: &Entry, browse: &mut Browse, face: &Face, columns: &[Column], pale: bool, naming: bool) -> (Rect, bool) {
        let p = ui::c();
        // The columns are measured on the whole width, and a row leaves a little at the sides.
        let gap = browse.grid.gap;
        let row = rect.expand2(vec2(gap, 0.0));
        let (mut name_at, mut cut) = (rect, false);
        let ink = if pale { ui::mix(p.card, p.ink, 0.6) } else { p.ink };
        for column in columns {
            let cell = ui::part(row, column.start, column.width).with_min_y(rect.center().y - 9.0);
            match column.by {
                By::Name => {
                    let icon = Rect::from_center_size(ui::part(rect, column.start - gap, 20.0).center(), Vec2::splat(20.0));
                    self.paint_icon(ui, icon, entry, pale);
                    let text = ui::part(cell, 30.0, cell.width() - 30.0);
                    name_at = text;
                    if !naming {
                        let at = line(ui, text, &Words::Name(i18n::own_way(entry.shown(face.endings))), 13.5, false, ink);
                        // Two points are not enough for a letter, so it may have been cut.
                        cut = at.width() > text.width() - 14.0;
                        name_at = at;
                    }
                }
                by => {
                    // Outside of what is seen, a file need not be asked either.
                    if !ui.is_rect_visible(cell) {
                        continue;
                    }
                    if by.is_inside() {
                        browse.facts.ask(ui.ctx(), entry);
                    }
                    let Some(words) = words(browse, entry, by) else { continue };
                    if is_far(by) { line_far(ui, ui::part(cell, 0.0, cell.width() - 6.0), &words, 12.5, false, p.muted) } else { line(ui, cell, &words, 12.5, false, p.muted) };
                }
            }
        }
        (name_at, cut)
    }

    fn small(&mut self, ui: &mut Ui, rect: Rect, entry: &Entry, face: &Face, pale: bool, naming: bool) -> (Rect, bool) {
        let icon = Rect::from_center_size(ui::part(rect, 8.0, 18.0).center(), Vec2::splat(18.0));
        self.paint_icon(ui, icon, entry, pale);
        let text = ui::part(rect, 34.0, rect.width() - 40.0).with_min_y(rect.center().y - 9.0);
        if !naming {
            line(ui, text, &Words::Name(i18n::own_way(entry.shown(face.endings))), 13.5, false, ui::c().ink);
        }
        (text, false)
    }

    #[allow(clippy::too_many_arguments)]
    fn large(&mut self, ui: &mut Ui, rect: Rect, entry: &Entry, face: &Face, side: f32, pale: bool, naming: bool) -> (Rect, bool) {
        let p = ui::c();
        let room = Rect::from_center_size(pos2(rect.center().x, rect.top() + 6.0 + side / 2.0), Vec2::splat(side));
        let inside = self.pictures.inside(ui.ctx(), entry, side);
        match inside {
            Some(picture) => {
                let tint = Color32::WHITE.gamma_multiply(if pale { 0.5 } else { 1.0 });
                let size = picture.resolution_vec2();
                let scale = (room.width() / size.x).min(room.height() / size.y).min(1.0 / ui.ctx().pixels_per_point().min(1.0));
                let at = Rect::from_center_size(room.center(), size * scale);
                // Folders come with their own shape.
                fluent::picture(ui, at, &picture, if entry.dir { 0.0 } else { 4.0 }, tint);
                if !entry.dir {
                    ui.painter().rect_stroke(at, 4.0, Stroke::new(1.0, fluent::edge(0.0)), StrokeKind::Inside);
                }
                if crate::media::library::is_media(&entry.name) && !crate::media::library::is_audio(&entry.name) && side > 60.0 {
                    let mark = Rect::from_center_size(at.left_bottom() + vec2(17.0, -17.0), Vec2::splat(22.0));
                    ui.painter().rect_filled(mark, 11.0, Color32::from_black_alpha(150));
                    ui::glyph(ui, mark.center() + vec2(1.0, 0.0), '\u{F5B0}', 10.0, Color32::WHITE);
                }
            }
            None => {
                let icon = Rect::from_center_size(room.center(), Vec2::splat((side * 0.8).max(40.0).min(side)));
                self.paint_icon(ui, icon, entry, pale);
            }
        }
        let text = Rect::from_min_max(pos2(rect.left() + 5.0, rect.top() + side + 12.0), rect.max - vec2(5.0, 2.0));
        if naming {
            return (text.with_max_y(text.top() + 26.0), false);
        }
        let ink = if pale { ui::mix(p.card, p.ink, 0.6) } else { p.ink };
        for (i, words) in two_lines(ui, entry.shown(face.endings), 12.5, text.width()).into_iter().enumerate() {
            let laid = fluent::fitted(ui, &Words::Name(i18n::own_way(&words)), 12.5, false, ink, text.width());
            let size = laid.0.size();
            ui::draw_as_is(ui, Rect::from_center_size(pos2(text.center().x, text.top() + 8.0 + i as f32 * 17.0), size), laid);
        }
        (text, false)
    }

    /// The field where a name is typed anew.
    fn name_field(&mut self, ui: &mut Ui, rect: Rect, tab: u64, browse: &mut Browse, face: &Face) {
        let dir = browse.renaming.as_ref().and_then(|r| browse.place_of(&r.path)).and_then(|n| browse.at(n)).is_some_and(|e| e.dir);
        let Some(renaming) = &mut browse.renaming else { return };
        let p = ui::c();
        let id = list_id(tab).with(("name of", &renaming.path));
        let width = rect.width().max(150.0);
        let field = Rect::from_center_size(rect.center(), vec2(width, 26.0));
        let field = if i18n::farsi() { field.translate(vec2(rect.right() - field.right(), 0.0)) } else { field.translate(vec2(rect.left() - field.left(), 0.0)) };
        let output = within(ui, field, egui::Layout::left_to_right(egui::Align::Center), |ui| TextEdit::singleline(&mut renaming.text).id(id).margin(Margin::symmetric(6, 4)).desired_width(width - 12.0).show(ui));
        let response = output.response;
        if std::mem::take(&mut renaming.begin) {
            response.request_focus();
            // Without the ending, which seldom changes.
            let whole = renaming.text.chars().count();
            let stem = match renaming.text.rsplit_once('.') {
                Some((stem, _)) if !dir && !stem.is_empty() => stem.chars().count(),
                _ => whole,
            };
            let mut state = output.state;
            let at = |n| egui::text::CCursor::new(n);
            state.cursor.set_char_range(Some(egui::text::CCursorRange::two(at(0), at(stem))));
            state.store(ui.ctx(), id);
            ui.ctx().request_repaint();
            return;
        }
        if response.changed() {
            renaming.wrong = None;
        }
        if let Some(wrong) = renaming.wrong {
            let laid = fluent::fitted(ui, &Words::ours(wrong), 12.5, false, p.fail, 420.0);
            let at = Rect::from_min_size(pos2(field.left(), field.bottom() + 4.0), laid.0.size() + vec2(16.0, 10.0));
            let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, id));
            painter.rect(at, 4.0, p.card, Stroke::new(1.0, p.fail), StrokeKind::Inside);
            painter.galley(at.min + vec2(8.0, 5.0), laid.0, p.fail);
        }
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            browse.renaming = None;
        } else if response.lost_focus() {
            let enter = ui.input(|i| i.key_pressed(Key::Enter));
            match browse.renamed(face) {
                Some(names) => self.work(tab, crate::explorer::work::Deed::Rename(names), false),
                // Clicked beside it: a wrong name is given up. With Enter it can be put right.
                None if browse.renaming.is_some() => {
                    if enter {
                        response.request_focus();
                    } else {
                        browse.renaming = None;
                    }
                }
                None => {}
            }
        }
    }

    // --- When there is nothing ---

    fn empty(&mut self, ui: &mut Ui, rect: Rect, tab: u64, browse: &mut Browse) {
        let finding = browse.goes_below();
        if finding && browse.finder.as_ref().is_none_or(|f| !f.done) {
            return ui::spinner_at(ui, rect.center(), 26.0);
        }
        if browse.is_slow() && !finding {
            return ui::spinner_at(ui, rect.center(), 26.0);
        }
        if !browse.ready && !finding {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
            return;
        }
        let (sign, text, note, button) = match () {
            _ if browse.is_finding() => ('\u{E721}', "Nothing has this name", "Fewer letters find more. A star stands for any letters, as in *.pdf.", None),
            _ if browse.place.is_bin() => ('\u{E74D}', "The Recycle Bin is empty", "", None),
            _ if !browse.all.is_empty() => ('\u{ED1A}', "Everything in here is hidden", "", Some(("Show hidden files", Do::Hidden))),
            _ if browse.place.takes_files() => ('\u{E838}', "This folder is empty", "Drag files here, or paste them with Ctrl+V.", clip::has_files().then_some(("Paste", Do::Paste))),
            _ => ('\u{E838}', "Nothing is here", "", None),
        };
        self.in_the_middle(ui, rect, sign, text, note, button, tab, browse);
    }

    #[allow(clippy::too_many_arguments)]
    fn in_the_middle(&mut self, ui: &mut Ui, rect: Rect, sign: char, text: &str, note: &str, button: Option<(&str, Do)>, tab: u64, browse: &mut Browse) {
        let p = ui::c();
        let at = rect.center() - vec2(0.0, 24.0);
        ui::glyph(ui, at - vec2(0.0, 34.0), sign, 44.0, ui::mix(p.card, p.ink, 0.4));
        ui::centered(ui, at + vec2(0.0, 12.0), text, 15.0, true, p.ink);
        ui::centered(ui, at + vec2(0.0, 38.0), note, 13.0, false, p.muted);
        if let Some((name, does)) = button {
            let mut clicked = false;
            let y = if note.is_empty() { 52.0 } else { 76.0 };
            fluent::middle(ui, "empty", at + vec2(0.0, y), 36.0, |ui| clicked = ui::secondary(ui, name).clicked());
            if clicked {
                self.act(&ui.ctx().clone(), tab, browse, does);
            }
        }
    }
}

fn paint(ui: &Ui, rect: Rect, picture: &TextureHandle, tint: Color32) {
    ui.painter().image(picture.id(), rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), tint);
}

/// "Text Document, 12 KB, 2026-12-27 10:00".
pub fn about(entry: &Entry) -> String {
    let mut parts = vec![kind(entry)];
    if !entry.dir {
        parts.push(tr(&size_text(entry.size)));
    }
    if entry.time > 0 {
        parts.push(i18n::numerals(&win::local_time(entry.time)));
    }
    parts.retain(|p| !p.is_empty());
    parts.join(if i18n::farsi() { "، " } else { ", " })
}

/// A long name in two lines, parted between words when there is a good place.
fn two_lines(ui: &Ui, name: &str, size: f32, width: f32) -> Vec<String> {
    let wide = |t: &str| ui::as_is_galley(ui, t, size, false, Color32::WHITE, f32::INFINITY).0.size().x;
    if wide(name) <= width {
        return vec![name.to_owned()];
    }
    let chars: Vec<char> = name.chars().collect();
    let text = |n: usize| chars[..n].iter().collect::<String>();
    let (mut low, mut high) = (1, chars.len());
    while low < high {
        let middle = (low + high).div_ceil(2);
        if wide(&text(middle)) <= width { low = middle } else { high = middle - 1 }
    }
    let good = (low / 2..low).rev().find(|n| matches!(chars[*n], ' ' | '_' | '-' | '.')).map(|n| n + 1);
    let at = good.unwrap_or(low);
    vec![text(at).trim_end().to_owned(), chars[at..].iter().collect::<String>().trim_start().to_owned()]
}

/// The next size of the pictures, for the wheel with Ctrl.
pub fn next_size(how: How, larger: bool) -> How {
    let all: Vec<How> = super::menus::SIZES.iter().rev().map(|s| s.0).collect();
    let at = all.iter().position(|h| *h == how).unwrap_or(0);
    all[if larger { (at + 1).min(all.len() - 1) } else { at.saturating_sub(1) }]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_follow_one_another() {
        assert_eq!(next_size(How::Details, false), How::Details);
        assert_eq!(next_size(How::Details, true), How::List);
        assert_eq!(next_size(How::Icons(128), true), How::Icons(256));
        assert_eq!(next_size(How::Icons(256), true), How::Icons(256));
    }
}
