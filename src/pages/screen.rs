//! Full-screen colours and patterns for finding panel faults by eye.

use super::{Cx, Evidence, Faults, Page, small};
use crate::device::brightness;
use crate::job::Job;
use crate::model::{Status, TestId};
use crate::probe::Probe;
use crate::ui;
use eframe::egui::{
    Align2, Color32, FontId, Key, Mesh, PointerButton, Rect, Sense, Stroke, Ui, pos2, vec2,
};

const FAULTS: [&str; 5] = [
    "Dots that stay dark, white or coloured",
    "Bright patches at the edges of the black screen",
    "Lines, or flicker",
    "Yellow stains, or shadows of old images",
    "Cracks or pressure marks",
];

#[derive(Clone, Copy)]
enum Pattern {
    Solid(Color32),
    Gradient,
    Grid,
    Text,
}

const STEPS: [(Pattern, &str); 9] = [
    (Pattern::Solid(Color32::BLACK), "Black: look for bright dots, and light leaking in at the edges. Space for the next one, Esc to stop"),
    (Pattern::Solid(Color32::WHITE), "White: look for dark dots, stains and dim corners"),
    (Pattern::Solid(Color32::from_rgb(255, 0, 0)), "Red: look for dots of another colour"),
    (Pattern::Solid(Color32::from_rgb(0, 255, 0)), "Green: look for dots of another colour"),
    (Pattern::Solid(Color32::from_rgb(0, 0, 255)), "Blue: look for dots of another colour"),
    (Pattern::Solid(Color32::from_rgb(128, 128, 128)), "Grey: look for burnt-in shapes and blotches"),
    (Pattern::Gradient, "Gradients: each should be smooth, without steps or tint"),
    (Pattern::Grid, "Grid: lines should be straight, sharp and complete to every edge"),
    (Pattern::Text, "Text: should be sharp in the middle and in all corners"),
];

#[derive(Default)]
pub struct Screen {
    step: Option<usize>,
    /// When this step first appeared, so that the time Windows takes to go full screen does not eat the hint.
    shown_at: Option<f64>,
    finished: bool,
    faults: Faults,
    brightness: Option<Option<u8>>,
    sweep: Option<Job<u8, Result<(), String>>>,
    sweep_error: Option<String>,
}

impl Page for Screen {
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx) {
        ui::title(
            ui,
            "Screen",
            "Fills the screen with nine colours and patterns. Wipe the screen first, so that dust does not look like a dead pixel.",
        );
        if let Some(Probe::Specs(s)) = cx.probes.get(&TestId::Specs) {
            let built_in = s.panels.iter().find(|p| p.built_in);
            if let (Some(p), Some(m)) = (built_in, s.modes.first()) {
                let text = format!("{} {:.1}\", {} × {} at {} Hz, made in {}", p.name, p.inches, m.width, m.height, m.hertz, p.year);
                small(ui, &text);
            }
        }
        ui.horizontal(|ui| {
            let label = if self.finished { "Show the colours again" } else { "Start the colours" };
            let button = if self.finished { ui::secondary(ui, label) } else { ui::primary(ui, label) };
            if button.clicked() {
                self.step = Some(0);
                self.shown_at = None;
            }
            let level = *self.brightness.get_or_insert_with(brightness::current);
            if level.is_some() {
                match &self.sweep {
                    None => {
                        if ui::secondary(ui, "Sweep the brightness").clicked() {
                            self.sweep = Some(brightness::sweep());
                            self.sweep_error = None;
                        }
                    }
                    Some(job) => {
                        ui::label(ui, &format!("Brightness {}%", job.live()));
                        ui.ctx().request_repaint();
                    }
                }
            }
        });
        if let Some(Ok(result)) = self.sweep.as_ref().and_then(Job::poll) {
            self.sweep = None;
            self.sweep_error = result.err();
        }
        if let Some(e) = &self.sweep_error {
            ui::notice(ui, Status::Warn, e);
        }
        small(ui, "Click or press Space for the next one, the left arrow to go back, Esc to stop.");
        ui::section(ui, "Tick what you saw");
        self.faults.show(ui, &FAULTS);
    }

    fn start(&mut self) {
        self.step = Some(0);
    }

    fn fullscreen(&self) -> bool {
        self.step.is_some()
    }

    fn show_fullscreen(&mut self, ui: &mut Ui) {
        let Some(step) = self.step else { return };
        let rect = ui.max_rect();
        let response = ui.allocate_rect(rect, Sense::click());
        let (pattern, hint) = STEPS[step];
        paint(ui, rect, pattern);

        // The hint fades quickly, so that it does not hide a faulty pixel.
        let now = ui.input(|i| i.time);
        let age = now - *self.shown_at.get_or_insert(now);
        let stay = if step == 0 { 5.0 } else { 3.0 };
        if age < stay {
            let fade = (stay - age).min(1.0) as f32;
            ui::floating_hint(ui, pos2(rect.center().x, rect.bottom() - 70.0), hint, fade);
            ui.ctx().request_repaint();
        }

        let (forward, back, stop) = ui.input(|i| {
            (
                i.key_pressed(Key::Space) || i.key_pressed(Key::ArrowRight) || i.key_pressed(Key::Enter),
                i.key_pressed(Key::ArrowLeft),
                i.key_pressed(Key::Escape),
            )
        });
        let next = if stop {
            None
        } else if forward || response.clicked_by(PointerButton::Primary) {
            self.finished |= step + 1 == STEPS.len();
            (step + 1 < STEPS.len()).then_some(step + 1)
        } else if back {
            Some(step.saturating_sub(1))
        } else {
            return;
        };
        self.step = next;
        self.shown_at = None;
    }

    fn evidence(&self) -> Option<Evidence> {
        Some(Evidence {
            tried: self.finished,
            good: if self.finished {
                "No faults seen on nine full-screen patterns.".into()
            } else {
                "The buyer saw no faults. The full-screen patterns were not all shown.".into()
            },
            problems: self.faults.ticked(&FAULTS),
            details: Vec::new(),
        })
    }
}

