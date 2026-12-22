//! Things of any height below each other, of which only those in view are made: the rows of a text, or the parts of a page.
//! It scrolls, and text in it can be chosen from one thing into the next.

use super::choose::{Caret, Written};
use super::find::Hit;
use super::parts;
use super::setting::Laid;
use crate::ui;
use crate::viewer::pdf::letters::Line;
use crate::viewer::pdf::{Lead, Link};
use eframe::egui::{self, Color32, CursorIcon, Galley, Painter, Pos2, Rect, Response, Sense, Shape, Ui, Vec2, pos2, vec2};
use std::ops::Range;
use std::sync::Arc;

/// One of the things, ready to be drawn.
#[derive(Default)]
pub struct Item {
    pub size: Vec2,
    pub written: Written,
    /// Below the text, from the upper left corner on.
    pub under: Vec<Shape>,
    pub pieces: Vec<(Pos2, Arc<Galley>)>,
    /// Pictures: their place, and which they are.
    pub pictures: Vec<(Rect, usize)>,
}

/// Puts an item together.
#[derive(Default)]
pub struct Builder {
    chars: Vec<char>,
    spots: Vec<Rect>,
    lines: Vec<Line>,
    links: Vec<(Rect, String)>,
    under: Vec<Shape>,
    pieces: Vec<(Pos2, Arc<Galley>)>,
    pictures: Vec<(Rect, usize)>,
}

impl Builder {
    /// Text that was set, with its corner at a place. `links` tells which letters lead somewhere.
    pub fn put(&mut self, at: Pos2, chars: &[char], laid: Laid, links: &[(Range<u32>, &str)]) {
        let before = self.chars.len() as u32;
        self.chars.extend(chars);
        let first = self.spots.len();
        self.spots.resize(first + chars.len(), Rect::from_min_size(at, Vec2::ZERO));
        for row in &laid.rows {
            let letters = row.letters.start as usize..(row.letters.end as usize).min(chars.len());
            for n in letters.clone() {
                let [left, right] = laid.spots[n];
                self.spots[first + n] = Rect::from_min_max(at + vec2(left, row.top), at + vec2(right, row.bottom));
            }
            if !letters.is_empty() {
                self.lines.push(Line { from: before + letters.start as u32, to: before + letters.end as u32, rtl: row.rtl, upright: false });
            }
            for (range, to) in links {
                let own: Vec<usize> = letters.clone().filter(|n| range.contains(&(*n as u32))).collect();
                if !own.is_empty() {
                    let field = own.iter().fold(Rect::NOTHING, |all, n| all.union(self.spots[first + n]));
                    self.links.push((field, (*to).to_owned()));
                }
            }
        }
        self.pieces.extend(laid.pieces.into_iter().map(|(p, g)| (at + p.to_vec2(), g)));
    }

    /// Between two texts, as when a cell ends. It is copied, and not seen.
    pub fn part(&mut self, sign: char) {
        let at = self.spots.last().map_or(Pos2::ZERO, |r| r.right_top());
        self.chars.push(sign);
        self.spots.push(Rect::from_min_size(at, Vec2::ZERO));
    }

    pub fn under(&mut self, shape: impl Into<Shape>) {
        self.under.push(shape.into());
    }

    pub fn picture(&mut self, at: Rect, which: usize, link: Option<&str>) {
        self.pictures.push((at, which));
        self.link(at, link);
    }

    pub fn link(&mut self, at: Rect, to: Option<&str>) {
        self.links.extend(to.map(|l| (at, l.to_owned())));
    }

    /// Letters that are seen, but are not part of the text.
    pub fn draw(&mut self, at: Pos2, laid: Laid) {
        self.pieces.extend(laid.pieces.into_iter().map(|(p, g)| (at + p.to_vec2(), g)));
    }

    pub fn done(self, size: Vec2) -> Item {
        let size = size.max(vec2(1.0, 1.0));
        let share = |r: &Rect| [r.left() / size.x, r.top() / size.y, r.right() / size.x, r.bottom() / size.y];
        let links = self.links.into_iter().map(|(r, to)| Link { at: share(&r), to: Lead::Web(to) }).collect();
        let at = self.spots.iter().map(|r| share(r).map(|n| (n * 65535.0).round().clamp(0.0, 65535.0) as u16)).collect();
        Item { size, written: Written::new(self.chars, at, self.lines, links), under: self.under, pieces: self.pieces, pictures: self.pictures }
    }
}

#[derive(Default)]
struct Pick {
    from: Caret,
    to: Caret,
}

