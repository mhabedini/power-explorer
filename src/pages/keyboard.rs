//! A picture of the keyboard that fills in as keys are pressed.

use super::{Cx, Evidence, Page, small};
use crate::device::keyboard::{KeyEvent, KeyHook, extra_name};
use crate::model::{Outcome, Status, TestId};
use crate::ui;
use eframe::egui::{self, Align2, FontId, Rect, Sense, Ui, pos2, vec2};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

struct Key {
    label: &'static str,
    code: u16,
    width: f32,
    /// Keys that many laptops leave out, or put behind Fn. Shown, but not required.
    optional: bool,
}

const fn k(label: &'static str, code: u16) -> Key {
    Key { label, code, width: 1.0, optional: false }
}
const fn wide(label: &'static str, code: u16, width: f32) -> Key {
    Key { label, code, width, optional: false }
}
const fn maybe(label: &'static str, code: u16, width: f32) -> Key {
    Key { label, code, width, optional: true }
}

/// Every row is 15 units wide.
const MAIN: [&[Key]; 7] = [
    &[
        maybe("PrtSc", 0x137, 1.25), maybe("Insert", 0x152, 1.25), maybe("Delete", 0x153, 1.25),
        maybe("Home", 0x147, 1.25), maybe("End", 0x14F, 1.25), maybe("Pg Up", 0x149, 1.25),
        maybe("Pg Dn", 0x151, 1.25), maybe("Menu", 0x15D, 1.25), maybe("ISO \\", 0x56, 1.25),
    ],
    &[
        wide("Esc", 0x01, 1.2), wide("F1", 0x3B, 1.15), wide("F2", 0x3C, 1.15), wide("F3", 0x3D, 1.15),
        wide("F4", 0x3E, 1.15), wide("F5", 0x3F, 1.15), wide("F6", 0x40, 1.15), wide("F7", 0x41, 1.15),
        wide("F8", 0x42, 1.15), wide("F9", 0x43, 1.15), wide("F10", 0x44, 1.15), wide("F11", 0x57, 1.15),
        wide("F12", 0x58, 1.15),
    ],
    &[
        k("`", 0x29), k("1", 0x02), k("2", 0x03), k("3", 0x04), k("4", 0x05), k("5", 0x06), k("6", 0x07),
        k("7", 0x08), k("8", 0x09), k("9", 0x0A), k("0", 0x0B), k("-", 0x0C), k("=", 0x0D),
        wide("Backspace", 0x0E, 2.0),
    ],
    &[
        wide("Tab", 0x0F, 1.5), k("Q", 0x10), k("W", 0x11), k("E", 0x12), k("R", 0x13), k("T", 0x14),
        k("Y", 0x15), k("U", 0x16), k("I", 0x17), k("O", 0x18), k("P", 0x19), k("[", 0x1A), k("]", 0x1B),
        wide("\\", 0x2B, 1.5),
    ],
    &[
        wide("Caps", 0x3A, 1.75), k("A", 0x1E), k("S", 0x1F), k("D", 0x20), k("F", 0x21), k("G", 0x22),
        k("H", 0x23), k("J", 0x24), k("K", 0x25), k("L", 0x26), k(";", 0x27), k("'", 0x28),
        wide("Enter", 0x1C, 2.25),
    ],
    &[
        wide("Shift", 0x2A, 2.25), k("Z", 0x2C), k("X", 0x2D), k("C", 0x2E), k("V", 0x2F), k("B", 0x30),
        k("N", 0x31), k("M", 0x32), k(",", 0x33), k(".", 0x34), k("/", 0x35), wide("Shift", 0x36, 2.75),
    ],
    &[
        wide("Ctrl", 0x1D, 1.25), wide("Win", 0x15B, 1.25), wide("Alt", 0x38, 1.25),
        wide("Space", 0x39, 5.0), wide("Alt", 0x138, 1.25), maybe("Ctrl", 0x11D, 1.0),
        k("\u{2190}", 0x14B), k("\u{2191}", 0x148), k("\u{2193}", 0x150), k("\u{2192}", 0x14D),
    ],
];

/// Lined up with the main rows, so the first row is empty.
const PAD: [&[Key]; 7] = [
    &[],
    &[],
    &[k("Num", 0x145), k("/", 0x135), k("*", 0x37), k("-", 0x4A)],
    &[k("7", 0x47), k("8", 0x48), k("9", 0x49), k("+", 0x4E)],
    &[k("4", 0x4B), k("5", 0x4C), k("6", 0x4D)],
    &[k("1", 0x4F), k("2", 0x50), k("3", 0x51), k("Ent", 0x11C)],
    &[wide("0", 0x52, 2.0), k(".", 0x53)],
];

