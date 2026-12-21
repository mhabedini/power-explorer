//! A menu in the look of Windows 11: a row of signs at the top, lines, and menus that open beside a line. With
//! the mouse or the keys.

use super::Do;
use crate::fluent::{self, Words};
use crate::{i18n, ui};
use eframe::egui::{self, Area, Color32, Context, Id, Key, Modifiers, Order, Pos2, Rect, ScrollArea, Sense, Stroke, StrokeKind, TextureHandle, Ui, Vec2, pos2, vec2};
use std::time::{Duration, Instant};

#[derive(Clone)]
pub enum Row {
    /// A thin line between two parts.
    Gap,
    /// Signs side by side: the sign, what it does, whether it can be done.
    Strip(Vec<(char, &'static str, Do, bool)>),
    Line(Box<Line>),
}

#[derive(Clone)]
pub struct Line {
    pub text: Words,
    pub sign: Option<char>,
    pub picture: Option<TextureHandle>,
    /// The keys that do the same.
    pub keys: &'static str,
    pub on: bool,
    pub ticked: bool,
    pub does: Do,
    pub below: Vec<Row>,
}

impl Row {
    pub fn line(sign: char, text: &str, keys: &'static str, does: Do) -> Self {
        Self::Line(Box::new(Line { text: Words::ours(text), sign: Some(sign), picture: None, keys, on: true, ticked: false, does, below: Vec::new() }))
    }

    /// The name of a folder, which is not translated.
    pub fn named(name: &str, does: Do) -> Self {
        Self::words(Words::Name(name.to_owned()), does)
    }

    pub fn words(text: Words, does: Do) -> Self {
        Self::Line(Box::new(Line { text, sign: Some('\u{E8B7}'), picture: None, keys: "", on: true, ticked: false, does, below: Vec::new() }))
    }

    pub fn tick(text: &str, ticked: bool, does: Do) -> Self {
        Self::Line(Box::new(Line { text: Words::ours(text), sign: None, picture: None, keys: "", on: true, ticked, does, below: Vec::new() }))
    }

    pub fn more(sign: char, text: &str, below: Vec<Row>) -> Self {
        Self::Line(Box::new(Line { text: Words::ours(text), sign: Some(sign), picture: None, keys: "", on: true, ticked: false, does: Do::Nothing, below }))
    }

    pub fn off(mut self, off: bool) -> Self {
        if let Self::Line(line) = &mut self {
            line.on = !off;
        }
        self
    }

    fn height(&self) -> f32 {
        match self {
            Self::Gap => 9.0,
            Self::Strip(_) => 44.0,
            Self::Line(_) => HEIGHT,
        }
    }
}

const HEIGHT: f32 = 31.0;
const PAD: f32 = 4.0;

pub struct Popup {
    at: Pos2,
    pub rows: Vec<Row>,
    /// The line that is marked in each menu that is open, from the first on.
    marks: Vec<Option<usize>>,
    /// Which menus below are open.
    open: Vec<usize>,
    /// When the mouse came to the marked line.
    since: Instant,
    /// It was only just opened, by the same click.
    fresh: bool,
}

pub enum Outcome {
    Open,
    Closed,
    Chosen(Do),
}

impl Popup {
    pub fn new(at: Pos2, rows: Vec<Row>) -> Self {
        Self { at, rows, marks: vec![None], open: Vec::new(), since: Instant::now(), fresh: true }
    }

    pub fn open_line(&mut self, which: impl Fn(&Row) -> bool) {
        if let Some(at) = self.rows.iter().position(which) {
            (self.open, self.marks) = (vec![at], vec![Some(at), None]);
        }
    }

    /// Other lines, from one place on. Marks and menus before it stay.
    pub fn set_rows(&mut self, rows: Vec<Row>, from: usize) {
        self.rows = rows;
        if self.open.first().is_some_and(|o| *o >= from) {
            self.open.clear();
            self.marks.truncate(1);
        }
        if self.marks[0].is_some_and(|m| m >= from) {
            self.marks[0] = None;
        }
    }

    fn rows_at(&self, depth: usize) -> &[Row] {
        let mut rows = &self.rows[..];
        for at in &self.open[..depth.min(self.open.len())] {
            match rows.get(*at) {
                Some(Row::Line(line)) => rows = &line.below,
                _ => return &[],
            }
        }
        rows
    }

    fn keys(&mut self, ctx: &Context) -> Option<Outcome> {
        let pressed = |key| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key));
        let depth = self.open.len();
        if pressed(Key::Escape) {
            if depth == 0 {
                return Some(Outcome::Closed);
            }
            self.close_from(depth - 1);
            return None;
        }
        let can = |row: &Row| matches!(row, Row::Line(l) if l.on);
        let rows = self.rows_at(depth).to_vec();
        let mark = self.marks.get(depth).copied().flatten();
        let step = |from: Option<usize>, down: bool| {
            let n = rows.len();
            let start = from.unwrap_or(if down { n.wrapping_sub(1) } else { 0 });
            (1..=n).map(|d| if down { (start + d) % n } else { (start + n - d % n) % n }).find(|i| can(&rows[*i]))
        };
        let (into, out) = if i18n::farsi() { (Key::ArrowLeft, Key::ArrowRight) } else { (Key::ArrowRight, Key::ArrowLeft) };
        if !rows.is_empty() && pressed(Key::ArrowDown) {
            self.marks[depth] = step(mark, true);
        } else if !rows.is_empty() && pressed(Key::ArrowUp) {
            self.marks[depth] = step(mark, false);
        } else if pressed(out) && depth > 0 {
            self.close_from(depth - 1);
        } else if let Some(at) = mark
            && let Some(Row::Line(line)) = rows.get(at)
            && line.on
        {
            let enter = pressed(Key::Enter) || pressed(Key::Space);
            if !line.below.is_empty() {
                if enter || pressed(into) {
                    self.open.push(at);
                    self.marks.push(None);
                    self.marks[depth + 1] = line.below.iter().position(can);
                }
            } else if enter {
                return Some(Outcome::Chosen(line.does.clone()));
            }
        }
        None
    }