/// Where one looks, and what is chosen there.
#[derive(Default)]
pub struct Flow {
    /// The first one in view, and how much of it is above the edge.
    pub at: (u32, f32),
    pub aside: f32,
    /// How wide the widest of those was that were in view lately.
    wide: f32,
    /// So many are in view, and whether those are all there is.
    pub seen: f32,
    fits: bool,
    room: Vec2,
    pick: Option<Pick>,
    picking: bool,
    /// The last click was on it, so that Ctrl+C means the text and not the file.
    pub is_meant: bool,
    held: [Option<f32>; 2],
    /// To the end, once that is known.
    to_end: bool,
    /// So much of the first one is to be above the edge, as a share of it.
    pub share: Option<f32>,
    /// So much is still to be scrolled.
    by: f32,
    /// One that was found, to be brought into view as soon as it is here. Whoever goes elsewhere meanwhile stays there.
    show: Option<Hit>,
    #[cfg(test)]
    pub corner: Pos2,
}

/// What happened in it.
#[derive(Default)]
pub struct Done {
    /// The things in view, and where they are.
    pub seen: Vec<(u32, Rect, Option<Arc<Item>>)>,
    pub follow: Option<String>,
    pub leads: Option<String>,
    pub zoom: f32,
}

/// How it is to be shown.
pub struct View<'a> {
    pub id: egui::Id,
    pub count: u32,
    /// The height of one that has not come yet.
    pub usual: f32,
    /// What is found in one of them.
    pub hits: &'a dyn Fn(u32) -> Vec<(Hit, bool)>,
    /// The words beside the bar while it is held.
    pub label: &'a dyn Fn(u32) -> String,
}

impl Flow {
    pub fn has_choice(&self) -> bool {
        self.pick.as_ref().is_some_and(|p| p.from != p.to)
    }

    /// From the first letter to the last.
    pub fn choice(&self) -> Option<(Caret, Caret)> {
        self.pick.as_ref().filter(|p| p.from != p.to).map(|p| (p.from.min(p.to), p.from.max(p.to)))
    }

    pub fn choose(&mut self, from: Caret, to: Caret) {
        self.pick = Some(Pick { from, to });
    }

    pub fn let_go(&mut self) {
        self.pick = None;
    }

    pub fn go(&mut self, to: u32) {
        (self.at, self.by, self.to_end, self.share, self.show) = ((to, 0.0), 0.0, false, None, None);
    }

    pub fn go_to_end(&mut self) {
        (self.to_end, self.show) = (true, None);
    }

    pub fn roll(&mut self, by: f32) {
        self.by += by;
        (self.to_end, self.show) = (false, None);
    }

    pub fn page(&self) -> f32 {
        self.room.y * 0.9
    }

    pub fn show_hit(&mut self, hit: Hit) {
        self.show = Some(hit);
        self.to_end = false;
    }

    /// Scrolls through things whose heights are only known one by one.
    fn settle(&mut self, count: u32, high: &mut impl FnMut(u32) -> f32) {
        let last = count.saturating_sub(1);
        if self.at.0 > last {
            self.at = (last, f32::MAX);
        }
        if self.to_end {
            self.at = (last, f32::MAX);
        }
        if let Some(share) = self.share.take() {
            self.at.1 = share * high(self.at.0);
        }
        if self.at.1 == f32::MAX {
            // From its lower edge up.
            self.at.1 = high(last) - self.room.y;
        }
        self.at.1 += std::mem::take(&mut self.by);
        // Farther than anybody turns a wheel, so it ends in any case.
        for _ in 0..20_000 {
            if self.at.1 < 0.0 {
                if self.at.0 == 0 {
                    self.at.1 = 0.0;
                    break;
                }
                self.at.0 -= 1;
                self.at.1 += high(self.at.0);
            } else {
                let own = high(self.at.0);
                if self.at.1 < own || self.at.0 >= last {
                    break;
                }
                self.at.1 -= own;
                self.at.0 += 1;
            }
        }
        // Below the last one is nothing.
        let mut below = -self.at.1;
        let mut n = self.at.0;
        while below < self.room.y && n <= last {
            below += high(n);
            n += 1;
        }
        let empty = self.room.y - below;
        if empty > 0.5 && (self.at.0 > 0 || self.at.1 > 0.0) {
            self.at.1 -= empty;
            while self.at.1 < 0.0 && self.at.0 > 0 {
                self.at.0 -= 1;
                self.at.1 += high(self.at.0);
            }
            self.at.1 = self.at.1.max(0.0);
        }
    }

