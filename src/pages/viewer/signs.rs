//! The letters of a font: a text of one's own in several sizes, and below it all signs. The process that reads the font
//! draws them, and only those in view are asked for.

use crate::fluent::{self, Words};
use crate::i18n::{self, rtl, tr};
use crate::prefs::Language;
use crate::ui;
use crate::viewer::font::{Drawn, Letters};
use crate::viewer::office::About;
use crate::viewer::reader::Want;
use eframe::egui::emath::GuiRounding;
use eframe::egui::{self, Color32, ColorImage, Margin, Rect, Sense, TextEdit, TextureHandle, TextureOptions, Ui, pos2, vec2};
use std::collections::HashMap;

const SIZES: [u32; 7] = [12, 16, 24, 36, 48, 64, 96];
/// So many rows are asked for at once.
const ROWS: u32 = 6;
/// The side of the field of one sign, with letters of one point.
const FIELD: f32 = 4.4;

struct Seen {
    texture: TextureHandle,
    drawn: Drawn,
    last: u64,
}

#[derive(Default)]
pub struct Signs {
    /// What the user wrote. Nothing before that.
    pub typed: Option<String>,
    came: Vec<(Want, Option<Drawn>)>,
    seen: HashMap<Want, Option<Seen>>,
    asked: Vec<Want>,
    frame: u64,
    /// So far it is to be moved with the next picture, or to one of its ends.
    pub roll: f32,
    pub to: Option<bool>,
    pub high: f32,
    #[cfg(test)]
    pub fields: Vec<(u32, Rect)>,
}

#[derive(Default)]
pub struct Done {
    pub wants: Vec<Want>,
    /// One was clicked.
    pub copy: Option<char>,
}

/// What is written when the user has not written anything.
pub fn sample(letters: &Letters) -> String {
    const FARSI: &str = "بر اثر چنین تلقین و شستشوی مغزی، سطح و پایهٔ ذوق و فضل او تنزل یافت ۰۱۲۳۴۵۶۷۸۹";
    const ARABIC: &str = "نص حكيم له سر قاطع وذو شأن عظيم مكتوب على ثوب أخضر";
    const LATIN: &str = "The quick brown fox jumps over the lazy dog 0123456789";
    match letters.knows {
        [_, _, true] if i18n::chosen() == Language::Arabic => ARABIC.into(),
        [latin, true, _] if rtl() || !latin => FARSI.into(),
        [false, _, true] => ARABIC.into(),
        [true, ..] => LATIN.into(),
        _ => letters.some.clone(),
    }
}

impl Signs {
    pub fn arrive(&mut self, want: Want, drawn: Option<Drawn>) {
        self.came.push((want, drawn));
    }

    /// Nothing is on its way.
    #[cfg(test)]
    pub fn is_ready(&self) -> bool {
        !self.seen.is_empty() && self.came.is_empty() && self.asked.iter().all(|a| self.seen.contains_key(a))
    }

    fn picture(&mut self, want: Want, wants: &mut Vec<Want>) -> Option<&Seen> {
        let frame = self.frame;
        if !self.seen.contains_key(&want) {
            wants.push(want);
            return None;
        }
        let seen = self.seen.get_mut(&want)?.as_mut()?;
        seen.last = frame;
        Some(seen)
    }

