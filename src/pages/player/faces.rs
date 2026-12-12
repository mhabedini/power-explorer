//! The faces of the people of a room beside the film: small tiles at the bottom end of the picture, a grid at its side,
//! or one of them large, with the film as a tile. The talk itself is in `src/together/call/`.

use super::together::face;
use super::*;
use crate::fluent::{self, Words, within};
use crate::i18n::{tr, whole};
use crate::together::call::Call;
use crate::together::room::Person;
use crate::ui;
use eframe::egui::{Color32, CursorIcon, Rect, Sense, Stroke, StrokeKind, TextureHandle, Ui, Vec2, pos2, vec2};

const MIC: char = '\u{E720}';
const CAMERA: char = '\u{E714}';
const GRID: char = '\u{F0E2}';
const TILES: char = '\u{E7C4}';
const EYE: char = '\u{E7B3}';
const LARGE: char = '\u{E740}';
const GAP: f32 = 8.0;
const ROUND: f32 = 8.0;
/// The bar with the buttons of the talk.
const BAR: f32 = 40.0;

/// Everything about the faces in this player.
#[derive(Default)]
pub struct Faces {
    pub call: Option<Call>,
    grid: bool,
    /// Who is large. The film is a tile then.
    large: Option<String>,
    textures: HashMap<String, (u64, TextureHandle)>,
}

impl Faces {
    /// Tiles at first, then a grid, and then somebody large.
    pub fn for_tour(&mut self, step: usize) {
        (self.grid, self.large) = (step >= 5, (step == 6).then(|| "00000000000000a1".to_owned()));
    }
}

/// Where the film and the faces go.
#[derive(Debug, PartialEq)]
struct Places {
    film: Rect,
    /// Behind the tiles, for the one who is large.
    large: Option<Rect>,
    tiles: Vec<Rect>,
}

/// Tiles in rows from the bottom end upwards, not below `bottom`.
fn in_rows(screen: Rect, bottom: f32, count: usize) -> Vec<Rect> {
    let width = (screen.width() * 0.16).clamp(112.0, 208.0);
    let size = vec2(width, (width * 9.0 / 16.0).round());
    let room = screen.shrink2(vec2(16.0, 0.0));
    let columns = (((room.width() + GAP) / (width + GAP)) as usize).max(1);
    let tile = |i: usize| {
        let (column, row) = ((i % columns) as f32, (i / columns) as f32);
        let at = ui::part(room, room.width() - (column + 1.0) * width - column * GAP, width);
        Rect::from_min_size(pos2(at.left(), bottom - (row + 1.0) * size.y - row * GAP), size)
    };
    // The first one stands first when read, and the last one at the end.
    let first_row = count.min(columns);
    (0..count).map(|i| if i < first_row { tile(first_row - 1 - i) } else { tile(i) }).collect()
}

/// As large as `count` tiles can be in this room, in its middle.
fn in_grid(room: Rect, count: usize) -> Vec<Rect> {
    let width = |columns: usize| {
        let rows = count.div_ceil(columns) as f32;
        let across = (room.width() - (columns as f32 - 1.0) * GAP) / columns as f32;
        across.min((room.height() - (rows - 1.0) * GAP) / rows * 16.0 / 9.0)
    };
    let columns = (1..=count.max(1)).max_by(|a, b| width(*a).total_cmp(&width(*b)).then(b.cmp(a))).unwrap_or(1);
    let size = vec2(width(columns), width(columns) * 9.0 / 16.0);
    let rows = count.div_ceil(columns) as f32;
    let top = room.center().y - (rows * size.y + (rows - 1.0) * GAP) / 2.0;
    let tile = |i: usize| {
        let (row, column) = (i / columns, (i % columns) as f32);
        // A last row that is not full stands in the middle.
        let here = if row == count / columns { count % columns } else { columns } as f32;
        let left = (room.width() - (here * size.x + (here - 1.0) * GAP)) / 2.0;
        let at = ui::part(room, left + column * (size.x + GAP), size.x);
        Rect::from_min_size(pos2(at.left(), top + row as f32 * (size.y + GAP)), size)
    };
    (0..count).map(tile).collect()
}