    fn close_from(&mut self, depth: usize) {
        self.open.truncate(depth);
        self.marks.truncate(depth + 1);
    }

    /// Draws it, and says what became of it.
    pub fn show(&mut self, ctx: &Context) -> Outcome {
        if let Some(done) = self.keys(ctx) {
            return done;
        }
        let room = ctx.content_rect().shrink(6.0);
        let mut outcome = Outcome::Open;
        let mut rects: Vec<Rect> = Vec::new();
        let mut anchor = Rect::from_min_size(self.at, Vec2::ZERO);
        let mut depth = 0;
        while depth <= self.open.len() {
            let rows = self.rows_at(depth).to_vec();
            if rows.is_empty() && depth > 0 {
                self.close_from(depth - 1);
                break;
            }
            let (rect, marked, chosen) = self.level(ctx, depth, &rows, anchor, room);
            rects.push(rect);
            if let Some(does) = chosen {
                outcome = Outcome::Chosen(does);
            }
            match marked {
                Some(at) => anchor = at,
                None => break,
            }
            depth += 1;
        }
        let pressed = ctx.input(|i| i.pointer.any_pressed().then(|| i.pointer.interact_pos()).flatten());
        if !std::mem::take(&mut self.fresh) && pressed.is_some_and(|at| !rects.iter().any(|r| r.contains(at))) {
            return Outcome::Closed;
        }
        outcome
    }

    fn width(&self, ui: &Ui, rows: &[Row]) -> f32 {
        let p = ui::c();
        rows.iter()
            .map(|r| match r {
                Row::Line(l) => {
                    let keys = if l.keys.is_empty() { 0.0 } else { ui::as_is_galley(ui, l.keys, 12.0, false, p.muted, f32::INFINITY).0.size().x + 24.0 };
                    fluent::fitted(ui, &l.text, 13.5, false, p.ink, 340.0).0.size().x + keys + 40.0 + if l.below.is_empty() { 14.0 } else { 34.0 }
                }
                Row::Strip(signs) => signs.len() as f32 * 44.0 + 8.0,
                Row::Gap => 0.0,
            })
            .fold(200.0, f32::max)
            + 2.0 * PAD
    }

