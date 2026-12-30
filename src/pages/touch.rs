//! Touchpad and touchscreen coverage.

use super::{Cx, Evidence, Page, small};
use crate::model::{Outcome, Status, TestId};
use crate::ui::{self, Coverage};
use eframe::egui::{
    self, Event, Key, MouseWheelUnit, PointerButton, Pos2, Sense, TouchPhase, Ui, vec2,
};
use std::collections::HashMap;
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_MAXIMUMTOUCHES};

pub struct Touchpad {
    coverage: Coverage,
    last: Option<Pos2>,
    left: u32,
    right: u32,
    middle: u32,
    up_down: bool,
    sideways: bool,
    pinch: bool,
    last_left: f64,
    double_fires: u32,
}

impl Default for Touchpad {
    fn default() -> Self {
        Self {
            coverage: Coverage::new(16, 8),
            last: None,
            left: 0,
            right: 0,
            middle: 0,
            up_down: false,
            sideways: false,
            pinch: false,
            last_left: f64::NEG_INFINITY,
            double_fires: 0,
        }
    }
}

impl Page for Touchpad {
    fn show(&mut self, ui: &mut Ui, _cx: &mut Cx) {
        ui::title(
            ui,
            "Touchpad",
            "Colour in the whole box, starting some strokes at each edge of the pad. Then click, right-click and scroll inside it.",
        );
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(16.0, 2.0);
            let mut item = |done: bool, text: String| ui::step(ui, done, &text);
            let covered = self.coverage.fraction();
            item(covered > 0.95, format!("{:.0}% coloured", covered * 100.0));
            item(self.left > 0, format!("Left click {}", self.left));
            item(self.right > 0, format!("Right click {}", self.right));
            item(self.up_down, "Scroll".into());
            item(self.sideways, "Sideways scroll (optional)".into());
            item(self.pinch, "Pinch (optional)".into());
        });
        let size = vec2(ui.available_width(), (ui.available_height() - 12.0).clamp(140.0, 460.0));
        let (area, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
        let time = ui.input(|i| i.time);
        ui.input(|i| {
            for event in &i.events {
                match event {
                    Event::PointerMoved(p) => {
                        self.coverage.mark(area, self.last, *p);
                        self.last = Some(*p);
                    }
                    Event::PointerGone => self.last = None,
                    Event::PointerButton { pos, button, pressed: true, .. } if area.contains(*pos) => {
                        match button {
                            PointerButton::Primary => {
                                self.left += 1;
                                // Faster than a finger can double-click.
                                self.double_fires += (time - self.last_left < 0.04) as u32;
                                self.last_left = time;
                            }
                            PointerButton::Secondary => self.right += 1,
                            PointerButton::Middle => self.middle += 1,
                            _ => {}
                        }
                    }
                    Event::MouseWheel { delta, unit, .. } if response.hovered() => {
                        let least = if *unit == MouseWheelUnit::Point { 1.0 } else { 0.01 };
                        self.up_down |= delta.y.abs() > least;
                        self.sideways |= delta.x.abs() > least;
                    }
                    Event::Zoom(_) => self.pinch = true,
                    _ => {}
                }
            }
        });
        self.coverage.paint(ui, area);
        if self.double_fires > 0 {
            ui::notice(ui, Status::Warn, &self.evidence().unwrap().problems[0]);
        }
    }

    fn leave(&mut self) {
        self.last = None;
    }

    fn scrolls(&self) -> bool {
        false
    }

    fn evidence(&self) -> Option<Evidence> {
        let percent = self.coverage.fraction() * 100.0;
        let mut problems = Vec::new();
        if self.double_fires > 0 {
            problems.push("The left button sometimes clicks twice for one press.".into());
        }
        Some(Evidence {
            tried: self.left > 0 && percent > 50.0,
            good: "Pointer, clicks and scrolling work.".into(),
            problems,
            details: vec![
                ("Area covered".into(), format!("{percent:.0}%")),
                ("Clicks".into(), format!("{} left, {} right", self.left, self.right)),
                ("Scrolling".into(), if self.up_down { "seen" } else { "not seen" }.into()),
            ],
        })
    }
}