fn paint(ui: &Ui, rect: Rect, pattern: Pattern) {
    let p = ui.painter();
    match pattern {
        Pattern::Solid(c) => {
            p.rect_filled(rect, 0.0, c);
        }
        Pattern::Gradient => {
            let ends = [
                Color32::WHITE,
                Color32::from_rgb(255, 0, 0),
                Color32::from_rgb(0, 255, 0),
                Color32::from_rgb(0, 0, 255),
            ];
            let height = rect.height() / ends.len() as f32;
            for (i, end) in ends.into_iter().enumerate() {
                let top = rect.top() + height * i as f32;
                let band = Rect::from_min_size(pos2(rect.left(), top), vec2(rect.width(), height));
                let mut mesh = Mesh::default();
                mesh.colored_vertex(band.left_top(), Color32::BLACK);
                mesh.colored_vertex(band.right_top(), end);
                mesh.colored_vertex(band.right_bottom(), end);
                mesh.colored_vertex(band.left_bottom(), Color32::BLACK);
                mesh.add_triangle(0, 1, 2);
                mesh.add_triangle(0, 2, 3);
                p.add(mesh);
            }
        }
        Pattern::Grid => {
            p.rect_filled(rect, 0.0, Color32::BLACK);
            let pixel = 1.0 / ui.ctx().pixels_per_point();
            let line = Stroke::new(pixel, Color32::WHITE);
            let count = 32;
            for i in 0..=count {
                let t = i as f32 / count as f32;
                // Inset by half a pixel, so the outermost lines land on the last visible ones.
                let x = rect.left() + pixel / 2.0 + t * (rect.width() - pixel);
                let y = rect.top() + pixel / 2.0 + t * (rect.height() - pixel);
                p.vline(x, rect.y_range(), line);
                p.hline(rect.x_range(), y, line);
            }
        }
        Pattern::Text => {
            p.rect_filled(rect, 0.0, Color32::WHITE);
            let sample = "The quick brown fox jumps over the lazy dog 0123456789";
            for (anchor, at) in [
                (Align2::LEFT_TOP, rect.left_top() + vec2(24.0, 24.0)),
                (Align2::RIGHT_TOP, rect.right_top() + vec2(-24.0, 24.0)),
                (Align2::CENTER_CENTER, rect.center()),
                (Align2::LEFT_BOTTOM, rect.left_bottom() + vec2(24.0, -24.0)),
                (Align2::RIGHT_BOTTOM, rect.right_bottom() + vec2(-24.0, -24.0)),
            ] {
                for (line, size) in [10.0, 13.0, 16.0].into_iter().enumerate() {
                    let down = if anchor.y() == eframe::egui::Align::Max { -1.0 } else { 1.0 };
                    let offset = vec2(0.0, down * line as f32 * 24.0);
                    p.text(at + offset, anchor, sample, FontId::proportional(size), Color32::BLACK);
                }
            }
        }
    }
}