    /// `make` gives one of the things, or nothing while it is not here yet.
    pub fn show(&mut self, ui: &mut Ui, rect: Rect, view: &View, mut make: impl FnMut(&Ui, u32) -> Option<Arc<Item>>) -> (Done, Response) {
        let response = ui.interact(rect, view.id, Sense::click_and_drag());
        let mut done = Done { zoom: 1.0, ..Default::default() };
        self.room = rect.size();
        #[cfg(test)]
        {
            self.corner = rect.min;
        }
        if view.count == 0 {
            return (done, response);
        }
        let (by, zoom) = parts::moved(ui, &response);
        done.zoom = zoom;
        if by.y != 0.0 {
            self.roll(-by.y);
        }
        self.aside -= by.x;
        self.bring(ui, rect, &mut make);
        {
            let inner: &Ui = ui;
            self.settle(view.count, &mut |n| make(inner, n).map_or(view.usual, |i| i.size.y));
        }
        // Whole points, or the letters would be blurred.
        let scale = ui.ctx().pixels_per_point();
        let round = |n: f32| (n * scale).round() / scale;
        let mut top = rect.top() - round(self.at.1);
        let mut wide = 0.0f32;
        let mut n = self.at.0;
        while top < rect.bottom() && n < view.count {
            let item = make(ui, n);
            let size = item.as_ref().map_or(vec2(rect.width(), view.usual), |i| i.size);
            wide = wide.max(size.x);
            done.seen.push((n, Rect::from_min_size(pos2(rect.left(), top), size), item));
            top += size.y;
            n += 1;
        }
        self.seen = (n - self.at.0) as f32;
        self.fits = self.at.0 == 0 && self.at.1 <= 0.0 && n == view.count && top <= rect.bottom() + 0.5;
        // It does not jump back while one scrolls past a long line.
        self.wide = if self.aside > 0.0 { self.wide.max(wide) } else { wide };
        self.aside = round(self.aside.clamp(0.0, (self.wide - rect.width()).max(0.0)));
        for one in &mut done.seen {
            one.1 = one.1.translate(vec2(-self.aside, 0.0));
        }
        self.point(ui, &response, rect, &mut done);
        self.paint(ui, rect, view, &done);
        self.bars(ui, rect, view);
        (done, response)
    }

    /// A place that was found comes into view, unless it is there already.
    fn bring(&mut self, ui: &Ui, rect: Rect, make: &mut impl FnMut(&Ui, u32) -> Option<Arc<Item>>) {
        let Some(hit) = self.show else { return };
        let Some(item) = make(ui, hit.0) else {
            // It is asked for now, and shown when it has come.
            if !(self.at.0..self.at.0 + self.seen as u32).contains(&hit.0) {
                self.at = (hit.0, 0.0);
                self.by = -rect.height() * 0.35;
            }
            return;
        };
        self.show = None;
        let field = item.written.fields(hit.1, hit.2).first().copied().map(|r| Rect::from_min_max(pos2(r.left() * item.size.x, r.top() * item.size.y), pos2(r.right() * item.size.x, r.bottom() * item.size.y)));
        let field = field.unwrap_or(Rect::from_min_size(Pos2::ZERO, vec2(1.0, 20.0)));
        // How far below the edge it is now, when it is near.
        let near = (hit.0 >= self.at.0 && hit.0 - self.at.0 < 200).then(|| {
            let mut top = -self.at.1;
            for n in self.at.0..hit.0 {
                top += make(ui, n).map_or(20.0, |i| i.size.y);
                if top > rect.height() {
                    break;
                }
            }
            top + field.top()
        });
        if !near.is_some_and(|top| top > 50.0 && top + field.height() < rect.height() - 30.0) {
            self.at = (hit.0, field.top());
            self.by = -rect.height() * 0.35;
        }
        if field.left() < self.aside + 20.0 || field.right() > self.aside + rect.width() - 30.0 {
            self.aside = (field.left() - rect.width() * 0.3).max(0.0);
            self.wide = self.wide.max(item.size.x);
        }
    }

    fn caret(&self, at: Pos2, seen: &[(u32, Rect, Option<Arc<Item>>)]) -> Option<Caret> {
        let far = |r: &Rect| (r.top() - at.y).max(at.y - r.bottom()).max(0.0);
        let (n, rect, item) = seen.iter().filter(|s| s.2.is_some()).min_by(|a, b| far(&a.1).total_cmp(&far(&b.1)))?;
        let item = item.as_ref()?;
        let share = ((at - rect.min) / rect.size()).to_pos2();
        Some((*n, item.written.near(share, item.size).unwrap_or(0)))
    }

