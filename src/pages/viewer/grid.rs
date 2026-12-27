//! A table with any number of rows, of which only those in view are drawn. Its names stay at the top, columns can be made
//! wider, and cells can be chosen and copied.

use super::find::Hit;
use super::parts;
use super::setting::{Bit, Place, Way, begins_right, set};
use crate::ui;
use eframe::egui::{self, Color32, CursorIcon, Galley, Key, Modifiers, Painter, Pos2, Rect, Response, Sense, Stroke, Ui, pos2, vec2};
use std::ops::Range;
use std::sync::Arc;

/// Row and column.
pub type Cell = (u32, u32);

pub struct Sheet<'a> {
    pub id: egui::Id,
    pub rows: u32,
    pub columns: u32,
    pub head: Option<&'a [String]>,
    pub size: f32,
    /// The number of a row in the file, and its cells. Nothing while it is on its way.
    pub row: &'a dyn Fn(u32) -> Option<&'a (u32, Vec<String>)>,
    pub hits: &'a dyn Fn(u32) -> &'a [Hit],
    pub now: Option<Hit>,
    /// The names can be clicked to sort by them.
    pub sorts: bool,
    /// The columns have their letters above the names, and the rows are counted with the names, as in Excel.
    pub letters: bool,
    /// Where the file says in which direction it goes.
    pub rtl: Option<bool>,
}

#[derive(Default)]
pub struct Done {
    pub seen: Range<u32>,
    /// It is to be sorted so.
    pub sort: Option<Option<(u32, bool)>>,
    pub zoom: f32,
}

#[derive(Default)]
pub struct Grid {
    /// How wide each column is with letters of one point.
    widths: Vec<f32>,
    numbers: Vec<bool>,
    /// The columns go from right to left.
    pub rtl: bool,
    ready: bool,
    down: f64,
    aside: f32,
    room: egui::Vec2,
    high: f32,
    pub pick: Option<(Cell, Cell)>,
    picking: bool,
    pulled: Option<u32>,
    held: [Option<f32>; 2],
    pub sort: Option<(u32, bool)>,
    show: Option<Cell>,
    /// The last click was on it.
    pub is_meant: bool,
    #[cfg(test)]
    pub places: Vec<(Cell, Rect)>,
}

fn is_number(text: &str) -> bool {
    let text = text.trim();
    text.chars().any(|c| c.is_numeric()) && text.chars().all(|c| c.is_numeric() || matches!(c, '.' | ',' | '-' | '+' | '%' | ' ' | '$' | '€' | '£' | '٫' | '٬' | 'e' | 'E'))
}

/// One line of it, and not more than anybody sees.
fn short(text: &str) -> String {
    text.chars().take(400).map(|c| if matches!(c, '\n' | '\r' | '\t') { ' ' } else { c }).collect()
}

impl Grid {
    pub fn has_choice(&self) -> bool {
        self.pick.is_some()
    }

    /// The upper left cell of what is chosen, and the lower right one.
    pub fn choice(&self) -> Option<(Cell, Cell)> {
        self.pick.map(|(a, b)| ((a.0.min(b.0), a.1.min(b.1)), (a.0.max(b.0), a.1.max(b.1))))
    }

    pub fn go(&mut self, row: u32) {
        self.down = f64::from(row) * f64::from(self.high.max(1.0));
    }

    pub fn first(&self) -> u32 {
        (self.down / f64::from(self.high.max(1.0))) as u32
    }

    pub fn roll(&mut self, rows: f32) {
        self.down += f64::from(rows * self.high);
    }

    pub fn page(&self) -> f32 {
        (self.room.y / self.high.max(1.0) - 1.0).max(1.0)
    }

    pub fn show_cell(&mut self, cell: Cell) {
        self.show = Some(cell);
    }

    /// With the keys, from the cell that is chosen.
    pub fn keys(&mut self, ctx: &egui::Context, rows: u32, columns: u32) -> bool {
        let Some((from, to)) = self.pick else { return false };
        if rows == 0 || columns == 0 {
            return false;
        }
        let page = self.page() as i64;
        let ways = [(Key::ArrowUp, (-1, 0)), (Key::ArrowDown, (1, 0)), (Key::ArrowLeft, (0, -1)), (Key::ArrowRight, (0, 1)), (Key::PageUp, (-page, 0)), (Key::PageDown, (page, 0))];
        for (key, (down, right)) in ways {
            for (modifiers, more) in [(Modifiers::SHIFT, true), (Modifiers::NONE, false)] {
                if ctx.input_mut(|i| i.consume_key(modifiers, key)) {
                    let right = if self.rtl { -right } else { right };
                    let new = ((i64::from(to.0) + down).clamp(0, i64::from(rows) - 1) as u32, (i64::from(to.1) + right).clamp(0, i64::from(columns) - 1) as u32);
                    self.pick = Some((if more { from } else { new }, new));
                    self.show = Some(new);
                    return true;
                }
            }
        }
        false
    }