    pub fn show(&mut self, ui: &mut Ui, rect: Rect, id: egui::Id, about: &About, size: f32) -> Done {
        let p = ui::c();
        let Some(letters) = &about.letters else { return Done::default() };
        let mut done = Done::default();
        self.frame += 1;
        for (want, drawn) in std::mem::take(&mut self.came) {
            let fits = |d: &Drawn| d.size[0] > 0 && d.size[1] > 0 && d.points.chars().count() == (d.size[0] * d.size[1]) as usize && d.size.iter().all(|s| *s <= 8192);
            let seen = drawn.filter(fits).map(|drawn| {
                let points: Vec<Color32> = drawn.points.chars().map(|c| Color32::from_white_alpha(c as u8)).collect();
                let image = ColorImage::new([drawn.size[0] as usize, drawn.size[1] as usize], points);
                Seen { texture: ui.ctx().load_texture("signs", image, TextureOptions::LINEAR), drawn: Drawn { points: String::new(), ..drawn }, last: self.frame }
            });
            self.seen.insert(want, seen);
        }
        let points = ui.ctx().pixels_per_point();
        let edge = 26.0f32.min(rect.width() * 0.05);
        let column = (rect.width() - 2.0 * edge - 8.0).clamp(80.0, 1100.0).round();
        let mut place = ui.new_child(egui::UiBuilder::new().id_salt(id).max_rect(Rect::from_center_size(rect.center(), vec2(rect.width(), rect.height())).with_max_x(rect.right() - 2.0)));
        place.set_clip_rect(rect.intersect(ui.clip_rect()));
        #[cfg(test)]
        self.fields.clear();
        self.high = rect.height();
        let mut area = egui::ScrollArea::vertical().id_salt(id.with("all")).auto_shrink(false);
        match self.to.take() {
            Some(false) => area = area.vertical_scroll_offset(0.0),
            Some(true) => area = area.vertical_scroll_offset(1e9),
            None => {}
        }
        let roll = std::mem::take(&mut self.roll);
        area.show(&mut place, |ui| {
            if roll != 0.0 {
                ui.scroll_with_delta(vec2(0.0, -roll));
            }
            let left = rect.left() + ((rect.width() - column) / 2.0).round();
            let row = |ui: &mut Ui, high: f32| {
                let (field, response) = ui.allocate_exact_size(vec2(ui.available_width(), high), Sense::hover());
                (Rect::from_min_size(pos2(left, field.top()), vec2(column, high)), response)
            };
            ui.spacing_mut().item_spacing.y = 0.0;
            row(ui, size * 1.2);
            let (at, _) = row(ui, size * 2.0);
            fluent::line(ui, at, &Words::Name(i18n::own_way(&about.title)), size * 1.45, true, p.ink);
            let (at, _) = row(ui, size * 1.7);
            let count = i18n::numerals(&letters.signs.to_string());
            let mut facts = vec![letters.style.clone(), tr(&format!("{count} signs")), tr(&about.format)];
            facts.retain(|f| !f.is_empty());
            // Each piece is written in a direction of its own.
            let mut room = at;
            for (n, fact) in facts.into_iter().enumerate() {
                for piece in (n > 0).then(|| "·".to_owned()).into_iter().chain([fact]) {
                    let used = fluent::line(ui, room, &Words::Name(piece), size * 0.92, false, p.muted).width() + 6.0;
                    room = ui::part(room, used, room.width() - used);
                }
            }
            row(ui, size * 0.6);

            let (at, _) = row(ui, size * 2.6);
            let mut typed = self.typed.clone().unwrap_or_default();
            let usual = sample(letters);
            let near = if rtl() { egui::Align::Max } else { egui::Align::Min };
            fluent::within(ui, at, egui::Layout::top_down(near), |ui| {
                let field = TextEdit::singleline(&mut typed).id(id.with("own")).hint_text(tr("Write a text of your own")).align(if rtl() { egui::Align2::RIGHT_CENTER } else { egui::Align2::LEFT_CENTER }).font(ui::font(size, false)).margin(Margin::symmetric(10, 8)).desired_width(column - 2.0);
                let field = ui.add(field);
                if field.changed() {
                    self.typed = Some(typed.clone()).filter(|t| !t.is_empty());
                }
            });
            row(ui, size * 0.6);
            let text = self.typed.clone().unwrap_or(usual);
            let wide = (column * points).round() as u32;
            for each in SIZES {
                // The number stands above the line, on its side.
                let (at, _) = row(ui, size * 1.3);
                fluent::line(ui, at.with_min_y(at.bottom() - size * 1.05), &Words::Name(i18n::numerals(&each.to_string())), size * 0.74, false, p.muted);
                let own = each as f32 * size / 14.0;
                let want = Want::Set { text: text.clone(), size: (own * points).round() as u32, wide };
                let known = self.seen.get(&want).and_then(Option::as_ref).map(|s| s.drawn.size[1] as f32 / points);
                let (at, response) = row(ui, known.unwrap_or((own * 1.35).ceil()));
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &text));
                if ui.is_rect_visible(at)
                    && let Some(seen) = self.picture(want, &mut done.wants)
                {
                    let size = seen.texture.resolution_vec2() / points;
                    let at = Rect::from_min_size(at.min.round_to_pixels(points), size);
                    ui.painter().image(seen.texture.id(), at, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), p.ink);
                }
            }

            row(ui, size * 1.6);
            let (at, _) = row(ui, size * 2.0);
            fluent::line(ui, at, &Words::ours("All signs"), size * 1.2, true, p.ink);
            let columns = ((column / (size * FIELD)) as u32).clamp(1, 60);
            let field = (column / columns as f32 * points).floor().max(8.0) as u32;
            let side = field as f32 / points;
            let rows = letters.signs.div_ceil(columns);
            let (all, _) = row(ui, rows as f32 * side);
            let response = ui.interact(all, id.with("signs"), Sense::click());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, tr("All signs")));
            let clip = ui.clip_rect();
            let first = ((clip.top() - all.top()) / side).floor().max(0.0) as u32 / ROWS;
            let last = (((clip.bottom() - all.top()) / side).ceil().max(0.0) as u32).min(rows).div_ceil(ROWS);
            let pointer = response.hover_pos();
            for part in first..last {
                let want = Want::Signs { from: part * ROWS * columns, count: ROWS * columns, columns, field };
                let top = all.top() + (part * ROWS) as f32 * side;
                let Some(seen) = self.picture(want, &mut done.wants) else { continue };
                let (texture, codes) = (seen.texture.clone(), seen.drawn.codes.clone());
                let at = Rect::from_min_size(pos2(all.left(), top).round_to_pixels(points), texture.resolution_vec2() / points);
                for (n, code) in codes.iter().enumerate() {
                    let one = Rect::from_min_size(at.min + vec2((n as u32 % columns) as f32, (n as u32 / columns) as f32) * side, egui::Vec2::splat(side));
                    #[cfg(test)]
                    self.fields.push((*code, one));
                    let over = pointer.is_some_and(|p| one.contains(p));
                    ui.painter().rect_stroke(one, 0.0, egui::Stroke::new(1.0, p.line.gamma_multiply(0.6)), egui::StrokeKind::Middle);
                    if over {
                        ui.painter().rect_filled(one.shrink(1.0), 4.0, ui::mix(p.card, p.accent, 0.16));
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        let sign = char::from_u32(*code);
                        ui::tip(response.clone(), &format!("U+{code:04X}"));
                        if response.clicked() {
                            done.copy = sign;
                        }
                    }
                }
                ui.painter().image(texture.id(), at, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), p.ink);
            }
            row(ui, size * 2.0);
        });
        // Those that were not seen for long go, and so do lines of a text that was written on.
        const KEPT: usize = 60;
        if self.seen.len() > KEPT {
            let frame = self.frame;
            self.seen.retain(|_, s| s.as_ref().is_some_and(|s| s.last + 30 > frame));
        }
        self.asked.clone_from(&done.wants);
        done
    }
}
