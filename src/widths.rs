//! How wide the user made the panes and columns, and the handles to pull them with. A double click on one brings the usual
//! width back.

use crate::i18n::rtl;
use crate::{places, ui};
use eframe::egui::{CursorIcon, Id, Rect, Response, Sense, Stroke, Ui, pos2, vec2};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};

type Kept = BTreeMap<String, f32>;

fn file() -> PathBuf {
    crate::scratch::home("archives").unwrap_or_else(places::data).join("widths.json")
}

fn read() -> Kept {
    let mut kept: Kept = std::fs::read(file()).ok().and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default();
    kept.retain(|_, wide| (1.0..10_000.0).contains(wide));
    kept
}

fn shelf() -> MutexGuard<'static, Kept> {
    static SHELF: OnceLock<Mutex<Kept>> = OnceLock::new();
    SHELF.get_or_init(|| Mutex::new(read())).lock().unwrap_or_else(|e| e.into_inner())
}

fn of(name: &str) -> Option<f32> {
    shelf().get(name).copied()
}

fn set(name: &str, wide: Option<f32>) {
    match wide {
        Some(wide) => shelf().insert(name.to_owned(), wide.round()),
        None => shelf().remove(name),
    };
}

/// Writes these down, once the mouse has let go. What another window has written meanwhile about the others stays.
fn save(names: &[String]) {
    // Two at once would each put back what the other has just changed.
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut kept = read();
    for name in names {
        match of(name) {
            Some(wide) => kept.insert(name.clone(), wide),
            None => kept.remove(name),
        };
    }
    if let Ok(text) = serde_json::to_vec(&kept) {
        let _ = places::write_safely(&file(), &text);
    }
}

/// The place to take hold of. The line in it is only seen while the mouse is there.
fn grip(ui: &Ui, id: Id, at: Rect, line: f32) -> Response {
    // Not among those that the Tab key goes through.
    let grip = ui.interact(at, id, Sense::CLICK | Sense::DRAG).on_hover_and_drag_cursor(CursorIcon::ResizeHorizontal);
    if grip.hovered() || grip.dragged() {
        ui.painter().vline(line, at.y_range(), Stroke::new(if grip.dragged() { 2.0 } else { 1.0 }, ui::c().accent));
    }
    grip
}

/// How far the mouse has gone since it took hold, and what `now` was then. Counted from there, so that the handle stays
/// below the mouse also after it could not follow for a while.
fn pulled<T: Clone + Send + Sync + 'static>(ui: &Ui, grip: &Response, now: impl FnOnce() -> T) -> Option<(T, f32)> {
    let id = grip.id.with("pulled");
    if grip.drag_started() {
        let from = ui.input(|i| i.pointer.press_origin()).or(grip.interact_pointer_pos())?;
        ui.data_mut(|d| d.insert_temp(id, (now(), from.x)));
    }
    if !grip.dragged() {
        return None;
    }
    let (was, from) = ui.data(|d| d.get_temp::<(T, f32)>(id))?;
    Some((was, grip.interact_pointer_pos()?.x - from))
}

// --- Panes ---

/// A pane at a side of the window.
#[derive(Clone, Copy, Debug)]
pub struct Pane {
    pub name: &'static str,
    pub usual: f32,
    pub least: f32,
}

impl Pane {
    pub const fn new(name: &'static str, usual: f32, least: f32) -> Self {
        Self { name, usual, least }
    }

    /// As wide as the user wants it.
    pub fn now(&self) -> f32 {
        of(self.name).unwrap_or(self.usual)
    }

    /// The same, but in a `room` where so much has to be left for what is beside it.
    pub fn wide(&self, room: f32, left: f32) -> f32 {
        self.now().min(room - left).max(self.least).round()
    }

    /// The handle at the inner edge of the pane that is at `rect`. `far` is one at the end of a line, on the right in English.
    /// It has to come after all else, to lie on top.
    pub fn handle(&self, ui: &Ui, rect: Rect, far: bool, room: f32, left: f32) {
        // More of it lies in the pane, as many lists have their scroll bar at the other side.
        const IN: f32 = 6.0;
        const OUT: f32 = 3.0;
        let on_right = far == rtl();
        let (x, turn) = if on_right { (rect.right(), 1.0) } else { (rect.left(), -1.0) };
        let at = Rect::from_two_pos(pos2(x - IN * turn, rect.top()), pos2(x + OUT * turn, rect.bottom()));
        let grip = grip(ui, Id::unique(("width-of", self.name)), at, x);
        if let Some((was, by)) = pulled(ui, &grip, || rect.width()) {
            set(self.name, Some((was + by * turn).min(room - left).max(self.least)));
            ui.ctx().request_repaint();
        }
        if grip.double_clicked() {
            set(self.name, None);
            ui.ctx().request_repaint();
        }
        if grip.drag_stopped() || grip.double_clicked() {
            save(&[self.name.to_owned()]);
        }
    }
}