/// `large` tells that one of the `count` faces is large. The first tile is the film then.
fn places(screen: Rect, bottom: f32, count: usize, grid: bool, large: bool) -> Places {
    if large {
        return Places { film: in_rows(screen, bottom, count)[0], large: Some(screen), tiles: in_rows(screen, bottom, count)[1..].to_vec() };
    }
    if grid && count > 0 && screen.width() >= 560.0 {
        let side = ui::part(screen, screen.width() * 0.66, screen.width() * 0.34);
        let film = ui::part(screen, 0.0, screen.width() * 0.66);
        let room = Rect::from_min_max(pos2(side.left() + 12.0, screen.top() + 56.0), pos2(side.right() - 12.0, screen.bottom() - 104.0 - BAR));
        return Places { film, large: None, tiles: in_grid(room, count) };
    }
    Places { film: screen, large: None, tiles: in_rows(screen, bottom, count) }
}

/// The part of a picture that fills a place of this shape.
fn cut(picture: [usize; 2], to: Vec2, mirrored: bool) -> Rect {
    let (own, wanted) = (picture[0] as f32 / picture[1] as f32, to.x / to.y);
    let share = if own > wanted { vec2(wanted / own, 1.0) } else { vec2(1.0, own / wanted) };
    let part = Rect::from_center_size(pos2(0.5, 0.5), share);
    if mirrored { Rect::from_min_max(pos2(part.right(), part.top()), pos2(part.left(), part.bottom())) } else { part }
}

/// A round button on a dark ground. What is off is struck through, so that not only a colour tells it.
fn round(ui: &mut Ui, symbol: char, on: bool, hint: &str) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::click());
    let lit = if response.is_pointer_button_down_on() { 18 } else if response.hovered() { 34 } else { 0 };
    ui.painter().circle_filled(rect.center(), 18.0, Color32::from_white_alpha(lit));
    let ink = if on { Color32::WHITE } else { Color32::from_gray(190) };
    ui::glyph(ui, rect.center(), symbol, 16.0, ink);
    if !on {
        let (a, b) = (rect.center() - Vec2::splat(9.0), rect.center() + Vec2::splat(9.0));
        ui.painter().line_segment([a, b], Stroke::new(5.0, Color32::from_gray(28)));
        ui.painter().line_segment([a, b], Stroke::new(1.6, ink));
    }
    if response.has_focus() {
        ui::focus_ring(ui, rect);
    }
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, tr(hint)));
    ui::tip(response, hint).clicked()
}

/// What a press on a tile asks for.
enum Asked {
    Large(Option<String>),
    Mute(String, bool),
}

impl Player {
    /// Who has a tile: everybody with a camera or an open microphone, and oneself last.
    fn with_faces(&self) -> Vec<Person> {
        let (Some(room), Some(call)) = (self.room_people(), &self.side.faces.call) else { return Vec::new() };
        if !call.sees() {
            return Vec::new();
        }
        let mut all: Vec<Person> = room.into_iter().filter(|p| p.here.call.is_some_and(|c| c.cam || c.mic)).collect();
        all.sort_by_key(|p| p.me);
        all
    }

    /// Puts the last picture of somebody on the card.
    fn camera_of(&mut self, ctx: &egui::Context, id: &str) -> Option<(egui::TextureId, [usize; 2])> {
        let (number, image) = self.side.faces.call.as_ref()?.face(id).picture?;
        let textures = &mut self.side.faces.textures;
        match textures.get_mut(id) {
            Some((last, texture)) => {
                if *last != number {
                    texture.set(image, Default::default());
                    *last = number;
                }
            }
            None => drop(textures.insert(id.to_owned(), (number, ctx.load_texture("face", image, Default::default())))),
        }
        textures.get(id).map(|(_, t)| (t.id(), t.resolution()))
    }