    /// One menu. Returns its place, that of the line whose menu is open, and what was chosen.
    fn level(&mut self, ctx: &Context, depth: usize, rows: &[Row], anchor: Rect, room: Rect) -> (Rect, Option<Rect>, Option<Do>) {
        let mut out = (Rect::NOTHING, None, None);
        Area::new(Id::unique(("explorer menu", depth))).order(Order::Foreground).fixed_pos(room.min).constrain(false).show(ctx, |ui| {
            ui::in_theme(|| {
                let p = ui::c();
                let size = vec2(self.width(ui, rows), rows.iter().map(Row::height).sum::<f32>() + 2.0 * PAD);
                let size = vec2(size.x, size.y.min(room.height()));
                let rect = place(anchor, size, room, depth == 0, i18n::farsi());
                fluent::shadow(ui, rect, fluent::ROUND);
                ui.painter().rect(rect, fluent::ROUND, p.card, Stroke::new(1.0, fluent::edge(0.5)), StrokeKind::Inside);
                // Nothing behind it is clicked through a gap.
                ui.interact(rect, ui.unique_id().with("ground"), Sense::CLICK);
                let inside = rect.shrink(PAD);
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inside).layout(ui::column()));
                child.set_clip_rect(rect);
                ScrollArea::vertical().id_salt(("menu", depth)).auto_shrink(false).show(&mut child, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    for (n, row) in rows.iter().enumerate() {
                        let (at, _) = ui.allocate_exact_size(vec2(ui.available_width(), row.height()), Sense::hover());
                        match row {
                            Row::Gap => {
                                ui.painter().hline(at.x_range(), at.center().y, Stroke::new(1.0, p.line));
                            }
                            Row::Strip(signs) => {
                                let each = (at.width() / signs.len() as f32).min(48.0);
                                for (i, (sign, hint, does, on)) in signs.iter().enumerate() {
                                    let cell = Rect::from_center_size(ui::part(at, i as f32 * each, each).center(), vec2(38.0, 36.0));
                                    let id = ui.unique_id().with((n, i));
                                    if *on {
                                        if fluent::icon_at(ui, cell, id, *sign, hint).clicked() {
                                            out.2 = Some(does.clone());
                                        }
                                    } else {
                                        ui::glyph(ui, cell.center(), *sign, 13.0, ui::mix(p.card, p.ink, 0.36));
                                    }
                                }
                            }
                            Row::Line(line) => {
                                if let Some(does) = self.line(ui, depth, n, at, line) {
                                    out.2 = Some(does);
                                }
                                if self.open.get(depth) == Some(&n) {
                                    out.1 = Some(at);
                                }
                            }
                        }
                    }
                });
                out.0 = rect;
            });
        });
        out
    }

    fn line(&mut self, ui: &mut Ui, depth: usize, n: usize, at: Rect, line: &Line) -> Option<Do> {
        let p = ui::c();
        let response = ui.interact(at, ui.unique_id().with((depth, n)), Sense::CLICK);
        let name = match &line.text {
            Words::Ours(t) => i18n::tr(t),
            Words::Name(t) => t.clone(),
        };
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::MenuItem, line.on, &name));
        let ctx = ui.ctx().clone();
        // Only a mouse that moves marks a line, so that the keys keep theirs.
        if response.hovered() && ctx.input(|i| i.pointer.delta() != Vec2::ZERO) && self.marks.get(depth) != Some(&Some(n)) {
            self.marks.truncate(depth + 1);
            self.marks[depth] = Some(n);
            self.since = Instant::now();
        }
        let marked = self.marks.get(depth) == Some(&Some(n));
        let open = self.open.get(depth) == Some(&n);
        const WAIT: Duration = Duration::from_millis(220);
        if marked && response.hovered() && !open {
            if self.since.elapsed() >= WAIT {
                if self.open.len() > depth {
                    self.open.truncate(depth);
                }
                if line.on && !line.below.is_empty() {
                    self.open.push(n);
                    self.marks.push(None);
                }
            } else {
                ctx.request_repaint_after(WAIT);
            }
        }
        if (marked || open) && line.on {
            ui.painter().rect_filled(at, 4.0, p.ink.gamma_multiply(0.065));
        }
        let ink = if line.on { p.ink } else { ui::mix(p.card, p.ink, 0.42) };
        let sign = Rect::from_center_size(ui::part(at, 9.0, 16.0).center(), Vec2::splat(16.0));
        match (&line.picture, line.sign) {
            _ if line.ticked => ui::glyph(ui, sign.center(), '\u{E73E}', 12.0, ink),
            (Some(picture), _) => {
                let all = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                ui.painter().image(picture.id(), sign, all, Color32::WHITE.gamma_multiply(if line.on { 1.0 } else { 0.4 }));
            }
            (None, Some(s)) => ui::glyph(ui, sign.center(), s, 14.0, ink),
            _ => {}
        }
        let mut end = 10.0;
        if !line.below.is_empty() {
            ui::glyph(ui, ui::part(at, at.width() - 20.0, 12.0).center(), if i18n::farsi() { '\u{E76B}' } else { '\u{E76C}' }, 9.0, ink);
            end = 28.0;
        }
        let words = ui::part(at, 36.0, at.width() - 36.0 - end);
        let low = |size: f32| words.with_min_y(at.center().y - size * 0.68);
        let mut width = words.width();
        if !line.keys.is_empty() {
            width -= fluent::line_far(ui, low(12.0), &Words::Name(line.keys.to_owned()), 12.0, false, p.muted).width() + 16.0;
        }
        fluent::line(ui, ui::part(low(13.5), 0.0, width), &line.text, 13.5, false, ink);
        if !response.clicked() || !line.on {
            return None;
        }
        if line.below.is_empty() {
            return Some(line.does.clone());
        }
        self.close_from(depth);
        self.open.push(n);
        self.marks.push(None);
        None
    }
}