// --- Columns ---

/// The columns of a table that always fills its room: the first one has what the others leave. The border between two of them
/// is pulled, so the one grows and the other shrinks.
#[derive(Clone, Copy)]
pub struct Table {
    pub name: &'static str,
    /// The first column keeps so much.
    pub first: f32,
}

/// Any other keeps so much.
const LEAST: f32 = 56.0;

impl Table {
    fn key(&self, column: &str) -> String {
        format!("{}: {column}", self.name)
    }

    /// How wide the others are, in a table so wide. They are given with their usual widths.
    pub fn wide(&self, others: &[(&str, f32)], width: f32) -> Vec<f32> {
        let mut all: Vec<f32> = others.iter().map(|(name, usual)| of(&self.key(name)).unwrap_or(*usual)).collect();
        // In a smaller window than the one they were made for, the last ones give way.
        let mut over = all.iter().sum::<f32>() + self.first - width;
        for wide in all.iter_mut().rev() {
            let less = (*wide - LEAST).max(0.0).min(over.max(0.0));
            *wide -= less;
            over -= less;
        }
        all
    }

    /// The handles between the columns, in the line with their names. `first` is where the second column begins.
    pub fn handles(&self, ui: &Ui, rect: Rect, first: f32, others: &[(&str, f32)]) {
        let all: Vec<f32> = std::iter::once(first).chain(others.iter().map(|o| o.1)).collect();
        let mut start = 0.0;
        for (n, (name, _)) in others.iter().enumerate() {
            start += all[n];
            let at = ui::part(rect, start - 10.0, 9.0);
            let line = at.center().x;
            ui.painter().vline(line, at.shrink2(vec2(0.0, 9.0)).y_range(), Stroke::new(1.0, ui::c().line));
            let grip = grip(ui, Id::unique(("width-of", self.name, *name)), at.shrink2(vec2(0.0, 4.0)), line);
            let near = |i: usize| i.checked_sub(1).map(|i| self.key(others[i].0));
            if let Some((was, by)) = pulled(ui, &grip, || all.clone())
                && was.len() == all.len()
            {
                let new = moved(&was, n, if rtl() { -by } else { by }, self.first);
                for (i, wide) in new.iter().enumerate().skip(1) {
                    set(&self.key(others[i - 1].0), Some(*wide));
                }
                ui.ctx().request_repaint();
            }
            if grip.double_clicked() {
                near(n).into_iter().chain(near(n + 1)).for_each(|key| set(&key, None));
                ui.ctx().request_repaint();
            }
            if grip.drag_stopped() || grip.double_clicked() {
                save(&others.iter().map(|o| self.key(o.0)).collect::<Vec<_>>());
            }
        }
    }
}