    /// Where the film goes, after the one who is large is drawn behind it.
    pub(super) fn make_room_for_faces(&mut self, ui: &mut Ui, screen: Rect, bottom: f32) -> Rect {
        let people = self.with_faces();
        if let Some(large) = &self.side.faces.large && !people.iter().any(|p| p.id == *large) {
            self.side.faces.large = None;
        }
        let places = places(screen, bottom, people.len(), self.side.faces.grid, self.side.faces.large.is_some());
        if let (Some(at), Some(id)) = (places.large, self.side.faces.large.clone())
            && let Some(person) = people.iter().find(|p| p.id == id)
        {
            match self.camera_of(ui.ctx(), &id) {
                Some((texture, [w, h])) => {
                    let scale = (at.width() / w as f32).min(at.height() / h as f32);
                    let uv = cut([w, h], vec2(w as f32, h as f32), person.me);
                    ui.painter().image(texture, Rect::from_center_size(at.center(), vec2(w as f32, h as f32) * scale), uv, Color32::WHITE);
                }
                None => face(ui, at.center(), 64.0, person),
            }
        }
        places.film
    }

    pub(super) fn film_is_small(&self) -> bool {
        self.side.faces.large.is_some()
    }

    /// The tiles over the film. After the film, and before its controls.
    pub(super) fn show_faces(&mut self, ui: &mut Ui, screen: Rect, bottom: f32) {
        let people = self.with_faces();
        if people.is_empty() {
            return;
        }
        let large = self.side.faces.large.clone();
        let places = places(screen, bottom, people.len(), self.side.faces.grid, large.is_some());
        let mut asked = None;
        if large.is_some() {
            // A press on the film brings it back.
            let response = ui.interact(places.film, ui.scope_id().with("film-tile"), Sense::click());
            let edge = Color32::from_white_alpha(if response.hovered() { 160 } else { 60 });
            ui.painter().rect_stroke(places.film, 2.0, Stroke::new(1.5, edge), StrokeKind::Outside);
            if response.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            if ui::tip(response, "Make the film large again").clicked() {
                asked = Some(Asked::Large(None));
            }
        }
        let small = people.iter().filter(|p| large.as_ref() != Some(&p.id));
        for (person, at) in small.zip(&places.tiles) {
            asked = self.show_face(ui, *at, person).or(asked);
        }
        self.do_asked(asked);
    }

    fn do_asked(&mut self, asked: Option<Asked>) {
        match asked {
            Some(Asked::Large(who)) => self.side.faces.large = who,
            Some(Asked::Mute(id, on)) => {
                if let Some(call) = &self.side.faces.call {
                    call.mute(&id, on);
                }
            }
            None => {}
        }
    }

