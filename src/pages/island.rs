//! The page of the Island: what it looks like, turning it on, and how it behaves.

use crate::fluent::{self, Words};
use crate::icons::Icon;
use crate::island::{self, Settings};
use crate::job::Later;
use crate::ui;
use eframe::egui::{self, Color32, Rect, Sense, TextureHandle, TextureOptions, Ui, Vec2, pos2, vec2};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Page {
    now: Later<Option<Settings>>,
    looked: Option<Instant>,
    /// Pictures of the open Island and of the pill, and the language they are in.
    pictures: Option<(crate::prefs::Language, [(TextureHandle, Vec2); 2], TextureHandle)>,
}

impl Page {
    pub fn enter(&mut self) {
        self.looked = None;
    }

    pub fn is_on(&mut self) -> bool {
        self.now.get().as_ref().is_some_and(|s| s.on)
    }

    pub fn refresh(&mut self, ctx: &egui::Context, after: Duration) {
        if self.looked.is_none_or(|t| t.elapsed() > after) {
            self.looked = Some(Instant::now());
            self.now.look(ctx, || Some(Settings::load()));
        }
    }

    /// Does something that takes a moment, then looks at what came of it.
    fn change(&mut self, ctx: &egui::Context, what: impl FnOnce() + Send + 'static) {
        self.looked = Some(Instant::now());
        self.now.look(ctx, || {
            what();
            Some(Settings::load())
        });
    }

    /// `tour`: how it is to look for the picture tour, off or on.
    pub fn show(&mut self, ui: &mut Ui, tour: Option<usize>) {
        let ctx = ui.ctx().clone();
        self.refresh(&ctx, Duration::from_secs(5));
        let now = match tour {
            Some(at) => Some(Settings { on: at > 0, ..Settings::default() }),
            None => *self.now.get(),
        };
        ui::title_with(ui, Some(Icon::AppIsland), "Island", "A small live bar on your screen. It grows when something happens.");
        self.preview(ui);
        let Some(now) = now else { return };
        if now.on { self.on(ui, &ctx, now) } else { self.off(ui, &ctx) }
        self.things_to_try(ui);
    }