    /// As wide as what is in the first rows.
    fn measure(&mut self, painter: &Painter, sheet: &Sheet) {
        let count = sheet.columns as usize;
        let some: Vec<&(u32, Vec<String>)> = (0..sheet.rows.min(100)).filter_map(|n| (sheet.row)(n)).collect();
        if self.ready && self.widths.len() >= count {
            return;
        }
        // How many columns there are is known a little later than the first rows.
        if count == 0 || some.is_empty() && sheet.rows > 0 {
            return;
        }
        let mut right = 0usize;
        for column in self.widths.len()..count {
            let cells = some.iter().filter_map(|r| r.1.get(column)).filter(|c| !c.trim().is_empty());
            let name = sheet.head.and_then(|h| h.get(column));
            let long = cells.clone().max_by_key(|c| c.chars().take(200).count());
            let width = |t: &String, strong: bool| painter.layout_no_wrap(short(t), ui::font(12.0, strong), Color32::WHITE).size().x / 12.0;
            let wide = long.map_or(0.0, |c| width(c, false)).max(name.map_or(0.0, |n| width(n, true) + 1.6));
            self.widths.push((wide + 1.7).clamp(4.0, 26.0));
            self.numbers.push(cells.clone().count() > 0 && cells.clone().all(|c| is_number(c)));
            right += usize::from(long.or(name).is_some_and(|c| begins_right(c.chars())));
        }
        if !self.ready {
            self.rtl = sheet.rtl.unwrap_or(right * 2 > count);
        }
        self.ready = true;
    }