    fn show_face(&mut self, ui: &mut Ui, at: Rect, person: &Person) -> Option<Asked> {
        let picture = self.camera_of(ui.ctx(), &person.id).filter(|_| person.here.call.is_some_and(|c| c.cam));
        let known = self.side.faces.call.as_ref().map(|c| c.face(&person.id)).unwrap_or_default();
        let id = ui.scope_id().with(("face", &person.id));
        let response = ui.interact(at, id, Sense::click());
        ui.painter().rect_filled(at, ROUND, Color32::from_gray(38));
        match picture {
            Some((texture, size)) => {
                let shape = egui::epaint::RectShape::filled(at, ROUND, Color32::WHITE).with_texture(texture, cut(size, at.size(), person.me));
                ui.painter().add(shape);
            }
            None => face(ui, at.center() - vec2(0.0, 6.0), (at.height() * 0.24).clamp(14.0, 40.0), person),
        }
        let speaks = known.speaks();
        let edge = if speaks { Stroke::new(2.5, Color32::from_rgb(0x6C, 0xCB, 0x5F)) } else { Stroke::new(1.0, Color32::from_white_alpha(36)) };
        ui.painter().rect_stroke(at, ROUND, edge, StrokeKind::Inside);
        // The name, on a ground of its own as the picture may have any colour.
        let silent = !person.here.call.is_some_and(|c| c.mic) || known.muted;
        let name = if person.me { Words::ours("You") } else { Words::Name(person.here.name.clone()) };
        let room = at.width() - if silent { 40.0 } else { 24.0 };
        let galley = fluent::fitted(ui, &name, 12.0, true, Color32::WHITE, room);
        let width = galley.0.size().x + if silent { 32.0 } else { 14.0 };
        let chip = ui::part(at.with_min_y(at.bottom() - 26.0).with_max_y(at.bottom() - 6.0), 6.0, width);
        ui.painter().rect_filled(chip, 6.0, Color32::from_black_alpha(170));
        let mut start = 7.0;
        if silent {
            let spot = ui::part(chip, 5.0, 14.0).center();
            ui::glyph(ui, spot, MIC, 11.0, Color32::from_gray(210));
            ui.painter().line_segment([spot - Vec2::splat(5.5), spot + Vec2::splat(5.5)], Stroke::new(1.3, Color32::from_gray(230)));
            start = 23.0;
        }
        let place = ui::part(chip, start, galley.0.size().x);
        ui::draw_as_is(ui, Rect::from_center_size(place.center(), galley.0.size()), galley);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, whole(&person.here.name)));

        // The buttons come with the mouse, or with the keyboard.
        let over = response.hovered() || response.has_focus() || ui.rect_contains_pointer(at);
        let mut asked = None;
        if over {
            let top = at.with_max_y(at.top() + 38.0);
            let button = |i: f32, symbol: char, hint: &str| {
                let spot = Rect::from_center_size(ui::part(top, at.width() - 34.0 - i * 34.0, 30.0).center(), Vec2::splat(30.0));
                let response = ui.interact(spot, id.with(hint), Sense::click());
                ui.painter().circle_filled(spot.center(), 15.0, Color32::from_black_alpha(if response.hovered() { 225 } else { 165 }));
                ui::glyph(ui, spot.center(), symbol, 13.0, Color32::WHITE);
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr(hint)));
                ui::tip(response, hint).clicked()
            };
            if self.theater() && button(0.0, LARGE, "Make large") {
                asked = Some(Asked::Large(Some(person.id.clone())));
            }
            let (symbol, hint) = if known.muted { (glyph::MUTE, "Hear them again") } else { (glyph::VOLUME, "Mute them for me") };
            if !person.me && button(1.0, symbol, hint) {
                asked = Some(Asked::Mute(person.id.clone(), !known.muted));
            }
        }
        if response.double_clicked() && self.theater() {
            asked = Some(Asked::Large(Some(person.id.clone())));
        }
        asked
    }

    /// The buttons of the talk, on a dark bar whose far end is at `end`.
    pub(super) fn show_call_bar(&mut self, ui: &mut Ui, screen: Rect, bottom: f32) {
        if self.side.faces.call.is_none() {
            return;
        }
        let some = !self.with_faces().is_empty();
        let count = if some { 4.0 } else { 3.0 };
        let width = count * 36.0 + (count - 1.0) * 2.0 + 8.0;
        let row = Rect::from_min_max(pos2(screen.left() + 16.0, bottom - BAR), pos2(screen.right() - 16.0, bottom));
        let bar = ui::part(row, row.width() - width, width);
        ui.painter().rect_filled(bar, BAR / 2.0, Color32::from_black_alpha(190));
        // A press between the buttons is not one on the film.
        ui.interact(bar, ui.scope_id().with("call-bar"), Sense::click_and_drag());
        let inside = bar.shrink2(vec2(4.0, 2.0));
        within(ui, inside, ui::from_near(), |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            self.call_buttons(ui, some);
        });
    }

    fn call_buttons(&mut self, ui: &mut Ui, some: bool) {
        let grid = self.side.faces.grid;
        let Some(call) = &mut self.side.faces.call else { return };
        let (mic, cam, sees) = (call.hears_me(), call.sees_me(), call.sees());
        if round(ui, MIC, mic, if mic { "Turn your microphone off" } else { "Turn your microphone on" }) {
            call.set_mic(!mic, false);
        }
        if round(ui, CAMERA, cam, if cam { "Turn your camera off" } else { "Turn your camera on" }) {
            call.set_cam(!cam, false);
        }
        if round(ui, EYE, sees, if sees { "Hide the faces. You still hear everyone." } else { "Show the faces" }) {
            call.set_sees(!sees);
        }
        if some && round(ui, if grid { TILES } else { GRID }, true, if grid { "Small tiles over the film" } else { "A grid beside the film" }) {
            (self.side.faces.grid, self.side.faces.large) = (!grid, None);
        }
    }

    /// In the panel of the room, as long as no film is open that the faces could be beside.
    pub(super) fn show_faces_in_panel(&mut self, ui: &mut Ui) {
        if self.theater() || self.side.faces.call.is_none() {
            return;
        }
        let p = ui::c();
        ui.horizontal(|ui| {
            let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), BAR), Sense::hover());
            fluent::line(ui, row.with_min_y(row.top() + 11.0), &Words::ours("Talk"), 13.0, true, p.ink);
            self.show_call_bar(ui, row.expand2(vec2(16.0, 0.0)), row.bottom());
        });
        let people = self.with_faces();
        if people.is_empty() {
            return;
        }
        let columns = if people.len() > 2 { 3 } else { 2 };
        let width = (ui.available_width() - (columns as f32 - 1.0) * GAP) / columns as f32;
        let size = vec2(width, width * 9.0 / 16.0);
        let rows = people.len().div_ceil(columns) as f32;
        let (room, _) = ui.allocate_exact_size(vec2(ui.available_width(), rows * size.y + (rows - 1.0) * GAP), Sense::hover());
        let mut asked = None;
        for (i, person) in people.iter().enumerate() {
            let at = ui::part(room, (i % columns) as f32 * (width + GAP), width);
            let at = Rect::from_min_size(pos2(at.left(), room.top() + (i / columns) as f32 * (size.y + GAP)), size);
            asked = self.show_face(ui, at, person).or(asked);
        }
        self.do_asked(asked);
    }

    /// Why the microphone or the camera did not start.
    pub(super) fn look_after_call(&mut self) {
        if let Some(why) = self.side.faces.call.as_ref().and_then(Call::trouble) {
            self.message = Some((Status::Warn, why));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(w: f32, h: f32) -> Rect {
        Rect::from_min_size(pos2(10.0, 50.0), vec2(w, h))
    }

    #[test]
    fn faces_never_cover_each_other_nor_leave_the_screen() {
        for (w, h) in [(560.0, 400.0), (900.0, 560.0), (1280.0, 720.0), (2560.0, 1440.0)] {
            for count in 1..=8 {
                for (grid, large) in [(false, false), (true, false), (false, true)] {
                    let s = screen(w, h);
                    let p = places(s, s.bottom() - 146.0, count, grid, large);
                    assert_eq!(p.tiles.len(), if large { count - 1 } else { count });
                    let mut all = p.tiles.clone();
                    if grid || large {
                        all.push(p.film);
                    }
                    for (i, a) in all.iter().enumerate() {
                        assert!(s.expand(0.5).contains_rect(*a), "{w} {count} {grid} {large} {a:?}");
                        assert!(all[..i].iter().all(|b| !a.shrink(0.5).intersects(b.shrink(0.5))), "{w} {count} {grid} {large}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_picture_is_cut_not_pressed() {
        let part = cut([480, 360], vec2(160.0, 90.0), false);
        assert!((part.width() - 1.0).abs() < 1e-4 && (part.height() - 0.75).abs() < 1e-4);
        let part = cut([360, 640], vec2(160.0, 90.0), true);
        assert!(part.left() > part.right() && (part.height().abs() - 0.3164).abs() < 1e-3);
    }
}