    /// The Island as it looks, on a ground like a wallpaper.
    fn preview(&mut self, ui: &mut Ui) {
        let language = crate::i18n::chosen();
        let scale = ui.ctx().pixels_per_point();
        if self.pictures.as_ref().is_none_or(|(l, ..)| *l != language) {
            let load = |name: &str| {
                // A little smaller than it is, so that the buttons below stay in view.
                let image = island::picture(name, scale * 0.8);
                let size = image.resolution();
                (ui.ctx().load_texture(name, image, TextureOptions::LINEAR), vec2(size[0] as f32, size[1] as f32) / scale)
            };
            let wall = ui.ctx().load_texture("island wall", wall(), TextureOptions::LINEAR);
            self.pictures = Some((language, [load("open-song"), load("song-loads")], wall));
        }
        let Some((_, [open, pill], wall)) = &self.pictures else { return };
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), open.1.y + 6.0), Sense::hover());
        ui.painter().rect_filled(rect, fluent::ROUND, Color32::from_rgb(0x3F, 0x6F, 0xB4));
        let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        ui.painter().add(egui::epaint::RectShape::filled(rect, fluent::ROUND, Color32::WHITE).with_texture(wall.id(), whole));
        // Side by side where there is room, or else the open one alone.
        let both = rect.width() > open.1.x + pill.1.x + 40.0;
        let between = if both { (rect.width() - open.1.x - pill.1.x) / 3.0 } else { 0.0 };
        let place = |picture: &(TextureHandle, Vec2), start: f32| {
            let at = Rect::from_min_size(pos2(ui::part(rect, start, picture.1.x).left().round(), rect.top()), picture.1);
            ui.painter().with_clip_rect(rect).image(picture.0.id(), at, whole, Color32::WHITE);
        };
        if both {
            place(pill, between);
            place(open, 2.0 * between + pill.1.x);
        } else {
            place(open, (rect.width() - open.1.x) / 2.0);
        }
    }

    fn off(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        ui::panel(ui, |ui| {
            ui::text(ui, "Before you turn it on", 16.0, true, ui::c().ink);
            ui::step(ui, true, "It shows the song that plays in any program, your downloads, a timer and the battery.");
            ui::step(ui, true, "It steps aside for windows that reach the top of the screen, and hides behind games and films.");
            ui::step(ui, true, "It hardly uses the processor, and nothing it shows leaves this computer.");
            ui.add_space(4.0);
            if ui::primary(ui, "Turn on").clicked() {
                self.change(ctx, || island::turn(true));
            }
        });
    }

    fn on(&mut self, ui: &mut Ui, ctx: &egui::Context, now: Settings) {
        ui.spacing_mut().item_spacing.y = 4.0;
        ui::setting(ui, Some(Icon::AppIsland), "The Island is on", "It starts with Windows and stays where you put it.", 130.0, |ui| {
            if ui::secondary(ui, "Turn off").clicked() {
                self.change(ctx, || island::turn(false));
            }
        });
        ui::setting(ui, Some(Icon::Touchpad), "It opens when it is", "A click always opens it.", 250.0, |ui| {
            let mut at = now.by_click as usize;
            if ui::choice(ui, &["Pointed at", "Clicked"], &mut at) {
                self.change(ctx, move || Settings { by_click: at == 1, ..Settings::load() }.keep());
            }
        });
        ui::setting(ui, Some(Icon::Screen), "Over a window at its edge", "As a thin line it leaves the title and the tabs of the window free.", 250.0, |ui| {
            let mut at = now.above as usize;
            if ui::choice(ui, &["Thin line", "In full"], &mut at) {
                self.change(ctx, move || Settings { above: at == 1, ..Settings::load() }.keep());
            }
        });
        ui::setting(ui, Some(Icon::Touchpad), "Its place", "Pull it anywhere on your screens. It stays there.", 200.0, |ui| {
            if (now.aside, now.down, now.screen) != (0, 0, 0) && ui::secondary(ui, "Back to the top").clicked() {
                self.change(ctx, || Settings { aside: 0, down: 0, screen: 0, ..Settings::load() }.keep());
            }
        });
        ui.spacing_mut().item_spacing.y = 8.0;
    }

    fn things_to_try(&self, ui: &mut Ui) {
        ui::section(ui, "Things to try");
        ui::panel(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            for (symbol, what, then) in [
                ('\u{E8B0}', "Point at it", "It opens, with the buttons of the song, your downloads, a timer and the search"),
                ('\u{E759}', "Pull it anywhere", "It goes to any place on any of your screens, and stays where you let it go"),
                ('\u{E71B}', "Drag a link onto it", "It is played or downloaded"),
                ('\u{F12B}', "Drag files onto it", "They wait there until you drag them out again, into any folder or program"),
                ('\u{E995}', "Turn the mouse wheel over it", "The volume changes"),
            ] {
                let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::hover());
                let p = ui::c();
                let badge = ui::part(row, 0.0, 34.0).shrink2(vec2(0.0, 4.0));
                ui.painter().rect_filled(badge, 9.0, p.accent.gamma_multiply(0.14));
                ui::glyph(ui, badge.center(), symbol, 16.0, p.accent);
                let text = ui::part(row, 48.0, row.width() - 48.0);
                fluent::line(ui, text.with_min_y(row.top() + 2.0), &Words::ours(what), 14.0, true, p.ink);
                fluent::line(ui, text.with_min_y(row.top() + 22.0), &Words::ours(then), 12.5, false, p.muted);
            }
        });
    }
}

/// Colours that run into each other, like a wallpaper of Windows.
fn wall() -> egui::ColorImage {
    let side = 64;
    let one = |i: usize| {
        let (x, y) = ((i % side) as f32 / side as f32, (i / side) as f32 / side as f32);
        let low = ui::mix(Color32::from_rgb(0x2F, 0x5F, 0xAE), Color32::from_rgb(0xE8, 0xA0, 0xA8), (x * 0.45 + y * 0.6).min(1.0));
        let far = ((x - 0.85).powi(2) + (y - 0.1).powi(2)).sqrt();
        ui::mix(low, Color32::from_rgb(0x7A, 0x5C, 0xC8), (1.0 - far * 1.6).clamp(0.0, 0.7))
    };
    egui::ColorImage::new([side, side], (0..side * side).map(one).collect())
}