#[derive(Default)]
pub struct Keyboard {
    hook: Option<KeyHook>,
    hook_failed: bool,
    pad: bool,
    held: BTreeSet<u16>,
    presses: BTreeMap<u16, u32>,
    /// Keys that registered twice for one press, a sign of a worn switch.
    bouncing: BTreeSet<u16>,
    released: BTreeMap<u16, Instant>,
    extras: BTreeMap<u16, String>,
    reported: bool,
}

impl Keyboard {
    fn keys(&self) -> impl Iterator<Item = &'static Key> {
        let pad = self.pad;
        MAIN.iter().chain(PAD.iter().filter(move |_| pad)).flat_map(|row| row.iter())
    }

    fn required(&self) -> impl Iterator<Item = &'static Key> {
        self.keys().filter(|k| !k.optional)
    }

    fn missing(&self) -> Vec<&'static str> {
        self.required().filter(|k| !self.presses.contains_key(&k.code)).map(|k| k.label).collect()
    }

    fn handle(&mut self, e: KeyEvent) {
        // Fingers cannot release and press again this quickly.
        const BOUNCE: Duration = Duration::from_millis(25);
        if !e.down {
            self.held.remove(&e.key);
            self.released.insert(e.key, e.at);
            return;
        }
        if !self.held.insert(e.key) {
            return; // Auto-repeat while held.
        }
        if self.released.get(&e.key).is_some_and(|t| e.at.duration_since(*t) < BOUNCE) {
            self.bouncing.insert(e.key);
        }
        *self.presses.entry(e.key).or_default() += 1;
        let on_board = MAIN.iter().chain(&PAD).flat_map(|r| r.iter()).any(|k| k.code == e.key);
        // 0x21D is a ghost Ctrl that some layouts send along with AltGr.
        if !on_board && e.key != 0x21D {
            self.extras.insert(e.key, extra_name(&e));
        }
        // Pressing a number pad key is proof enough that there is one.
        self.pad |= matches!(e.key, 0x47..=0x53 | 0x11C | 0x135 | 0x145);
    }

    fn problems(&self) -> Vec<String> {
        if self.bouncing.is_empty() {
            return Vec::new();
        }
        let names: Vec<_> =
            self.keys().filter(|k| self.bouncing.contains(&k.code)).map(|k| k.label).collect();
        vec![format!("These keys register twice for one press: {}.", names.join(" "))]
    }
}

impl Page for Keyboard {
    fn show(&mut self, ui: &mut Ui, _cx: &mut Cx) {
        ui::title(
            ui,
            "Keyboard",
            "Press every key once. While this page is open, keys like Win and Alt+Tab are held back, so use the mouse to leave.",
        );
        if self.hook_failed {
            ui::notice(ui, Status::Warn, "Windows did not allow reading the keyboard directly.");
        }
        let focused = ui.input(|i| i.focused);
        if let Some(hook) = &self.hook {
            hook.capture(focused);
            for e in hook.take() {
                self.handle(e);
            }
        }
        if !focused {
            small(ui, "Click this window to carry on.");
        }

        let total = self.required().count();
        let missing = self.missing();
        ui.horizontal(|ui| {
            ui::strong(ui, &format!("{} of {total} keys", total - missing.len()));
            ui.add_space(8.0);
            ui::tick(ui, &mut self.pad, "Has a number pad");
            if !self.presses.is_empty() && ui::secondary(ui, "Start over").clicked() {
                let (hook, pad) = (self.hook.take(), self.pad);
                *self = Self { hook, pad, ..Default::default() };
            }
        });
        self.draw(ui);
        small(ui, "Grey keys are optional. Laptops often put them behind Fn, or leave them out.");
        if !self.extras.is_empty() {
            let names: Vec<_> = self.extras.values().cloned().collect();
            small(ui, &format!("Also seen: {}", names.join(", ")));
        }
        for p in self.problems() {
            ui::notice(ui, Status::Warn, &p);
        }
        if (1..=8).contains(&missing.len()) {
            small(ui, &format!("Still to press: {}", missing.join("  ")));
        }
    }

    fn tick(&mut self, cx: &mut Cx) {
        if self.missing().is_empty() && !self.reported {
            self.reported = true;
            let e = self.evidence().unwrap();
            let status = if e.problems.is_empty() { Status::Pass } else { Status::Warn };
            let summary = if e.problems.is_empty() { e.good } else { e.problems.join(" ") };
            cx.results.set(TestId::Keyboard, Outcome { status, summary, details: e.details });
        }
    }