    pub fn show(&mut self, ui: &mut Ui, rect: Rect, sheet: &Sheet) -> (Done, Response) {
        let response = ui.interact(rect, sheet.id, Sense::click_and_drag());
        let mut done = Done { zoom: 1.0, ..Default::default() };
        let p = ui::c();
        self.measure(ui.painter(), sheet);
        let size = sheet.size;
        let high = (size * 2.0).round();
        // What was at the top stays there when the letters become larger.
        if self.high > 0.0 && self.high != high {
            self.down *= f64::from(high / self.high);
        }
        self.high = high;
        let above_names = if sheet.letters && sheet.head.is_some() { (high * 0.72).round() } else { 0.0 };
        let top = if sheet.head.is_some() || sheet.sorts { (high * 1.15).round() + above_names } else { 0.0 };
        let first_number = 1 + u32::from(above_names > 0.0);
        let digits = sheet.rows.saturating_add(1).to_string().len().max(2) as f32;
        let beside = (digits * size * 0.6 + size * 1.3).round();
        let body = Rect::from_min_max(pos2(if self.rtl { rect.left() } else { rect.left() + beside }, rect.top() + top), pos2(if self.rtl { rect.right() - beside } else { rect.right() }, rect.bottom()));
        self.room = body.size();
        #[cfg(test)]
        self.places.clear();
        let mut edges = vec![0.0f32];
        for wide in self.widths.iter().take(sheet.columns as usize) {
            edges.push(edges[edges.len() - 1] + (wide * size).round());
        }
        let whole = edges[edges.len() - 1];

        let (by, zoom) = parts::moved(ui, &response);
        done.zoom = zoom;
        self.down -= f64::from(by.y);
        self.aside -= if self.rtl { -by.x } else { by.x };
        if let Some((row, column)) = self.show.take() {
            let at = f64::from(row) * f64::from(high);
            let room = f64::from(body.height() - high);
            if at < self.down {
                self.down = at - if at + room < self.down { room * 0.35 } else { 0.0 };
            } else if at > self.down + room {
                self.down = at - if at > self.down + 2.0 * room { room * 0.35 } else { room };
            }
            if let (Some(from), Some(to)) = (edges.get(column as usize), edges.get(column as usize + 1)) {
                self.aside = self.aside.max(to - body.width() + 12.0).min(*from);
            }
        }
        let all = f64::from(sheet.rows) * f64::from(high);
        let scale = ui.ctx().pixels_per_point();
        self.down = self.down.clamp(0.0, (all - f64::from(body.height()) + 14.0).max(0.0));
        self.aside = ((self.aside.clamp(0.0, (whole - body.width() + 14.0).max(0.0))) * scale).round() / scale;
        let first = (self.down / f64::from(high)) as u32;
        let above = ((self.down - f64::from(first) * f64::from(high)) as f32 * scale).round() / scale;
        let last = first.saturating_add(((body.height() + above) / high).ceil() as u32).min(sheet.rows);
        done.seen = first..last;

        let row_at = |n: u32| body.top() - above + (n - first) as f32 * high;
        let (rtl, aside) = (self.rtl, self.aside);
        let column_at = |c: usize| {
            let (from, to) = (edges[c] - aside, edges[c + 1] - aside);
            if rtl { (body.right() - to)..=(body.right() - from) } else { (body.left() + from)..=(body.left() + to) }
        };
        let from = edges.partition_point(|e| *e <= aside).saturating_sub(1);
        let to = edges.partition_point(|e| *e < aside + body.width()).min(edges.len() - 1);

        // --- The pointer ---
        let pointer = ui.input(|i| i.pointer.latest_pos());
        let along = |at: Pos2| if rtl { body.right() - at.x + aside } else { at.x - body.left() + aside };
        let cell_at = |at: Pos2| {
            let row = (f64::from(first) + f64::from(at.y - body.top() + above) / f64::from(high)).clamp(0.0, f64::from(sheet.rows.max(1) - 1)) as u32;
            let column = edges.partition_point(|e| *e <= along(at)).saturating_sub(1).min(edges.len().saturating_sub(2));
            (row, column as u32)
        };
        if ui.input(|i| i.pointer.any_pressed()) {
            self.is_meant = response.contains_pointer();
        }
        let begun = ui.input(|i| i.pointer.press_origin()).or(pointer);
        // Near the end of a column, between two names.
        let border = |at: Pos2| {
            let x = along(at);
            (at.y < body.top() && at.y > rect.top()).then(|| (from..to).map(|c| c + 1).find(|c| (edges[*c] - x).abs() < 5.0)).flatten().map(|c| c as u32 - 1)
        };
        if let Some(at) = pointer.filter(|_| response.contains_pointer())
            && border(at).is_some()
        {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        if response.drag_started_by(egui::PointerButton::Primary)
            && let Some(at) = begun
        {
            self.pulled = border(at);
            if self.pulled.is_none() && body.contains(at) && sheet.rows > 0 && sheet.columns > 0 {
                let cell = cell_at(at);
                self.pick = Some((if ui.input(|i| i.modifiers.shift) { self.pick.map_or(cell, |p| p.0) } else { cell }, cell));
                self.picking = true;
            }
        }
        if !ui.input(|i| i.pointer.primary_down()) {
            (self.picking, self.pulled) = (false, None);
        }
        if let (Some(column), Some(at)) = (self.pulled, pointer) {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
            if let Some(wide) = self.widths.get_mut(column as usize) {
                *wide = ((along(at) - edges[column as usize]) / size).clamp(2.0, 200.0);
            }
        }
        if let (true, Some(at), Some(pick)) = (self.picking, pointer, &mut self.pick) {
            pick.1 = cell_at(at);
            let past = |low: f32, high: f32, at: f32| (at - high).max(0.0) - (low - at).max(0.0);
            let (down, right) = (past(body.top(), body.bottom(), at.y), past(body.left(), body.right(), at.x));
            if down != 0.0 || right != 0.0 {
                self.down += f64::from(down.clamp(-60.0, 60.0));
                self.aside += if rtl { -right } else { right }.clamp(-40.0, 40.0) * 0.5;
                ui.ctx().request_repaint();
            }
        } else if response.clicked()
            && let Some(at) = pointer
            && sheet.columns > 0
        {
            let shift = ui.input(|i| i.modifiers.shift);
            if at.y < body.top() {
                let x = along(at);
                if sheet.sorts && border(at).is_none() && x >= 0.0 && x < whole && body.x_range().contains(at.x) {
                    let column = cell_at(at).1;
                    // Down, up, and as they were.
                    done.sort = Some(match self.sort {
                        Some((c, false)) if c == column => Some((column, true)),
                        Some((c, true)) if c == column => None,
                        _ => Some((column, false)),
                    });
                }
            } else if sheet.rows > 0 {
                let mut cell = cell_at(at);
                let below = f64::from(at.y - body.top() + above) > f64::from(sheet.rows - first) * f64::from(high);
                if below {
                    self.pick = None;
                } else if !body.x_range().contains(at.x) {
                    // The number of a row stands for all of it.
                    let start = if shift { self.pick.map_or(cell.0, |p| p.0.0) } else { cell.0 };
                    cell.1 = sheet.columns - 1;
                    self.pick = Some(((start, 0), cell));
                } else {
                    self.pick = Some((if shift { self.pick.map_or(cell, |p| p.0) } else { cell }, cell));
                }
            }
        } else if response.double_clicked()
            && let Some(column) = pointer.and_then(border)
        {
            // As wide as what is in view.
            let texts = (first..last).filter_map(|n| (sheet.row)(n)?.1.get(column as usize)).map(|t| ui.painter().layout_no_wrap(short(t), ui::font(12.0, false), Color32::WHITE).size().x / 12.0);
            self.widths[column as usize] = (texts.fold(2.0, f32::max) + 1.7).min(120.0);
        }

        // --- What is seen ---
        let line = Stroke::new(1.0, p.line.gamma_multiply(0.6));
        let painter = ui.painter_at(body);
        let choice = self.choice();
        for n in first..last {
            let y = row_at(n);
            painter.hline(body.x_range(), y + high, line);
            let Some((_, cells)) = (sheet.row)(n) else { continue };
            let hits = (sheet.hits)(n);
            for c in from..to {
                let field = Rect::from_x_y_ranges(column_at(c), y..=y + high);
                let is_hit = |h: &&Hit| (h.1..h.2).contains(&(c as u32));
                if let Some(hit) = hits.iter().find(is_hit) {
                    let color = if sheet.now == Some(*hit) { Color32::from_rgb(255, 150, 40).gamma_multiply(0.7) } else { Color32::from_rgb(255, 214, 60).gamma_multiply(if p.dark { 0.3 } else { 0.5 }) };
                    painter.rect_filled(field.shrink(1.0), 3.0, color);
                }
                if choice.is_some_and(|(a, b)| (a.0..=b.0).contains(&n) && (a.1..=b.1).contains(&(c as u32))) {
                    painter.rect_filled(field, 0.0, p.accent.gamma_multiply(if p.dark { 0.4 } else { 0.22 }));
                }
                #[cfg(test)]
                self.places.push(((n, c as u32), field));
                if let Some(text) = cells.get(c).filter(|t| !t.is_empty()) {
                    self.text(&painter, field, text, size, false, p.ink, self.numbers.get(c).copied().unwrap_or(false));
                }
            }
        }
        for c in from..to {
            let x = column_at(c);
            painter.vline(if rtl { *x.start() } else { *x.end() }, body.top()..=row_at(last).min(body.bottom()), line);
        }
        // The names, and the numbers of the rows.
        let ground = ui::mix(p.card, p.ink, 0.045);
        let side = Rect::from_x_y_ranges(if rtl { body.right()..=rect.right() } else { rect.left()..=body.left() }, body.y_range());
        let painter = ui.painter_at(rect);
        painter.rect_filled(side, 0.0, ground);
        let numbers = ui.painter_at(side);
        for n in first..last {
            if let Some((number, _)) = (sheet.row)(n) {
                let chosen = choice.is_some_and(|(a, b)| (a.0..=b.0).contains(&n));
                numbers.text(pos2(side.right() - size * 0.6, row_at(n) + high / 2.0), egui::Align2::RIGHT_CENTER, number.saturating_add(first_number), ui::font(size * 0.82, false), if chosen { p.ink } else { p.muted });
            }
        }
        if top > 0.0 {
            let bar = Rect::from_min_max(rect.min, pos2(rect.right(), body.top()));
            painter.rect_filled(bar, 0.0, ground);
            let names = ui.painter_at(bar.with_min_x(body.left()).with_max_x(body.right()));
            for c in from..to {
                let field = Rect::from_x_y_ranges(column_at(c), bar.y_range());
                let sorted = self.sort.filter(|s| s.0 == c as u32);
                if sheet.sorts && response.contains_pointer() && self.pulled.is_none() && pointer.is_some_and(|at| field.contains(at)) {
                    names.rect_filled(field, 0.0, ui::mix(p.card, p.ink, 0.09));
                }
                let mut room = field.with_min_y(field.top() + above_names);
                if above_names > 0.0 {
                    let upper = field.with_max_y(field.top() + above_names);
                    names.text(upper.center() + vec2(0.0, size * 0.1), egui::Align2::CENTER_CENTER, column_name(c), ui::font(size * 0.8, false), p.muted);
                }
                if let Some((_, down)) = sorted {
                    let x = if rtl { field.left() + size } else { field.right() - size };
                    ui::sort_mark(&names, pos2(x, room.center().y), size * 0.92, down);
                    if rtl { room.min.x += size * 1.6 } else { room.max.x -= size * 1.6 }
                }
                match sheet.head {
                    Some(head) => if let Some(name) = head.get(c) { self.text(&names, room, name, size, true, p.ink, self.numbers.get(c).copied().unwrap_or(false)) },
                    None => self.text(&names, room, &column_name(c), size, false, p.muted, false),
                }
                let x = if rtl { field.left() } else { field.right() };
                names.vline(x, bar.y_range(), line);
            }
            painter.hline(rect.x_range(), body.top(), Stroke::new(1.0, p.line));
            if above_names > 0.0 {
                let corner = pos2(if rtl { side.right() } else { side.left() } + if rtl { -size * 0.6 } else { side.width() - size * 0.6 }, bar.bottom() - high * 0.575);
                painter.text(corner, egui::Align2::RIGHT_CENTER, 1, ui::font(size * 0.82, false), p.muted);
            }
        }
        painter.vline(if rtl { side.left() } else { side.right() }, rect.top()..=rect.bottom(), Stroke::new(1.0, p.line));
        self.bars(ui, body, sheet, whole, all);
        (done, response)
    }

    fn text(&self, painter: &Painter, field: Rect, text: &str, size: f32, strong: bool, color: Color32, number: bool) {
        let pad = size * 0.65;
        let room = field.shrink2(vec2(pad, 0.0));
        let (all, [wide, high], rtl) = cell(painter, text, size, strong, color);
        let x = if number && wide <= room.width() || rtl { room.right() - wide } else { room.left() };
        // What is cut off is told of with dots, which have a place of their own.
        let is_cut = wide > room.width() + pad;
        let mut shown = field.shrink2(vec2(pad * 0.5, 0.0));
        if is_cut {
            if rtl { shown.min.x += pad * 0.9 } else { shown.max.x -= pad * 0.9 }
        }
        let clip = painter.clip_rect().intersect(shown);
        if clip.width() <= 0.0 {
            return;
        }
        let within = painter.with_clip_rect(clip);
        let at = pos2(x, field.center().y - high / 2.0);
        for (corner, piece) in all {
            within.galley(at + corner.to_vec2(), piece, color);
        }
        if is_cut {
            let x = if rtl { field.left() } else { field.right() };
            let dots = Rect::from_center_size(pos2(if rtl { x + pad * 0.8 } else { x - pad * 0.8 }, field.center().y + size * 0.3), vec2(pad, size * 0.4));
            for n in [-1.0, 0.0, 1.0] {
                painter.circle_filled(dots.center() + vec2(n * size * 0.17, 0.0), size * 0.055, ui::c().muted);
            }
        }
    }

    fn bars(&mut self, ui: &mut Ui, body: Rect, sheet: &Sheet, whole: f32, all: f64) {
        let room = f64::from(body.height()) - 14.0;
        if all > room + 14.0 {
            let left = if self.rtl { body.left() } else { body.right() - 14.0 };
            let track = Rect::from_min_max(pos2(left, body.top() + 2.0), pos2(left + 14.0, body.bottom() - 2.0));
            if let Some(to) = parts::scroll_bar(ui, track, sheet.id.with("down"), &mut self.held[0], (room / all) as f32, (self.down / (all - room)) as f32) {
                self.down = f64::from(to) * (all - room);
                let y = ui.input(|i| i.pointer.latest_pos()).map_or(body.top(), |p| p.y);
                parts::scroll_label(ui, body, y, &crate::i18n::tr(&format!("Row {}", self.first() + 1 + u32::from(sheet.letters && sheet.head.is_some()))));
            }
        }
        if whole > body.width() {
            let over = whole - body.width() + 14.0;
            let (from, to) = if self.rtl { (16.0, 2.0) } else { (2.0, 16.0) };
            let track = Rect::from_min_max(pos2(body.left() + from, body.bottom() - 14.0), body.right_bottom() - vec2(to, 0.0));
            let at = self.aside / over;
            if let Some(to) = parts::scroll_bar(ui, track, sheet.id.with("aside"), &mut self.held[1], body.width() / whole, if self.rtl { 1.0 - at } else { at }) {
                self.aside = if self.rtl { 1.0 - to } else { to } * over;
            }
        }
    }
}

/// A line in the direction that it has itself, and its size.
fn cell(painter: &Painter, text: &str, size: f32, strong: bool, color: Color32) -> (Vec<(Pos2, Arc<Galley>)>, [f32; 2], bool) {
    let text = short(text);
    if text.is_ascii() {
        let galley = painter.layout_no_wrap(text, ui::font(size, strong), color);
        let size = galley.size();
        return (vec![(Pos2::ZERO, galley)], size.into(), false);
    }
    ui::need(painter.ctx(), &text);
    let chars: Vec<char> = text.chars().collect();
    let rtl = begins_right(chars.iter().copied());
    let laid = set(painter, &chars, &[Bit::new(chars.len() as u32, ui::font(size, strong), color)], Way { width: f32::INFINITY, wraps: false, lead: 1.4, rtl, place: Place::Left });
    (laid.pieces, [laid.wide, laid.high], rtl)
}

/// As in other programs: A to Z, and then AA.
pub fn column_name(mut n: usize) -> String {
    let mut name = String::new();
    loop {
        name.insert(0, (b'A' + (n % 26) as u8) as char);
        if n < 26 {
            return name;
        }
        n = n / 26 - 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_have_names_as_in_other_programs() {
        assert_eq!([0, 25, 26, 27, 701, 702].map(column_name), ["A", "Z", "AA", "AB", "ZZ", "AAA"]);
        assert!(is_number("-1,200.50") && is_number("۱۲٫۵") && !is_number("12 a") && !is_number("-"));
    }

    #[test]
    fn a_cell_is_chosen_with_the_keys_and_the_table_follows() {
        let ctx = egui::Context::default();
        crate::ui::install(&ctx, false);
        let all: Vec<(u32, Vec<String>)> = (0..1000).map(|n| (n, vec![n.to_string(), format!("some words {n}"), "x".repeat(300)])).collect();
        let head: Vec<String> = ["Number", "Words", "Long"].map(String::from).to_vec();
        let mut grid = Grid::default();
        let show = |grid: &mut Grid, keys: &[(Key, Modifiers)]| {
            let events = keys.iter().map(|(key, modifiers)| egui::Event::Key { key: *key, physical_key: None, pressed: true, repeat: false, modifiers: *modifiers }).collect();
            let mut done = Done::default();
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(500.0, 400.0))), events, ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                grid.keys(ui.ctx(), 1000, 3);
                let sheet = Sheet { id: egui::Id::unique("grid"), rows: 1000, columns: 3, head: Some(&head), size: 13.0, row: &|n| all.get(n as usize), hits: &|_| &[], now: None, sorts: true, letters: false, rtl: None };
                done = grid.show(ui, Rect::from_min_size(Pos2::ZERO, vec2(500.0, 400.0)), &sheet).0;
            });
            out.textures_delta.clear();
            done.seen
        };
        assert_eq!(show(&mut grid, &[]).start, 0);
        assert!(!grid.rtl && grid.numbers == [true, false, false]);
        grid.pick = Some(((0, 0), (0, 0)));
        for _ in 0..30 {
            show(&mut grid, &[(Key::ArrowDown, Modifiers::NONE)]);
        }
        let seen = show(&mut grid, &[(Key::ArrowRight, Modifiers::SHIFT)]);
        assert_eq!(grid.choice(), Some(((30, 0), (30, 1))));
        assert!(seen.contains(&30) && seen.start > 10, "{seen:?}");
        show(&mut grid, &[(Key::ArrowRight, Modifiers::NONE)]);
        assert!(grid.aside > 0.0, "the wide column comes into view");
        grid.show_cell((900, 0));
        assert!(show(&mut grid, &[]).contains(&900) && grid.aside == 0.0);
    }
}