    fn point(&mut self, ui: &Ui, response: &Response, rect: Rect, done: &mut Done) {
        let ctx = ui.ctx();
        let (at, touches) = ui.input(|i| (i.pointer.latest_pos(), i.any_touches()));
        if ui.input(|i| i.pointer.any_pressed()) {
            self.is_meant = response.contains_pointer();
        }
        let Some(at) = at else { return };
        let under = done.seen.iter().find(|s| s.1.y_range().contains(at.y) && rect.contains(at)).and_then(|(n, r, item)| Some((*n, ((at - r.min) / r.size()).to_pos2(), item.clone()?)));
        let link = under.as_ref().filter(|_| response.contains_pointer() && !self.picking).and_then(|(_, share, item)| {
            let on = |l: &&Link| Rect::from_min_max(pos2(l.at[0], l.at[1]), pos2(l.at[2], l.at[3])).contains(*share);
            item.written.links.iter().find(on).and_then(|l| if let Lead::Web(to) = &l.to { Some(to.clone()) } else { None })
        });
        let over_words = under.as_ref().is_some_and(|(_, share, item)| item.written.is_over(*share));
        let shift = ui.input(|i| i.modifiers.shift);
        if response.drag_started_by(egui::PointerButton::Primary) && !touches {
            let begun = ui.input(|i| i.pointer.press_origin()).unwrap_or(at);
            if shift && self.pick.is_some() {
                self.picking = true;
            } else if let Some(from) = self.caret(begun, &done.seen) {
                self.pick = Some(Pick { from, to: from });
                self.picking = true;
            }
        }
        if self.picking {
            self.picking = ui.input(|i| i.pointer.primary_down());
            if let (Some(to), Some(pick)) = (self.caret(at, &done.seen), &mut self.pick) {
                pick.to = to;
            }
            // Past the edge it goes on.
            let past = |low: f32, high: f32, at: f32| ((at - high + 12.0).max(0.0) - (low + 12.0 - at).max(0.0)) * 0.4;
            let (down, right) = (past(rect.top(), rect.bottom(), at.y), past(rect.left(), rect.right(), at.x));
            if self.picking && (down != 0.0 || right != 0.0) {
                self.roll(down.clamp(-40.0, 40.0));
                self.aside = (self.aside + right.clamp(-30.0, 30.0)).clamp(0.0, (self.wide - rect.width()).max(0.0));
                ctx.request_repaint();
            }
        } else if response.triple_clicked() || response.double_clicked() {
            if let Some((n, letter)) = self.caret(at, &done.seen).filter(|_| over_words)
                && let Some((.., item)) = &under
            {
                let (from, to) = if response.triple_clicked() { item.written.line(letter) } else { item.written.word(letter) };
                self.pick = Some(Pick { from: (n, from), to: (n, to) });
            }
        } else if response.clicked() {
            let to = self.caret(at, &done.seen);
            match (&mut self.pick, to) {
                _ if link.is_some() => {
                    self.pick = None;
                    done.follow = link.clone();
                }
                (Some(pick), Some(to)) if shift => pick.to = to,
                (pick, to) => *pick = to.map(|c| Pick { from: c, to: c }),
            }
        }
        if response.contains_pointer() || self.picking {
            if link.is_some() {
                ctx.set_cursor_icon(CursorIcon::PointingHand);
                done.leads = link;
            } else if over_words || self.picking {
                ctx.set_cursor_icon(CursorIcon::Text);
            }
        }
    }

    fn paint(&self, ui: &Ui, rect: Rect, view: &View, done: &Done) {
        let p = ui::c();
        let painter: Painter = ui.painter_at(rect);
        let choice = self.choice();
        for (n, at, item) in &done.seen {
            let Some(item) = item else { continue };
            for shape in &item.under {
                let mut shape = shape.clone();
                shape.translate(at.min.to_vec2());
                painter.add(shape);
            }
            let field = |r: Rect| Rect::from_min_max(at.min + r.min.to_vec2() * at.size(), at.min + r.max.to_vec2() * at.size());
            for (hit, now) in (view.hits)(*n) {
                let color = if now { Color32::from_rgb(255, 150, 40).gamma_multiply(0.75) } else { Color32::from_rgb(255, 214, 60).gamma_multiply(if p.dark { 0.45 } else { 0.65 }) };
                for r in item.written.fields(hit.1, hit.2) {
                    painter.rect_filled(field(r).expand2(vec2(1.0, 0.0)), 2.0, color);
                }
            }
            if let Some((from, to)) = choice.filter(|(from, to)| (from.0..=to.0).contains(n)) {
                let color = p.accent.gamma_multiply(if p.dark { 0.45 } else { 0.3 });
                let (a, b) = (if *n == from.0 { from.1 } else { 0 }, if *n == to.0 { to.1 } else { u32::MAX });
                for r in item.written.fields(a, b) {
                    painter.rect_filled(field(r), 0.0, color);
                }
                // An empty line is chosen too.
                if item.written.len() == 0 && *n < to.0 {
                    painter.rect_filled(Rect::from_min_size(at.min, vec2(5.0, at.height())), 0.0, color);
                }
            }
            for (corner, galley) in &item.pieces {
                painter.galley(at.min + corner.to_vec2(), galley.clone(), p.ink);
            }
        }
    }