/// The widths after the border behind column `at` was moved. When the neighbour has no more to give, the next one does. All
/// together they stay as wide as they were.
fn moved(all: &[f32], at: usize, by: f32, first: f32) -> Vec<f32> {
    let mut new = all.to_vec();
    let (givers, taker): (Vec<usize>, usize) = if by > 0.0 { ((at + 1..all.len()).collect(), at) } else { ((0..=at).rev().collect(), at + 1) };
    let mut left = by.abs();
    for giver in givers {
        let less = (new[giver] - if giver == 0 { first } else { LEAST }).max(0.0).min(left);
        new[giver] -= less;
        new[taker] += less;
        left -= less;
    }
    new
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Context, Event, Modifiers, PointerButton, Pos2, RawInput};

    /// A mouse in a window of 1000 x 400 points, which `show` fills.
    struct Hand<F> {
        ctx: Context,
        time: f64,
        show: F,
    }

    impl<F: FnMut(&mut Ui)> Hand<F> {
        fn new(show: F) -> Self {
            let ctx = Context::default();
            ui::install(&ctx, true);
            let mut hand = Self { ctx, time: 0.0, show };
            hand.frame(Vec::new());
            hand
        }

        fn frame(&mut self, events: Vec<Event>) {
            self.time += 0.03;
            let input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 400.0))), time: Some(self.time), events, focused: true, ..Default::default() };
            let show = &mut self.show;
            let _ = self.ctx.run_ui(input, |ui| show(ui));
        }

        fn button(&mut self, pos: Pos2, pressed: bool) {
            self.frame(vec![Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }]);
        }

        fn drag(&mut self, way: &[f32]) {
            self.time += 1.0;
            let at = |x: f32| pos2(x, 15.0);
            self.frame(vec![Event::PointerMoved(at(way[0]))]);
            self.button(at(way[0]), true);
            for x in &way[1..] {
                self.frame(vec![Event::PointerMoved(at(*x))]);
            }
            self.button(at(way[way.len() - 1]), false);
            self.frame(Vec::new());
        }

        fn double_click(&mut self, x: f32) {
            self.time += 1.0;
            self.frame(vec![Event::PointerMoved(pos2(x, 15.0))]);
            for pressed in [true, false, true, false] {
                self.button(pos2(x, 15.0), pressed);
            }
            self.frame(Vec::new());
        }
    }

    #[test]
    fn a_pane_follows_the_mouse_and_is_remembered() {
        const NEAR: Pane = Pane::new("test near", 200.0, 120.0);
        const FAR: Pane = Pane::new("test far", 300.0, 150.0);
        let mut hand = Hand::new(|ui: &mut Ui| {
            let whole = Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 400.0));
            // What lies below it does not get the mouse.
            let below = ui.interact(whole, Id::unique("below"), Sense::click_and_drag());
            assert!(!below.dragged() && !below.clicked());
            let near = NEAR.wide(1000.0, 400.0);
            NEAR.handle(ui, ui::part(whole, 0.0, near), false, 1000.0, 400.0);
            let far = FAR.wide(1000.0 - near, 300.0);
            FAR.handle(ui, ui::part(whole, 1000.0 - far, far), true, 1000.0 - near, 300.0);
        });
        hand.drag(&[198.0, 230.0, 258.0]);
        assert_eq!((NEAR.now(), read().get("test near")), (260.0, Some(&260.0)));
        // Beyond the end it waits for the mouse to come back.
        hand.drag(&[258.0, 20.0, 5.0, 178.0]);
        assert_eq!(NEAR.now(), 180.0);
        hand.drag(&[178.0, 20.0]);
        assert_eq!(NEAR.now(), 120.0);
        hand.drag(&[118.0, 990.0]);
        assert_eq!(NEAR.now(), 600.0);
        hand.double_click(598.0);
        assert_eq!((NEAR.now(), read().get("test near")), (200.0, None));
        // The one at the other side grows to the left.
        hand.drag(&[702.0, 602.0]);
        assert_eq!(FAR.now(), 400.0);
        // In a small window it is narrower, and as before in a large one.
        assert_eq!((FAR.wide(600.0, 300.0), FAR.wide(400.0, 300.0), FAR.wide(900.0, 300.0)), (300.0, 150.0, 400.0));
    }

    #[test]
    fn a_border_moves_between_two_columns() {
        const TABLE: Table = Table { name: "test table", first: 200.0 };
        const USUAL: [(&str, f32); 3] = [("Size", 80.0), ("Kind", 100.0), ("Date", 120.0)];
        let wides = || TABLE.wide(&USUAL, 1000.0);
        let mut hand = Hand::new(|ui: &mut Ui| {
            let wide = TABLE.wide(&USUAL, 1000.0);
            let others: Vec<_> = USUAL.iter().zip(&wide).map(|(u, w)| (u.0, *w)).collect();
            TABLE.handles(ui, Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 32.0)), 1000.0 - wide.iter().sum::<f32>(), &others);
        });
        assert_eq!(wides(), [80.0, 100.0, 120.0]);
        // The first one shrinks, and the next has what it gave. The others stay.
        hand.drag(&[694.0, 660.0, 654.0]);
        assert_eq!(wides(), [120.0, 100.0, 120.0]);
        hand.drag(&[774.0, 784.0, 794.0]);
        assert_eq!(wides(), [140.0, 80.0, 120.0]);
        assert_eq!(read().get("test table: Kind"), Some(&80.0));
        // Only the two at a border become as they were.
        hand.double_click(794.0);
        assert_eq!(wides(), [80.0, 100.0, 120.0]);
    }

    #[test]
    fn columns_give_what_they_have() {
        let all = [300.0, 80.0, 60.0, 100.0];
        assert_eq!(moved(&all, 0, 10.0, 200.0), [310.0, 70.0, 60.0, 100.0]);
        assert_eq!(moved(&all, 0, 40.0, 200.0), [340.0, 56.0, 56.0, 88.0], "the neighbour first, then the next ones");
        assert_eq!(moved(&all, 2, -20.0, 200.0), [300.0, 64.0, 56.0, 120.0]);
        assert_eq!(moved(&all, 1, -900.0, 200.0), [200.0, 56.0, 184.0, 100.0]);
        assert_eq!(moved(&all, 1, 0.0, 200.0), all);
        for by in [-500.0, -33.0, 71.0, 500.0] {
            assert_eq!(moved(&all, 1, by, 200.0).iter().sum::<f32>(), 540.0);
        }
        // In a small window the last ones give way, for as long as it is small.
        let table = Table { name: "test small", first: 200.0 };
        assert_eq!(table.wide(&[("a", 100.0), ("b", 100.0)], 360.0), [100.0, 60.0]);
        assert_eq!(table.wide(&[("a", 100.0), ("b", 100.0)], 200.0), [56.0, 56.0]);
    }
}