// --- Touchscreen ---

/// How many fingers the screen can tell apart, 0 without a touchscreen.
pub fn fingers() -> i32 {
    unsafe { GetSystemMetrics(SM_MAXIMUMTOUCHES) }
}

pub struct Touchscreen {
    coverage: Coverage,
    fingers: HashMap<u64, Pos2>,
    most_fingers: usize,
    open: bool,
    supported: i32,
    judged: bool,
}

impl Default for Touchscreen {
    fn default() -> Self {
        Self {
            coverage: Coverage::new(20, 12),
            fingers: HashMap::new(),
            most_fingers: 0,
            open: false,
            supported: fingers(),
            judged: false,
        }
    }
}

impl Page for Touchscreen {
    fn show(&mut self, ui: &mut Ui, _cx: &mut Cx) {
        ui::title(
            ui,
            "Touchscreen",
            "Opens a full-screen grid. Colour in every square with a finger, then touch with several fingers at once.",
        );
        if self.supported == 0 {
            ui::panel(ui, |ui| {
                ui::label(ui, "Windows sees no touchscreen on this computer.");
                small(ui, "If the advert promised one, it is broken or has no driver. Mark it as a problem.");
            });
            return;
        }
        small(ui, &format!("This screen reports up to {} fingers.", self.supported));
        let covered = self.coverage.fraction();
        if covered > 0.0 {
            small(ui, &format!("{:.0}% coloured, up to {} fingers at once.", covered * 100.0, self.most_fingers));
        }
        if ui::primary(ui, "Open the grid").clicked() {
            self.coverage = Coverage::new(20, 12);
            self.open = true;
        }
    }

    fn tick(&mut self, cx: &mut Cx) {
        if self.supported == 0 && !self.judged {
            self.judged = true;
            if cx.results.status(TestId::Touchscreen).is_none() {
                let outcome = Outcome::new(Status::Skipped, "This computer has no touchscreen.");
                cx.results.set(TestId::Touchscreen, outcome);
            }
        }
    }

    fn fullscreen(&self) -> bool {
        self.open
    }

    fn show_fullscreen(&mut self, ui: &mut Ui) {
        let area = ui.max_rect();
        ui.painter().rect_filled(area, 0.0, ui::c().ground);
        ui.input(|i| {
            for event in &i.events {
                // Only real touches count. The mouse would hide a dead strip.
                let Event::Touch { id, phase, pos, .. } = event else { continue };
                match phase {
                    TouchPhase::Start | TouchPhase::Move => {
                        self.coverage.mark(area, self.fingers.get(&id.0).copied(), *pos);
                        self.fingers.insert(id.0, *pos);
                        self.most_fingers = self.most_fingers.max(self.fingers.len());
                    }
                    TouchPhase::End | TouchPhase::Cancel => {
                        self.fingers.remove(&id.0);
                    }
                }
            }
        });
        self.coverage.paint(ui, area);
        for p in self.fingers.values() {
            ui.painter().circle_stroke(*p, 34.0, egui::Stroke::new(3.0, ui::c().accent));
        }
        let covered = self.coverage.fraction();
        let text = format!("{:.0}% coloured. Press Esc or the mouse button to finish.", covered * 100.0);
        ui::floating_hint(ui, area.center(), &text, 1.0);
        let stop = ui.input(|i| {
            let touching = i.any_touches() || !self.fingers.is_empty();
            i.key_pressed(Key::Escape) || (!touching && i.pointer.secondary_clicked())
        });
        if stop || covered >= 1.0 {
            self.open = false;
            self.fingers.clear();
        }
    }

    fn evidence(&self) -> Option<Evidence> {
        let covered = self.coverage.fraction() * 100.0;
        Some(Evidence {
            tried: covered > 0.0,
            good: format!("Touch works, with {covered:.0}% of the screen tried."),
            problems: Vec::new(),
            details: vec![
                ("Area covered".into(), format!("{covered:.0}%")),
                ("Most fingers at once".into(), self.most_fingers.to_string()),
            ],
        })
    }
}
