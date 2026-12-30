//! Beside the pages: small ones to go through, and the chapters.

use super::choose::turned_size;
use super::sheets::{Seen, Sheets, piece};
use crate::fluent::{self, Words, within};
use crate::i18n::{self, farsi, tr};
use crate::ui;
use crate::viewer::pdf::{Chapter, Lead, Plan};
use crate::widths::Pane;
use eframe::egui::{self, Color32, CursorIcon, Pos2, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use std::collections::HashSet;

pub const WIDE: Pane = Pane::new("viewer-side", 224.0, 212.0);
/// The longer side of a small page.
const LONG: f32 = 168.0;
const LABEL: f32 = 30.0;

pub struct Side {
    pub open: bool,
    /// 0: the pages, 1: the chapters.
    tab: usize,
    /// Those whose parts are seen.
    unfolded: HashSet<usize>,
    /// The page that was in view last, so that the list only moves when that changes.
    last: Option<u32>,
}

impl Default for Side {
    fn default() -> Self {
        Self { open: true, tab: 0, unfolded: HashSet::new(), last: None }
    }
}

impl Side {
    /// For the next file.
    pub fn again(&self) -> Self {
        Self { open: self.open, tab: self.tab, ..Default::default() }
    }

    pub fn begin(&mut self, plan: &Plan) {
        /// A short list is seen as a whole.
        const SHORT: usize = 40;
        self.unfolded = if plan.chapters.len() <= SHORT { (0..plan.chapters.len()).collect() } else { HashSet::new() };
        self.last = None;
    }

    /// Those that are in view, by their numbers.
    fn rows(&self, chapters: &[Chapter]) -> Vec<usize> {
        let mut rows = Vec::new();
        let mut hidden: Option<u8> = None;
        for (n, one) in chapters.iter().enumerate() {
            if hidden.is_some_and(|deep| one.deep > deep) {
                continue;
            }
            hidden = (!self.unfolded.contains(&n)).then_some(one.deep);
            rows.push(n);
        }
        rows
    }
}

fn has_parts(chapters: &[Chapter], n: usize) -> bool {
    chapters.get(n + 1).is_some_and(|next| next.deep > chapters[n].deep)
}

/// The one that a place belongs to.
fn chapter_at(chapters: &[Chapter], page: u32) -> Option<usize> {
    let mut best: Option<(u32, usize)> = None;
    for (n, one) in chapters.iter().enumerate() {
        if let Some(Lead::Page(at, _)) = one.to
            && at <= page
            && best.is_none_or(|b| at >= b.0)
        {
            best = Some((at, n));
        }
    }
    best.map(|b| b.1)
}

impl Sheets {
    pub fn show_side(&mut self, ui: &mut Ui, rect: Rect) {
        let Some(plan) = &self.plan else { return };
        let mut rest = rect.shrink2(vec2(8.0, 6.0));
        let several = !plan.chapters.is_empty();
        if several {
            let mut tab = self.side.tab;
            within(ui, rest.with_max_y(rest.top() + 40.0), ui::column(), |ui| {
                if fluent::tabs(ui, &["Pages", "Chapters"], &mut tab) {
                    self.side.last = None;
                }
            });
            self.side.tab = tab;
            rest.min.y += 46.0;
        }
        within(ui, rest, ui::column(), |ui| {
            ui.set_clip_rect(rest.intersect(ui.clip_rect()));
            if several && self.side.tab == 1 { self.chapter_list(ui) } else { self.page_list(ui) }
        });
    }

    /// For the picture tour: the chapters, or words that are looked for.
    pub fn tour(&mut self, words: &str) {
        self.side.tab = 1;
        if !words.is_empty() {
            self.look_for_words();
            self.find.typed = words.into();
            self.choose_page();
        }
    }

    fn page_list(&mut self, ui: &mut Ui) {
        let here = self.page();
        let moved = self.side.last.replace(here) != Some(here);
        self.small_side = (LONG * ui.ctx().pixels_per_point()).round() as u32;
        let Some(plan) = &self.plan else { return };
        let p = ui::c();
        let sizes: Vec<egui::Vec2> = plan.pages.iter().map(|s| vec2(s[0], s[1])).collect();
        let shown = |n: usize| {
            let size = turned_size(sizes[n], self.turns());
            size * (LONG / size.x.max(size.y))
        };
        let mut tops = Vec::with_capacity(sizes.len() + 1);
        let mut sum = 6.0;
        for n in 0..sizes.len() {
            tops.push(sum);
            sum += shown(n).y + LABEL;
        }
        tops.push(sum);
        let (mut to, mut wanted) = (None, Vec::new());
        ScrollArea::vertical().id_salt(("small pages", self.whose())).auto_shrink(false).show_viewport(ui, |ui, view| {
            let wide = ui.available_width();
            ui.set_height(sum);
            // In Farsi an empty part begins at its right side.
            let origin = ui.max_rect().min;
            if moved {
                let n = here as usize;
                ui.scroll_to_rect(Rect::from_min_max(origin + vec2(0.0, tops[n] - 8.0), origin + vec2(wide, tops[n + 1])), None);
            }
            let first = tops.partition_point(|t| *t <= view.top()).saturating_sub(1);
            for n in (first..sizes.len()).take_while(|n| tops[*n] < view.bottom()) {
                let size = shown(n);
                let at = Rect::from_min_size(origin + vec2((wide - size.x) / 2.0, tops[n]), size);
                let page = n as u32;
                let response = ui.interact(at.expand2(vec2(6.0, 4.0)).with_max_y(at.bottom() + 22.0), ui.scope_id().with(("small page", n)), Sense::click());
                let label = i18n::numerals(&(n + 1).to_string());
                response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, page == here, tr(&format!("Page {}", n + 1))));
                ui.painter().rect_filled(at, 0.0, Color32::WHITE);
                match self.small.get(&page) {
                    Some(texture) => {
                        let one = Seen { page, rect: at, size: sizes[n], turns: self.turns() };
                        ui.painter().add(piece(&one, texture, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0))));
                    }
                    None => wanted.push(page),
                }
                let (line, at_line) = match () {
                    _ if page == here => (Stroke::new(2.5, p.accent), at.expand(2.0)),
                    _ if response.hovered() => (Stroke::new(1.5, p.muted), at.expand(1.0)),
                    _ => (Stroke::new(1.0, Color32::from_black_alpha(45)), at),
                };
                ui.painter().rect_stroke(at_line, 1.0, line, StrokeKind::Outside);
                if response.has_focus() {
                    ui::focus_ring(ui, at.expand(4.0));
                }
                ui::centered(ui, pos2(at.center().x, at.bottom() + 13.0), &label, 12.0, page == here, if page == here { p.ink } else { p.muted });
                if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    to = Some(page);
                }
            }
        });
        self.small_wanted = wanted;
        if let Some(page) = to {
            self.go(page, 0.0);
        }
    }

    fn chapter_list(&mut self, ui: &mut Ui) {
        const ROW: f32 = 32.0;
        let here = self.page();
        let moved = self.side.last.replace(here) != Some(here);
        let Some(plan) = &self.plan else { return };
        let p = ui::c();
        let rows = self.side.rows(&plan.chapters);
        let now = chapter_at(&plan.chapters, here);
        let (mut to, mut fold) = (None, None);
        ScrollArea::vertical().id_salt(("chapters", self.whose())).auto_shrink(false).show_viewport(ui, |ui, view| {
            let wide = ui.available_width() - 6.0;
            ui.set_height(rows.len() as f32 * ROW);
            // In Farsi an empty part begins at its right side.
            let origin = ui.max_rect().min;
            if moved && let Some(row) = now.and_then(|n| rows.iter().position(|r| *r == n)) {
                ui.scroll_to_rect(Rect::from_min_size(origin + vec2(0.0, row as f32 * ROW), vec2(wide, ROW)), None);
            }
            let first = (view.top() / ROW).max(0.0) as usize;
            for (row, n) in rows.iter().enumerate().skip(first).take_while(|(row, _)| (*row as f32) * ROW < view.bottom()) {
                let one = &plan.chapters[*n];
                let place = Rect::from_min_size(origin + vec2(0.0, row as f32 * ROW), vec2(wide, ROW - 2.0));
                let response = ui.interact(place, ui.scope_id().with(("chapter", n)), Sense::click());
                response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, now == Some(*n), &one.name));
                if now == Some(*n) {
                    ui.painter().rect_filled(place, 5.0, p.chosen);
                } else if response.hovered() {
                    ui.painter().rect_filled(place, 5.0, p.subtle);
                }
                let deep = f32::from(one.deep.min(8)) * 12.0;
                if has_parts(&plan.chapters, *n) {
                    let arrow = ui::part(place, deep, 24.0);
                    let sign = if self.side.unfolded.contains(n) { '\u{E70D}' } else if farsi() { '\u{E76B}' } else { '\u{E76C}' };
                    ui::glyph(ui, arrow.center(), sign, 9.0, p.muted);
                    let turn = ui.interact(arrow, response.id.with("fold"), Sense::click());
                    let hint = if self.side.unfolded.contains(n) { "Hide its parts" } else { "Show its parts" };
                    turn.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{} {}", tr(hint), one.name)));
                    if turn.has_focus() {
                        ui::focus_ring(ui, arrow.shrink(3.0));
                    }
                    if ui::tip(turn, hint).clicked() {
                        fold = Some(*n);
                    }
                }
                if response.has_focus() {
                    ui::focus_ring(ui, place.shrink(2.0));
                }
                let words = ui::part(place, deep + 24.0, wide - deep - 30.0);
                let name = Words::Name(i18n::own_way(&one.name));
                fluent::line(ui, words.with_min_y(place.top() + 6.0), &name, 13.0, now == Some(*n), if one.to.is_some() { p.ink } else { p.muted });
                if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    to = one.to.clone();
                }
            }
        });
        if let Some(n) = fold {
            if !self.side.unfolded.remove(&n) {
                self.side.unfolded.insert(n);
            }
        }
        match to {
            Some(Lead::Page(page, share)) => {
                self.follow(page, share);
                // The list stays where it was clicked.
                self.side.last = Some(self.page());
            }
            Some(lead) => self.follow_link(&lead),
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chapters_are_folded() {
        let one = |deep, page| Chapter { name: String::new(), deep, to: Some(Lead::Page(page, 0.0)) };
        let all = [one(0, 0), one(1, 2), one(2, 3), one(0, 5), one(0, 9)];
        let mut side = Side::default();
        assert_eq!(side.rows(&all), [0, 3, 4]);
        side.unfolded.insert(0);
        assert_eq!(side.rows(&all), [0, 1, 3, 4]);
        side.unfolded.insert(1);
        assert_eq!(side.rows(&all), [0, 1, 2, 3, 4]);
        assert!(has_parts(&all, 1) && !has_parts(&all, 2) && !has_parts(&all, 4));
        assert_eq!([0, 4, 5, 100].map(|p| chapter_at(&all, p)), [Some(0), Some(2), Some(3), Some(4)]);
        assert_eq!(chapter_at(&all[3..], 1), None);
    }
}