    fn bars(&mut self, ui: &mut Ui, rect: Rect, view: &View) {
        let count = f64::from(view.count);
        let seen = f64::from(self.seen).max(1.0);
        if !self.fits {
            let track = Rect::from_min_max(pos2(rect.right() - 14.0, rect.top() + 2.0), rect.right_bottom() - vec2(0.0, 2.0));
            let most = (count - seen + 1.0).max(1.0);
            let place = f64::from(self.at.0) + f64::from((self.at.1 / view.usual.max(1.0)).min(0.99));
            if let Some(to) = parts::scroll_bar(ui, track, view.id.with("down"), &mut self.held[0], (seen / count.max(1.0)) as f32, (place / most) as f32) {
                if to >= 0.9999 {
                    self.at = (view.count - 1, f32::MAX);
                } else {
                    let to = f64::from(to) * most;
                    self.at = ((to as u32).min(view.count - 1), to.fract() as f32 * view.usual);
                }
                (self.to_end, self.show) = (false, None);
                let y = ui.input(|i| i.pointer.latest_pos()).map_or(rect.top(), |p| p.y);
                parts::scroll_label(ui, rect, y, &(view.label)(self.at.0.min(view.count - 1)));
            }
        }
        if self.wide > rect.width() + 1.0 {
            let track = Rect::from_min_max(pos2(rect.left() + 2.0, rect.bottom() - 14.0), rect.right_bottom() - vec2(16.0, 0.0));
            let over = self.wide - rect.width();
            if let Some(to) = parts::scroll_bar(ui, track, view.id.with("aside"), &mut self.held[1], rect.width() / self.wide, self.aside / over) {
                self.aside = to * over;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One frame of a thousand lines. Those from 500 on may not be here yet.
    fn frame(ctx: &egui::Context, flow: &mut Flow, all: bool) {
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let view = View { id: egui::Id::unique("a flow"), count: 1000, usual: 20.0, hits: &|_| Vec::new(), label: &|_| String::new() };
            let rect = Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0));
            flow.show(ui, rect, &view, |_, n| (all || n < 500).then(|| Arc::new(Item { size: vec2(100.0, 20.0), ..Default::default() })));
        });
        out.textures_delta.clear();
    }

    #[test]
    fn what_was_found_does_not_pull_back_who_went_elsewhere() {
        let ctx = egui::Context::default();
        crate::ui::install(&ctx, false);
        let ways: [(fn(&mut Flow), Range<u32>); 3] = [(|f| f.go(100), 100..101), (Flow::go_to_end, 984..986), (|f| f.roll(-4000.0), 280..300)];
        for (n, (way, place)) in ways.into_iter().enumerate() {
            let mut flow = Flow::default();
            flow.show_hit((700, 0, 1));
            (0..3).for_each(|_| frame(&ctx, &mut flow, false));
            assert!((680..700).contains(&flow.at.0), "it is waited for: {}", flow.at.0);
            if n == 2 {
                flow.at = (490, 0.0);
            }
            way(&mut flow);
            (0..3).for_each(|_| frame(&ctx, &mut flow, false));
            (0..3).for_each(|_| frame(&ctx, &mut flow, true));
            assert!(place.contains(&flow.at.0), "way {n} led to {}", flow.at.0);
        }
        // Who stays sees it when it comes.
        let mut flow = Flow::default();
        flow.show_hit((700, 0, 1));
        (0..3).for_each(|_| frame(&ctx, &mut flow, false));
        (0..3).for_each(|_| frame(&ctx, &mut flow, true));
        assert!((680..700).contains(&flow.at.0) && flow.show.is_none());
    }
}