    fn enter(&mut self, ctx: &egui::Context) {
        self.hook = KeyHook::install(ctx.clone());
        self.hook_failed = self.hook.is_none();
    }

    fn leave(&mut self) {
        self.hook = None;
        self.held.clear();
    }

    fn evidence(&self) -> Option<Evidence> {
        let (total, missing) = (self.required().count(), self.missing());
        let pressed = total - missing.len();
        let mut details = vec![("Keys that answered".into(), format!("{pressed} of {total}"))];
        if !missing.is_empty() && pressed > 0 {
            details.push(("Keys not pressed".into(), missing.join(" ")));
        }
        Some(Evidence {
            tried: pressed > 0,
            good: if missing.is_empty() {
                format!("All {total} keys answered.")
            } else {
                format!("The buyer found no fault, with {pressed} of {total} keys pressed.")
            },
            problems: self.problems(),
            details,
        })
    }
}

impl Keyboard {
    fn draw(&self, ui: &mut Ui) {
        const MAIN_UNITS: f32 = 15.0;
        const PAD_GAP: f32 = 0.4;
        let units = MAIN_UNITS + if self.pad { PAD_GAP + 4.0 } else { 0.0 };
        let unit = (ui.available_width() / units).min(56.0);
        let height = unit.min(44.0);
        let size = vec2(unit * units, height * MAIN.len() as f32);
        let (area, _) = ui.allocate_exact_size(size, Sense::hover());
        let draw_row = |row: &[Key], left: f32, index: usize| {
            let mut x = area.left() + left * unit;
            let y = area.top() + index as f32 * height;
            for key in row {
                let rect =
                    Rect::from_min_size(pos2(x, y), vec2(key.width * unit, height)).shrink(2.0);
                x += key.width * unit;
                self.draw_key(ui, rect, key);
            }
        };
        for (i, row) in MAIN.iter().enumerate() {
            draw_row(row, 0.0, i);
        }
        if self.pad {
            for (i, row) in PAD.iter().enumerate() {
                draw_row(row, MAIN_UNITS + PAD_GAP, i);
            }
        }
    }

    fn draw_key(&self, ui: &Ui, rect: Rect, key: &Key) {
        let p = ui::c();
        let pressed = self.presses.contains_key(&key.code);
        let (fill, line, text) = if self.held.contains(&key.code) {
            (p.accent, p.accent, p.on_accent)
        } else if self.bouncing.contains(&key.code) {
            (ui::mix(p.card, p.warn, 0.15), p.warn, p.warn)
        } else if pressed {
            (p.accent_soft, p.accent, p.ink)
        } else if key.optional {
            (p.ground, p.line, p.muted)
        } else {
            (p.control, p.control_line, p.ink)
        };
        ui::cell(ui, rect, fill, line);
        let size = if key.label.chars().count() > 2 { 11.5 } else { 14.0 };
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, key.label, FontId::proportional(size), text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(key: u16, down: bool, at: Instant) -> KeyEvent {
        KeyEvent { key, vk: 0, down, at }
    }

    #[test]
    fn main_rows_fit_the_board_and_codes_are_unique() {
        for row in MAIN {
            let width: f32 = row.iter().map(|k| k.width).sum();
            assert!(width <= 15.01, "{} is {width}", row[0].label);
        }
        let mut codes = BTreeSet::new();
        for key in MAIN.iter().chain(&PAD).flat_map(|r| r.iter()) {
            assert!(codes.insert(key.code), "{} repeats", key.label);
        }
    }

    #[test]
    fn pressing_every_key_completes_the_test() {
        let mut board = Keyboard::default();
        let now = Instant::now();
        for key in MAIN.iter().flat_map(|r| r.iter()).filter(|k| !k.optional) {
            board.handle(event(key.code, true, now));
            board.handle(event(key.code, false, now));
        }
        assert!(board.missing().is_empty());
        assert!(board.problems().is_empty());
        assert!(!board.pad);
    }

    #[test]
    fn a_bouncing_switch_is_caught_but_holding_a_key_is_not() {
        let mut board = Keyboard::default();
        let t = Instant::now();
        board.handle(event(0x1E, true, t));
        board.handle(event(0x1E, true, t + Duration::from_millis(500)));
        assert!(board.problems().is_empty());
        board.handle(event(0x1E, false, t + Duration::from_millis(600)));
        board.handle(event(0x1E, true, t + Duration::from_millis(608)));
        assert!(board.problems()[0].contains('A'));
    }
}