/// Where a menu goes: from the mouse to the reading side, or beside the line that it belongs to, and
/// always inside the window.
fn place(anchor: Rect, size: Vec2, room: Rect, first: bool, farsi: bool) -> Rect {
    let (left, right) = if first { (anchor.left() - size.x, anchor.left()) } else { (anchor.left() - size.x - 2.0, anchor.right() + 2.0) };
    let fits = |x: f32| x >= room.left() && x + size.x <= room.right();
    let (one, other) = if farsi { (left, right) } else { (right, left) };
    let x = if fits(one) || !fits(other) { one } else { other };
    let y = if first { anchor.top() } else { anchor.top() - PAD };
    // One that would go out below opens upwards from the mouse, when there is room.
    let y = if first && y + size.y > room.bottom() && y - size.y >= room.top() { y - size.y } else { y };
    let x = x.min(room.right() - size.x).max(room.left());
    let y = y.min(room.bottom() - size.y).max(room.top());
    Rect::from_min_size(pos2(x, y), size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menus_stay_in_the_window() {
        let room = Rect::from_min_max(pos2(0.0, 0.0), pos2(1000.0, 700.0));
        let point = |x, y| Rect::from_min_size(pos2(x, y), Vec2::ZERO);
        let size = vec2(300.0, 400.0);
        assert_eq!(place(point(100.0, 100.0), size, room, true, false).min, pos2(100.0, 100.0));
        assert_eq!(place(point(100.0, 100.0), size, room, true, true).min, pos2(100.0, 100.0));
        assert_eq!(place(point(500.0, 100.0), size, room, true, true).min, pos2(200.0, 100.0));
        assert_eq!(place(point(900.0, 600.0), size, room, true, false).min, pos2(600.0, 200.0));
        assert_eq!(place(point(100.0, 350.0), size, room, true, false).min, pos2(100.0, 300.0));
        // Beside a line, on the other side when there is no room.
        let line = Rect::from_min_size(pos2(600.0, 300.0), vec2(300.0, 30.0));
        assert_eq!(place(line, size, room, false, false).right(), 598.0);
    }
}
