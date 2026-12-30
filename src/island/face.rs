//! How the Island looks and moves.

use super::paint::{self, Canvas, Textures};
use super::place::{Edge, Stand};
use super::state::{Act, Dragged, Facts, Form, News, Song, Target};
use crate::files::size_text;
use crate::fluent::{self, Words};
use crate::i18n;
use crate::pages::player::clock;
use crate::prefs::Language;
use crate::search::things::{self, Look as IconOf};
use crate::ui::{self, glyph, mix, part};
use crate::win;
use eframe::egui::{
    self, Color32, ColorImage, CursorIcon, Id, Pos2, Rect, Response, Sense, Shadow, Shape, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui,
    UiBuilder, Vec2, pos2, vec2,
};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Everything is laid out on this, with the open Island in the middle of its width. Only the part of it
/// that the Island takes is a window.
pub const STAGE: Vec2 = vec2(620.0, 744.0);

pub const TOP: f32 = 7.0;
pub const REST: f32 = 34.0;
pub const WIDE: f32 = 404.0;
const PAD: f32 = 18.0;
/// The gap between the pill and the bubble beside it.
const GAP: f32 = 6.0;
/// Room for the shadow of the open Island.
const SHADE: f32 = 30.0;

const INK: Color32 = Color32::WHITE;
/// 9:1 on black.
const MUTED: Color32 = Color32::from_gray(172);
const GOOD: Color32 = Color32::from_rgb(0x5D, 0xE0, 0x7A);
const WARN: Color32 = Color32::from_rgb(0xFF, 0xC2, 0x3D);
const BAD: Color32 = Color32::from_rgb(0xFF, 0x7A, 0x70);
const TIME: Color32 = Color32::from_rgb(0xFF, 0xA9, 0x3A);
const LOAD: Color32 = Color32::from_rgb(0x5F, 0xBE, 0xFF);

/// Of the archives.
const PACK: Color32 = Color32::from_rgb(0xBC, 0xA2, 0xFF);

/// What a click asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    Song(super::media::Press),
    /// A page of the main window.
    Page(&'static str),
    PauseLoads,
    GoOnLoads,
    PausePacks,
    GoOnPacks,
    Time(f64),
    ToggleTime,
    MoreTime(f64),
    StopTime,
    /// These files are dragged away.
    Take(Vec<PathBuf>),
    ClearKept,
    Search,
    Show(PathBuf),
    Dismiss,
}

/// One moving number.
#[derive(Clone, Copy, Debug, Default)]
struct Spring {
    at: f32,
    to: f32,
    speed: f32,
}

impl Spring {
    /// `quick`: seconds of one swing. `calm`: 1 does not overshoot.
    fn step(&mut self, seconds: f32, quick: f32, calm: f32) {
        let pull = (std::f32::consts::TAU / quick).powi(2);
        let brake = 2.0 * calm * pull.sqrt();
        let steps = (seconds / 0.004).ceil().max(1.0);
        let each = seconds / steps;
        for _ in 0..steps as usize {
            self.speed += (pull * (self.to - self.at) - brake * self.speed) * each;
            self.at += self.speed * each;
        }
        if (self.to - self.at).abs() < 0.12 && self.speed.abs() < 2.0 {
            self.jump(self.to);
        }
    }

    fn jump(&mut self, to: f32) {
        *self = Self { at: to, to, speed: 0.0 };
    }

    fn moves(&self) -> bool {
        self.at != self.to
    }
}

/// A step on the way, without going past its end.
fn towards(at: f32, to: f32, step: f32) -> f32 {
    if (to - at).abs() <= step { to } else { at + step.copysign(to - at) }
}

/// What the body holds, so that the old may fade out while the new comes in.
#[derive(Clone, Debug, PartialEq)]
enum Look {
    Line,
    Rest(Option<Act>),
    Peek(News),
    Open,
    Drop,
}

/// What changes between two pictures, and how soon the next one is needed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pace {
    /// At once, as something moves.
    Moves,
    After(Duration),
}

pub struct Face {
    ctx: egui::Context,
    textures: Textures,
    pub canvas: Canvas,
    born: Instant,
    last: Instant,
    look: Look,
    before: Option<Look>,
    changed: Instant,
    /// Middle of the top, width, height and corners.
    top: Spring,
    width: Spring,
    height: Spring,
    round: Spring,
    /// The bubble beside the pill, 0 to 1.
    bubble: Spring,
    /// How wide it is. Several downloads have a circle each.
    across: f32,
    beside: Option<Act>,
    /// The cover: from the reading side of the body, from its top, its side, and how much it shows.
    hero: [Spring; 4],
    /// How much of the Island is there at all.
    pub shown: f32,
    cover: Option<(Arc<ColorImage>, TextureHandle, TextureHandle)>,
    /// The film itself, moving, instead of its cover, and its title.
    film: Option<(String, TextureHandle)>,
    icons: HashMap<String, Option<TextureHandle>>,
    /// The times to choose from are open.
    choosing: bool,
    level: Option<(f32, bool, Instant)>,
    pub hand: bool,
    stand: Stand,
}

impl Face {
    pub fn new() -> Self {
        let ctx = egui::Context::default();
        ui::install(&ctx, true);
        let now = Instant::now();
        let mut face = Self {
            ctx,
            textures: Textures::default(),
            canvas: Canvas::default(),
            born: now,
            last: now,
            look: Look::Line,
            before: None,
            changed: now,
            top: Spring::default(),
            width: Spring::default(),
            height: Spring::default(),
            round: Spring::default(),
            bubble: Spring::default(),
            across: REST,
            beside: None,
            hero: Default::default(),
            shown: 0.0,
            cover: None,
            film: None,
            icons: HashMap::new(),
            choosing: false,
            level: None,
            hand: false,
            stand: Stand::default(),
        };
        for (spring, to) in [(&mut face.top, 0.0), (&mut face.width, 60.0), (&mut face.height, 4.0), (&mut face.round, 2.0)] {
            spring.jump(to);
        }
        face
    }

    /// Another language or colour.
    pub fn dress(&mut self) {
        ui::install(&self.ctx, true);
    }

    pub fn show_level(&mut self, level: f32, muted: bool) {
        self.level = Some((level, muted, Instant::now()));
    }

    /// It was put somewhere else. While it is pulled this follows the mouse, so nothing swings.
    pub fn stand(&mut self, stand: Stand) {
        self.top.at += stand.top - self.stand.top;
        self.top.to += stand.top - self.stand.top;
        self.stand = stand;
    }

    /// Around the place of the pill, but never beyond what the open Island takes.
    fn body(&self) -> Rect {
        let size = vec2(self.width.at, self.height.at);
        let (from, to) = ((STAGE.x - WIDE) / 2.0, (STAGE.x + WIDE) / 2.0);
        let left = if size.x < WIDE { (STAGE.x / 2.0 + self.stand.lean - size.x / 2.0).clamp(from, to - size.x) } else { (STAGE.x - size.x) / 2.0 };
        // The line goes nearer to the edge than all others.
        let floor = self.stand.floor + 5.0 * ((REST - size.y) / (REST - LINE)).clamp(0.0, 1.0);
        let top = self.top.at.min((floor - size.y).max(TOP));
        Rect::from_min_size(pos2(left, top), size)
    }

    /// At the far side of the pill, or at the other where the screen ends.
    fn bubble_rect(&self) -> Rect {
        let body = self.body();
        let room = GAP + self.across;
        // Only near a side of the screen the pill leans, and that side ends there.
        let left = self.stand.lean >= 0.0 || body.left() - (STAGE.x - WIDE) / 2.0 >= room;
        let right = self.stand.lean <= 0.0 || (STAGE.x + WIDE) / 2.0 - body.right() >= room;
        let at_left = if i18n::rtl() { left || !right } else { left && !right };
        let x = if at_left { body.left() - GAP - self.across / 2.0 } else { body.right() + GAP + self.across / 2.0 };
        Rect::from_center_size(pos2(x, body.top() + REST / 2.0), vec2(self.across, REST) * self.bubble.at.max(0.0))
    }

    /// The strip between a part of the Island and the edge that it hangs on.
    fn gap(&self, from: f32, to: f32, rect: Rect, over: f32) -> Option<Rect> {
        match self.stand.edge? {
            Edge::Top => Some(Rect::from_min_max(pos2(from, 0.0), pos2(to, rect.top() + over))),
            Edge::Bottom => Some(Rect::from_min_max(pos2(from, rect.bottom() - over), pos2(to, self.stand.floor + TOP))),
        }
    }

    /// Something in it is being pulled, such as the time bar or a file, so the Island itself is not.
    pub fn is_pulled_in(&self) -> bool {
        self.ctx.dragged_id().is_some()
    }

    /// Whether a point belongs to the Island. The gap between it and its edge does too, so that the mouse
    /// finds it at the end of the screen.
    pub fn holds(&self, at: Pos2) -> bool {
        let reach = |r: Rect, by: f32| r.expand(by).contains(at) || self.gap(r.left() - by, r.right() + by, r, 0.0).is_some_and(|g| g.contains(at));
        reach(self.body(), if self.look == Look::Open { 6.0 } else { 0.0 }) || self.bubble.at > 0.5 && reach(self.bubble_rect(), 0.0)
    }

    /// The next picture of the film that plays.
    pub fn take_film(&mut self, title: &str, picture: ColorImage) {
        match &mut self.film {
            Some((of, texture)) if of == title => texture.set(picture, TextureOptions::LINEAR),
            _ => self.film = Some((title.to_owned(), self.ctx.load_texture("film", picture, TextureOptions::LINEAR))),
        }
    }

    /// The cover or the film can be seen.
    pub fn shows_cover(&self) -> bool {
        self.shown > 0.0 && self.hero[3].at > 0.0
    }

    /// Takes in the cover of the song, and mixes a glow from its colour.
    fn take_cover(&mut self, facts: &Facts) {
        if self.film.as_ref().is_some_and(|f| facts.song.as_ref().is_some_and(|s| s.title != f.0)) || facts.song.is_none() && self.hero[3].at == 0.0 {
            self.film = None;
        }
        let new = facts.song.as_ref().and_then(|s| s.cover.as_ref());
        match (new, &self.cover) {
            (Some(new), Some((old, ..))) if Arc::ptr_eq(new, old) => {}
            (Some(new), _) => {
                let tint = facts.song.as_ref().and_then(|s| s.tint).unwrap_or(Color32::from_gray(140));
                let picture = self.ctx.load_texture("cover", egui::ImageData::Color(new.clone()), TextureOptions::LINEAR);
                self.cover = Some((new.clone(), picture, self.ctx.load_texture("glow", glow(tint, self.ctx.pixels_per_point()), TextureOptions::LINEAR)));
            }
            // It goes on to show while the Island closes.
            (None, _) if facts.song.is_some() || self.hero[3].at == 0.0 => self.cover = None,
            _ => {}
        }
    }

    /// Lays the Island out and moves it on. Returns what was clicked and when to come again.
    pub fn frame(&mut self, facts: &Facts, events: Vec<egui::Event>) -> (Vec<Do>, Pace) {
        let now = Instant::now();
        let passed = now.duration_since(self.last).as_secs_f32().min(0.05);
        self.last = now;
        self.take_cover(facts);
        // Before it is laid out, as the next picture may be long in coming.
        for text in facts.song.iter().flat_map(|s| [&s.title, &s.artist]) {
            ui::need(&self.ctx, text);
        }
        if self.level.is_some_and(|(.., t)| t.elapsed() > Duration::from_millis(1400)) {
            self.level = None;
        }
        let form = facts.form();
        if form != Form::Open {
            self.choosing = false;
        }
        let acts = facts.acts();
        let look = match form {
            // While it goes away it keeps what it held.
            Form::Gone => Look::Line,
            Form::Line => Look::Line,
            Form::Rest => Look::Rest(acts.first().copied()),
            Form::Peek => Look::Peek(facts.news.as_ref().map_or(News::Song, |n| n.0.clone())),
            Form::Open => Look::Open,
            Form::Drop => Look::Drop,
        };
        if look != self.look {
            let same = matches!((&look, &self.look), (Look::Peek(News::Volume(..)), Look::Peek(News::Volume(..))));
            let before = std::mem::replace(&mut self.look, look);
            if !same {
                self.before = Some(before);
                self.changed = now;
            }
        }
        self.beside = match form {
            Form::Rest if acts.len() > 1 => acts.get(1).copied(),
            _ => self.beside,
        };

        let mut done = Vec::new();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, STAGE)),
            time: Some(self.born.elapsed().as_secs_f64()),
            events,
            focused: true,
            ..Default::default()
        };
        let ctx = self.ctx.clone();
        let mut fading = false;
        let output = ctx.run_ui(input, |ui| {
            self.aim(ui, facts, form, &acts);
            fading = self.move_on(passed, form);
            self.draw(ui, facts, form, &mut done);
        });
        self.hand = output.platform_output.cursor_icon == CursorIcon::PointingHand;
        self.render(output);

        let springs = [self.top, self.width, self.height, self.round, self.bubble].into_iter().chain(self.hero);
        let moving = fading || springs.into_iter().any(|s| s.moves());
        let playing = facts.song.as_ref().is_some_and(|s| s.playing) && win::animations();
        let beats = playing
            && match &self.look {
                Look::Rest(Some(Act::Song)) | Look::Peek(News::Song) => true,
                Look::Open => self.level.is_none(),
                Look::Rest(_) => self.beside == Some(Act::Song),
                _ => false,
            };
        let pace = if moving || !done.is_empty() {
            Pace::Moves
        } else if beats {
            Pace::After(Duration::from_millis(66))
        } else if self.level.is_some() {
            Pace::After(Duration::from_millis(200))
        } else if self.look == Look::Open && self.ctx.has_requested_repaint() {
            Pace::After(Duration::from_millis(16))
        } else {
            Pace::After(Duration::from_secs(1))
        };
        (done, pace)
    }

    /// Where everything is to go.
    fn aim(&mut self, ui: &Ui, facts: &Facts, form: Form, acts: &[Act]) {
        let Stand { top, floor, edge, .. } = self.stand;
        let line = if edge == Some(Edge::Bottom) { floor + 5.0 - LINE } else { top - 5.0 };
        let (top, width, height, round) = match &self.look {
            Look::Line => (line, 92.0, LINE, 2.0),
            Look::Rest(act) => (top, rest_width(ui, facts, *act), REST, REST / 2.0),
            Look::Peek(news) => (top, peek_width(ui, facts, news), PEEK, PEEK / 2.0),
            Look::Open => (top, WIDE, open_height(facts), 32.0),
            Look::Drop => (top, WIDE, DROP, 32.0),
        };
        for (spring, to) in [(&mut self.top, top), (&mut self.width, width), (&mut self.height, height), (&mut self.round, round)] {
            spring.to = to;
        }
        self.across = if self.beside == Some(Act::Loads) && facts.loads.running > 1 { 12.0 + circles_width(ui, facts, 3) } else { REST };
        self.bubble.to = if form == Form::Rest && acts.len() > 1 { 1.0 } else { 0.0 };
        let song = facts.song.as_ref();
        let place = match &self.look {
            Look::Rest(Some(Act::Song)) => Some((6.0, 6.0, REST - 12.0)),
            Look::Peek(News::Song) => Some((9.0, 9.0, PEEK - 18.0)),
            // It steps back a little while the song rests.
            Look::Open if song.is_some_and(|s| s.playing) => Some((PAD, PAD, 68.0)),
            Look::Open if song.is_some() => Some((PAD + 4.0, PAD + 4.0, 60.0)),
            _ => None,
        };
        let there = place.is_some();
        if let Some((x, y, side)) = place {
            let new = self.hero[3].at < 0.02;
            for (spring, to) in self.hero.iter_mut().zip([x, y, side]) {
                spring.to = to;
                if new {
                    spring.jump(to);
                }
            }
        }
        self.hero[3].to = if there { 1.0 } else { 0.0 };
    }

    /// One moment further. Whether something still fades.
    fn move_on(&mut self, passed: f32, form: Form) -> bool {
        let there = if form == Form::Gone { 0.0 } else { 1.0 };
        if !win::animations() {
            for spring in [&mut self.top, &mut self.width, &mut self.height, &mut self.round, &mut self.bubble].into_iter().chain(&mut self.hero) {
                spring.jump(spring.to);
            }
            self.before = None;
            self.shown = there;
            return false;
        }
        // It opens with a little swing, and closes faster and without one.
        let grows = self.height.to > self.height.at || self.width.to > self.width.at + 1.0;
        let (quick, calm) = if grows { (0.36, 0.74) } else { (0.27, 0.95) };
        for spring in [&mut self.top, &mut self.width, &mut self.height, &mut self.round] {
            spring.step(passed, quick, calm);
        }
        let [x, y, side, seen] = &mut self.hero;
        for spring in [x, y, side] {
            spring.step(passed, quick, calm.max(0.85));
        }
        // These go from 0 to 1, and are at rest within a hundredth.
        for spring in [seen, &mut self.bubble] {
            spring.at = towards(spring.at, spring.to, passed / 0.16);
        }
        self.shown = towards(self.shown, there, passed / 0.14);
        let age = self.changed.elapsed().as_secs_f32();
        if age > OUT {
            self.before = None;
        }
        age < WAIT + IN || self.shown != there
    }

    fn draw(&mut self, ui: &mut Ui, facts: &Facts, form: Form, done: &mut Vec<Do>) {
        let body = self.body();
        let round = self.round.at.min(body.height() / 2.0).max(0.0);
        let open = ((body.height() - PEEK) / 80.0).clamp(0.0, 1.0);
        // Almost nothing, but enough for Windows to give the mouse to it.
        let strip = if form == Form::Line { body.shrink2(vec2(4.0, 0.0)) } else { body.shrink2(vec2(round.min(20.0), 0.0)) };
        if let Some(gap) = self.gap(strip.left(), strip.right(), body, body.height().min(4.0)) {
            ui.painter().rect_filled(gap, 0.0, Color32::from_black_alpha(1));
        }
        if open > 0.0 {
            let shadow = Shadow { offset: [0, 6], blur: 24, spread: 0, color: Color32::from_black_alpha((110.0 * open) as u8) };
            ui.painter().add(shadow.as_shape(body, egui::CornerRadius::same(round as u8)));
        }
        ui.painter().rect_filled(body, round, Color32::BLACK);
        let glows = matches!(self.look, Look::Open | Look::Peek(News::Song)) && facts.song.is_some();
        if let (Some((_, _, glow)), true) = (&self.cover, glows) {
            // It lies behind the cover, at the reading side, pixel on pixel, which paints fastest.
            // Beyond its end it is clear.
            let scale = ui.ctx().pixels_per_point();
            let size = Vec2::from(glow.resolution().map(|v| v as f32)) / scale;
            let snap = |v: f32| (v * scale).round() / scale;
            let across = |x: f32| if i18n::rtl() { (snap(body.right()) - x) / size.x } else { (x - snap(body.left())) / size.x };
            let down = |y: f32| (y - snap(body.top())) / size.y;
            let uv = Rect::from_min_max(pos2(across(body.left()), down(body.top())), pos2(across(body.right()), down(body.bottom())));
            let shape = egui::epaint::RectShape::filled(body, round, Color32::from_white_alpha((255.0 * self.hero[3].at) as u8));
            ui.painter().add(shape.with_texture(glow.id(), uv));
        }
        if self.look != Look::Line {
            ui.painter().rect_stroke(body, round, Stroke::new(1.0, Color32::from_white_alpha(30)), StrokeKind::Inside);
        }

        let age = self.changed.elapsed().as_secs_f32();
        if let Some(before) = self.before.clone() {
            let there = (1.0 - age / OUT).clamp(0.0, 1.0);
            self.content(ui, facts, &before, body, there * there, false, &mut Vec::new());
        }
        let there = if win::animations() { ((age - WAIT) / IN).clamp(0.0, 1.0) } else { 1.0 };
        let look = self.look.clone();
        self.content(ui, facts, &look, body, 1.0 - (1.0 - there).powi(2), there > 0.4, done);
        self.draw_hero(ui, facts, body);
        self.draw_bubble(ui, facts);
    }

    /// The cover, which travels between the shapes of the Island.
    fn draw_hero(&self, ui: &Ui, facts: &Facts, body: Rect) {
        let [x, y, side, seen] = self.hero.map(|s| s.at);
        if seen <= 0.0 {
            return;
        }
        let from = part(body, x, side);
        let rect = Rect::from_min_size(pos2(from.left(), body.top() + y), Vec2::splat(side));
        let painter = ui.painter().with_clip_rect(body);
        let round = (side * 0.2).clamp(5.0, 13.0);
        let paused = facts.song.as_ref().is_some_and(|s| !s.playing);
        let light = Color32::from_gray(if paused { 185 } else { 255 }).gamma_multiply(seen);
        if let Some((_, film)) = &self.film {
            let all = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            painter.add(egui::epaint::RectShape::filled(rect, round, light).with_texture(film.id(), all));
            return;
        }
        match &self.cover {
            Some((image, picture, _)) => {
                let [w, h] = image.resolution().map(|v| v.max(1) as f32);
                let cut = vec2((1.0 - h / w).max(0.0), (1.0 - w / h).max(0.0)) / 2.0;
                let uv = Rect::from_min_max(pos2(cut.x, cut.y), pos2(1.0 - cut.x, 1.0 - cut.y));
                painter.add(egui::epaint::RectShape::filled(rect, round, light).with_texture(picture.id(), uv));
            }
            None => {
                painter.rect_filled(rect, round, Color32::from_gray(44).gamma_multiply(seen));
                let font = egui::FontId::new(side * 0.5, egui::FontFamily::Name("icons".into()));
                painter.text(rect.center(), egui::Align2::CENTER_CENTER, '\u{E8D6}', font, light);
            }
        }
    }

    /// What goes on beside the first thing.
    fn draw_bubble(&self, ui: &Ui, facts: &Facts) {
        let rect = self.bubble_rect();
        let size = self.bubble.at;
        if size <= 0.05 {
            return;
        }
        let middle = rect.center();
        ui.painter().rect(rect, rect.height() / 2.0, Color32::BLACK, Stroke::new(1.0, Color32::from_white_alpha(30)), StrokeKind::Middle);
        if let Some(gap) = self.gap(rect.left() + 8.0, rect.right() - 8.0, rect, 2.0) {
            ui.painter().rect_filled(gap, 0.0, Color32::from_black_alpha(1));
        }
        if size < 0.6 {
            return;
        }
        match self.beside {
            Some(Act::Song) => {
                let tint = facts.song.as_ref().and_then(|s| s.tint).unwrap_or(INK);
                fluent::beat(ui, Rect::from_center_size(middle, vec2(14.0, 12.0)), facts.song.as_ref().is_some_and(|s| s.playing), tint);
            }
            Some(Act::Loads) if facts.loads.running > 1 => circles(ui, facts, rect.shrink2(vec2(6.0, 0.0)), 3),
            Some(Act::Loads) => {
                ring(ui, middle, 11.0, 2.4, facts.loads.share.unwrap_or(0.0), LOAD);
                glyph(ui, middle, '\u{E74B}', 9.0, INK);
            }
            Some(Act::Packs) => {
                ring(ui, middle, 11.0, 2.4, facts.packs.share, PACK);
                glyph(ui, middle, ARCHIVE, 10.0, INK);
            }
            Some(Act::Timer) => {
                ring(ui, middle, 11.0, 2.4, facts.timer.as_ref().map_or(0.0, |t| t.share()), TIME);
                glyph(ui, middle, '\u{E916}', 10.0, INK);
            }
            Some(Act::Kept) => glyph(ui, middle, KEEP, 14.0, INK),
            None => {}
        }
    }

    /// Draws one look, laid out at its full size and cut to the body as it is now.
    #[expect(clippy::too_many_arguments, reason = "the old and the new look differ in all of them")]
    fn content(&mut self, ui: &mut Ui, facts: &Facts, look: &Look, body: Rect, seen: f32, live: bool, done: &mut Vec<Do>) {
        if seen <= 0.0 {
            return;
        }
        let size = match look {
            Look::Line => body.size(),
            Look::Rest(act) => vec2(rest_width(ui, facts, *act), REST),
            Look::Peek(news) => vec2(peek_width(ui, facts, news), PEEK),
            Look::Open => vec2(WIDE, open_height(facts)),
            Look::Drop => vec2(WIDE, DROP),
        };
        let rect = Rect::from_min_size(pos2(body.center().x - size.x / 2.0, body.top()), size);
        let name = if live { "now" } else { "before" };
        let mut child = ui.new_child(UiBuilder::new().max_rect(rect).scope_id(Id::unique(("island", name))));
        child.set_clip_rect(body);
        child.multiply_opacity(seen);
        let ui = &mut child;
        let mut asked = Vec::new();
        match look {
            Look::Line => line_look(ui, facts, rect),
            Look::Rest(act) => rest_look(ui, facts, *act, rect),
            Look::Peek(news) => peek_look(ui, facts, news, rect, &mut asked),
            Look::Open => self.open_look(ui, facts, rect, &mut asked),
            Look::Drop => {
                if let Some(dragged) = &facts.dragged {
                    drop_look(ui, dragged, rect);
                }
            }
        }
        if live {
            done.append(&mut asked);
        }
    }

    // --- Open ---

    fn open_look(&mut self, ui: &mut Ui, facts: &Facts, rect: Rect, done: &mut Vec<Do>) {
        let mut top = rect.top();
        let mut take = |height: f32| {
            let part = Rect::from_min_size(pos2(rect.left(), top), vec2(rect.width(), height));
            top += height;
            part
        };
        match &facts.song {
            Some(song) => song_part(ui, song, take(SONG), done),
            None => head_part(ui, facts, take(HEAD)),
        }
        if facts.loads.running + facts.loads.paused > 0 {
            loads_part(ui, facts, take(loads_height(facts)), done);
        }
        if facts.packs.count > 0 {
            packs_part(ui, facts, take(ROW), done);
        }
        if let Some(timer) = &facts.timer {
            timer_part(ui, timer, take(ROW), done);
        }
        if !facts.kept.is_empty() {
            self.kept_part(ui, facts, take(KEPT), done);
        }
        let foot = take(FOOT);
        divide(ui, foot);
        if let Some((level, muted, _)) = self.level {
            level_bar(ui, foot.shrink2(vec2(PAD, 0.0)), level, muted);
        } else if self.choosing {
            self.times(ui, foot, done);
        } else {
            self.quick(ui, foot, done);
        }
    }

    fn kept_part(&mut self, ui: &mut Ui, facts: &Facts, rect: Rect, done: &mut Vec<Do>) {
        divide(ui, rect);
        let many = facts.kept.len();
        let row = rect.shrink2(vec2(PAD - 4.0, 0.0));
        for (i, path) in facts.kept.iter().take(4).enumerate() {
            let tile = part(row, i as f32 * 72.0, 68.0).shrink2(vec2(0.0, 7.0));
            let response = ui.interact(tile, ui.scope_id().with(("kept", i)), Sense::click_and_drag());
            plate(ui, tile, 12.0, &response);
            let name = path.file_name().map_or_else(|| path.to_string_lossy(), |n| n.to_string_lossy()).into_owned();
            let ending = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            let ctx = &self.ctx;
            let icon = self.icons.entry(if ending.is_empty() { "/".into() } else { ending.clone() }).or_insert_with(|| {
                // Only a folder has no ending, or a file that no program knows.
                let of = if ending.is_empty() { IconOf::Folder } else { IconOf::Ending(ending) };
                things::icon(&of).map(|i| ctx.load_texture("kept", i, TextureOptions::LINEAR))
            });
            let at = Rect::from_center_size(tile.center_top() + vec2(0.0, 23.0), Vec2::splat(26.0));
            match icon {
                Some(icon) => fluent::picture(ui, at, icon, 0.0, Color32::WHITE),
                None => glyph(ui, at.center(), KEEP, 20.0, INK),
            }
            let text = Rect::from_min_size(tile.min + vec2(6.0, 40.0), vec2(tile.width() - 12.0, 14.0));
            let laid = fluent::fitted(ui, &Words::Name(i18n::whole(&name)), 11.0, false, MUTED, text.width());
            let place = Rect::from_center_size(pos2(text.center().x, text.center().y), laid.0.size());
            ui::draw_as_is(ui, place, laid);
            if response.drag_started() {
                done.push(Do::Take(vec![path.clone()]));
            } else if response.clicked() {
                done.push(Do::Show(path.clone()));
            }
        }
        // All of them at once.
        let end = part(row, 4.0 * 72.0, row.width() - 4.0 * 72.0).shrink2(vec2(0.0, 7.0));
        let (all, clear) = (end.with_max_y(end.center().y - 2.0), end.with_min_y(end.center().y + 2.0));
        let response = ui.interact(all, ui.scope_id().with("kept all"), Sense::click_and_drag());
        plate(ui, all, 10.0, &response);
        ui::centered(ui, all.center(), &format!("All {many}"), 12.0, true, INK);
        if response.drag_started() || response.clicked() {
            done.push(Do::Take(facts.kept.clone()));
        }
        let response = ui.interact(clear, ui.scope_id().with("kept clear"), Sense::click());
        plate(ui, clear, 10.0, &response);
        ui::centered(ui, clear.center(), "Empty it", 12.0, false, MUTED);
        if response.clicked() {
            done.push(Do::ClearKept);
        }
    }

    /// The four quick actions.
    fn quick(&mut self, ui: &mut Ui, rect: Rect, done: &mut Vec<Do>) {
        let row = rect.shrink2(vec2(PAD - 6.0, 0.0));
        let each = row.width() / 4.0;
        for (i, (symbol, name)) in [('\u{E721}', "Search"), ('\u{E916}', "Timer"), ('\u{E896}', "Downloads"), ('\u{E8B7}', "Explorer")].into_iter().enumerate() {
            let place = part(row, i as f32 * each, each);
            let response = ui.interact(place.shrink2(vec2(2.0, 6.0)), ui.scope_id().with(name), Sense::click());
            let middle = pos2(place.center().x, rect.top() + 32.0);
            disc(ui, middle, 20.0, &response, 0.10);
            glyph(ui, middle, symbol, 16.0, INK);
            ui::centered(ui, pos2(middle.x, rect.top() + 64.0), name, 11.5, false, MUTED);
            if response.clicked() {
                match i {
                    0 => done.push(Do::Search),
                    1 => self.choosing = true,
                    2 => done.push(Do::Page("downloads")),
                    _ => done.push(Do::Page("home")),
                }
            }
        }
    }

    /// How long the timer is to run.
    fn times(&mut self, ui: &mut Ui, rect: Rect, done: &mut Vec<Do>) {
        let row = rect.shrink2(vec2(PAD - 2.0, 0.0));
        let back = ui.interact(part(row, 0.0, 36.0), ui.scope_id().with("times back"), Sense::click());
        let middle = pos2(part(row, 0.0, 36.0).center().x, rect.top() + 32.0);
        disc(ui, middle, 16.0, &back, 0.0);
        glyph(ui, middle, if i18n::rtl() { '\u{E76C}' } else { '\u{E76B}' }, 12.0, MUTED);
        if back.clicked() {
            self.choosing = false;
        }
        let all = [1, 5, 10, 15, 25, 45];
        let each = (row.width() - 42.0) / all.len() as f32;
        for (i, minutes) in all.into_iter().enumerate() {
            let place = part(row, 42.0 + i as f32 * each, each);
            let response = ui.interact(place.shrink2(vec2(2.0, 6.0)), ui.scope_id().with(("minutes", minutes)), Sense::click());
            let middle = pos2(place.center().x, rect.top() + 32.0);
            disc(ui, middle, 20.0, &response, 0.10);
            ui::centered(ui, middle, &minutes.to_string(), 15.0, true, TIME);
            ui::centered(ui, pos2(middle.x, rect.top() + 64.0), "min", 11.5, false, MUTED);
            if response.clicked() {
                self.choosing = false;
                done.push(Do::Time(minutes as f64 * 60.0));
            }
        }
    }

    // --- To the screen ---

    /// Paints it into memory, in a picture as small as it can be.
    fn render(&mut self, output: egui::FullOutput) {
        let scale = output.pixels_per_point;
        self.textures.take(&output.textures_delta);
        let body = self.body();
        let open = ((body.height() - PEEK) / 80.0).clamp(0.0, 1.0);
        let mut area = body.expand(1.0);
        if open > 0.0 {
            area = area.expand(SHADE);
        }
        if self.bubble.at > 0.05 {
            area = area.union(self.bubble_rect().expand(1.0));
        }
        if let Some(gap) = self.gap(body.left(), body.right(), body, 0.0) {
            area = area.union(gap);
        }
        let area = area.intersect(Rect::from_min_max(Pos2::ZERO, pos2(STAGE.x, self.stand.floor + TOP)));
        let [left, top] = [area.left(), area.top()].map(|v| (v * scale).floor() as i32);
        let [right, bottom] = [area.right(), area.bottom()].map(|v| (v * scale).ceil() as i32);
        self.canvas.clear([left, top], (right - left).max(1) as usize, (bottom - top).max(1) as usize);
        if self.shown > 0.0 {
            let all = self.ctx.tessellate(output.shapes, scale);
            paint::paint(&mut self.canvas, &self.textures, &all, scale);
        }
        self.textures.forget(&output.textures_delta);
    }

    /// Pixels in a point. It is in use from the next picture on.
    pub fn set_scale(&self, scale: f32) {
        self.ctx.set_pixels_per_point(scale);
    }

    /// For the pictures of the tour: everything where it is to be.
    pub fn settle(&mut self) {
        for spring in [&mut self.top, &mut self.width, &mut self.height, &mut self.round, &mut self.bubble].into_iter().chain(&mut self.hero) {
            spring.jump(spring.to);
        }
        self.before = None;
        self.shown = 1.0;
        self.changed = Instant::now().checked_sub(Duration::from_secs(9)).unwrap_or(self.changed);
    }

    pub fn choose_time(&mut self) {
        self.choosing = true;
    }
}

/// The old goes in this time, and the new waits a moment before it comes in. In seconds.
const OUT: f32 = 0.10;
const WAIT: f32 = 0.06;
const IN: f32 = 0.18;

const LINE: f32 = 4.0;
const PEEK: f32 = 60.0;
const DROP: f32 = 136.0;
const SONG: f32 = 186.0;
const HEAD: f32 = 92.0;
const ROW: f32 = 64.0;
/// One of several downloads.
const LOAD_ROW: f32 = 34.0;
const KEPT: f32 = 76.0;
const FOOT: f32 = 82.0;

/// A tray that files are kept in.
const KEEP: char = '\u{F12B}';
/// A folder with a zip.
const ARCHIVE: char = '\u{F012}';

fn open_height(facts: &Facts) -> f32 {
    let loads = if facts.loads.running + facts.loads.paused > 0 { loads_height(facts) } else { 0.0 };
    height_without_loads(facts) + loads
}

fn height_without_loads(facts: &Facts) -> f32 {
    let timer = if facts.timer.is_some() { ROW } else { 0.0 };
    let kept = if facts.kept.is_empty() { 0.0 } else { KEPT };
    let top = if facts.song.is_some() { SONG } else { HEAD };
    let packs = if facts.packs.count > 0 { ROW } else { 0.0 };
    top + packs + timer + kept + FOOT
}

/// Of several downloads, how many have a line of their own, and how many do not fit.
fn loads_lines(facts: &Facts) -> (usize, usize) {
    let all = facts.loads.running;
    if all < 2 {
        return (0, 0);
    }
    let room = STAGE.y - TOP - SHADE - height_without_loads(facts) - ROW - 8.0;
    let fit = (room / LOAD_ROW).max(1.0) as usize;
    let shown = facts.loads.each.len().min(fit);
    // The last line says how many more there are.
    let shown = if shown < all && shown == fit { shown - 1 } else { shown };
    (shown, all - shown)
}

fn loads_height(facts: &Facts) -> f32 {
    match loads_lines(facts) {
        (0, 0) => ROW,
        (shown, more) => ROW + (shown + (more > 0) as usize) as f32 * LOAD_ROW + 8.0,
    }
}

/// Where something that is dragged would land.
pub fn target(what: &[Target], at: Pos2, stand: Stand) -> Option<Target> {
    let top = stand.top.min((stand.floor - DROP).max(TOP));
    let body = Rect::from_min_size(pos2((STAGE.x - WIDE) / 2.0, top), vec2(WIDE, DROP));
    if what.is_empty() || !body.expand(TOP + 8.0).contains(at) {
        return None;
    }
    let from = if i18n::rtl() { body.right() - at.x } else { at.x - body.left() };
    what.get(((from / WIDE * what.len() as f32).max(0.0) as usize).min(what.len() - 1)).copied()
}

// --- Pieces ---

/// A colour that falls off from the upper corner into nothing.
fn glow(tint: Color32, scale: f32) -> ColorImage {
    let (w, h) = ((300.0 * scale) as usize, (230.0 * scale) as usize);
    let own = [tint.r(), tint.g(), tint.b(), 255].map(|v| v as f32);
    let pixels = (0..w * h)
        .map(|i| {
            let (x, y) = ((i % w) as f32 / w as f32, (i / w) as f32 / h as f32);
            // Round the middle of the cover, and gone before its own end.
            let far = ((x - 0.17).powi(2) + (y - 0.22).powi(2)).sqrt() / 0.77;
            let strength = (1.0 - far).max(0.0).powi(2) * 0.42;
            if strength <= 0.0 {
                return Color32::TRANSPARENT;
            }
            // A little noise, or the eye would see each of the few dark shades as a ring.
            let noise = ((i as u32).wrapping_mul(2_654_435_769) >> 16) as f32 / 65_536.0;
            let [r, g, b, a] = own.map(|v| (v * strength + noise) as u8);
            Color32::from_rgba_premultiplied(r.min(a), g.min(a), b.min(a), a)
        })
        .collect();
    ColorImage::new([w, h], pixels)
}

/// A thin line between two parts of the open Island.
fn divide(ui: &Ui, rect: Rect) {
    let line = Rect::from_min_size(rect.min + vec2(PAD, 0.0), vec2(rect.width() - 2.0 * PAD, 1.0));
    ui.painter().rect_filled(line, 0.0, Color32::from_white_alpha(22));
}

/// A ring that fills up, from the top in the direction of a clock.
fn ring(ui: &Ui, middle: Pos2, radius: f32, thick: f32, share: f32, color: Color32) {
    ui.painter().circle_stroke(middle, radius, Stroke::new(thick, mix(Color32::BLACK, color, 0.28)));
    let share = share.clamp(0.0, 1.0);
    if share > 0.0 {
        let count = (72.0 * share).ceil() as usize;
        let points: Vec<Pos2> = (0..=count)
            .map(|i| {
                let (s, c) = (std::f32::consts::TAU * share * i as f32 / count as f32).sin_cos();
                middle + vec2(s, -c) * radius
            })
            .collect();
        let ends = [points[0], points[count]];
        ui.painter().add(Shape::line(points, Stroke::new(thick, color)));
        for end in ends {
            ui.painter().circle_filled(end, thick / 2.0, color);
        }
    }
}

/// The round ground of a button, lit while pointed at and a little smaller while pressed.
fn disc(ui: &Ui, middle: Pos2, radius: f32, response: &Response, rest: f32) {
    let lit = ui.ctx().animate_bool_with_time(response.id, response.hovered(), 0.12);
    let pressed = response.is_pointer_button_down_on();
    let strength = if pressed { rest + 0.05 } else { rest + 0.12 * lit };
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    ui.painter().circle_filled(middle, radius * if pressed { 0.95 } else { 1.0 }, INK.gamma_multiply(strength));
}

fn plate(ui: &Ui, rect: Rect, round: f32, response: &Response) {
    let lit = ui.ctx().animate_bool_with_time(response.id, response.hovered(), 0.12);
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let strength = if response.is_pointer_button_down_on() { 0.08 } else { 0.10 + 0.10 * lit };
    ui.painter().rect_filled(rect, round, INK.gamma_multiply(strength));
}

fn button(ui: &Ui, middle: Pos2, radius: f32, symbol: char, size: f32, name: &str) -> bool {
    let response = ui.interact(Rect::from_center_size(middle, Vec2::splat(2.0 * radius)), ui.scope_id().with(name), Sense::click());
    disc(ui, middle, radius, &response, 0.0);
    glyph(ui, middle, symbol, size, INK);
    response.clicked()
}

/// One line with its middle at a height.
fn line_at(ui: &Ui, rect: Rect, y: f32, words: &Words, size: f32, strong: bool, color: Color32) -> Rect {
    let laid = fluent::fitted(ui, words, size, strong, color, rect.width());
    let at = part(rect, 0.0, laid.0.size().x);
    let at = Rect::from_center_size(pos2(at.center().x, y), laid.0.size());
    ui::draw_as_is(ui, at, laid);
    at
}

fn far_at(ui: &Ui, rect: Rect, y: f32, words: &Words, size: f32, strong: bool, color: Color32) -> f32 {
    let laid = fluent::fitted(ui, words, size, strong, color, rect.width());
    let width = laid.0.size().x;
    let at = part(rect, rect.width() - width, width);
    ui::draw_as_is(ui, Rect::from_center_size(pos2(at.center().x, y), laid.0.size()), laid);
    width
}

fn width_of(ui: &Ui, words: &Words, size: f32, strong: bool) -> f32 {
    fluent::fitted(ui, words, size, strong, INK, f32::INFINITY).0.size().x
}

/// The volume, from left to right in every language, like the slider of the players.
fn level_bar(ui: &Ui, rect: Rect, level: f32, muted: bool) {
    let symbol = match level {
        _ if muted || level < 0.005 => '\u{E74F}',
        l if l < 0.34 => '\u{E993}',
        l if l < 0.67 => '\u{E994}',
        _ => '\u{E995}',
    };
    glyph(ui, ui::filled(rect, 26.0).center(), symbol, 18.0, INK);
    let end = 48.0;
    let bar = Rect::from_x_y_ranges(rect.left() + 38.0..=rect.right() - end, rect.y_range());
    let bar = Rect::from_center_size(bar.center(), vec2(bar.width(), 6.0));
    ui.painter().rect_filled(bar, 3.0, INK.gamma_multiply(0.2));
    ui.painter().rect_filled(ui::filled(bar, (bar.width() * if muted { 0.0 } else { level }).max(6.0)), 3.0, INK);
    let words = Words::Ours(format!("{}%", (level * 100.0).round()));
    let laid = fluent::fitted(ui, &words, 13.0, true, INK, end);
    let size = laid.0.size();
    ui::draw_as_is(ui, Rect::from_min_size(pos2(rect.right() - size.x, rect.center().y - size.y / 2.0), size), laid);
}

fn percent(share: f32) -> Words {
    Words::Ours(format!("{}%", (share * 100.0).floor()))
}

/// The time as the user has Windows write it.
pub fn time_now() -> String {
    use windows::Win32::Globalization::{GetTimeFormatEx, TIME_NOSECONDS};
    let mut text = [0u16; 40];
    let len = unsafe { GetTimeFormatEx(None, TIME_NOSECONDS, None, None, Some(&mut text)) };
    time_in(i18n::chosen(), String::from_utf16_lossy(&text[..(len - 1).max(0) as usize]))
}

/// A time as Windows writes it, with the words of the language for the two halves of the day.
fn time_in(language: Language, text: String) -> String {
    // In the east they stand before the figures.
    let before = |am: &str, pm: &str| match (text.strip_suffix("AM"), text.strip_suffix("PM")) {
        (Some(time), _) => format!("{am}{}", time.trim_end()),
        (_, Some(time)) => format!("{pm}{}", time.trim_end()),
        _ => text.clone(),
    };
    match language {
        Language::Farsi => i18n::digits(&text).replace("AM", "ق.ظ").replace("PM", "ب.ظ"),
        Language::Arabic => text.replace("AM", "ص").replace("PM", "م"),
        Language::Chinese => before("上午", "下午"),
        Language::Japanese => before("午前", "午後"),
        Language::Korean => before("오전 ", "오후 "),
        _ => text,
    }
}

/// The day in the words and the calendar of the language in use.
fn day_now() -> String {
    use windows::Win32::Globalization::{ENUM_DATE_FORMATS_FLAGS, GetDateFormatEx};
    use windows::core::{HSTRING, PCWSTR, w};
    let mut text = [0u16; 80];
    let language = i18n::chosen();
    let shape = match language {
        Language::Spanish | Language::Portuguese => w!("dddd, d 'de' MMMM"),
        Language::German => w!("dddd, d. MMMM"),
        Language::Turkish => w!("d MMMM dddd"),
        Language::Russian | Language::Hindi => w!("dddd, d MMMM"),
        Language::Chinese | Language::Japanese => w!("M月d日 dddd"),
        Language::Korean => w!("M월 d일 dddd"),
        Language::English | Language::French | Language::Italian | Language::Farsi | Language::Arabic => w!("dddd d MMMM"),
    };
    let len = unsafe { GetDateFormatEx(&HSTRING::from(language.place()), ENUM_DATE_FORMATS_FLAGS(0), None, shape, Some(&mut text), PCWSTR::null()) };
    let text = String::from_utf16_lossy(&text[..(len - 1).max(0) as usize]);
    if i18n::farsi() { i18n::digits(&text) } else { text }
}

/// The sign of the battery at this charge.
fn battery(percent: u8, plugged: bool) -> char {
    let step = (percent as u32 + 5) / 10;
    char::from_u32(if plugged { 0xEBAB } else { 0xEBA0 } + step.min(10)).unwrap_or('\u{E83F}')
}

fn time_left(seconds: f64) -> String {
    clock(seconds.ceil())
}

// --- The line and the pill ---

fn line_look(ui: &Ui, facts: &Facts, rect: Rect) {
    let (share, color) = match facts.acts().first() {
        Some(Act::Song) => (facts.song.as_ref().and_then(Song::share), facts.song.as_ref().and_then(|s| s.tint).unwrap_or(INK)),
        Some(Act::Loads) => (facts.loads.share, LOAD),
        Some(Act::Packs) => (Some(facts.packs.share), PACK),
        Some(Act::Timer) => (facts.timer.as_ref().map(|t| t.share()), TIME),
        _ => (None, INK),
    };
    let round = rect.height() / 2.0;
    // Seen on a light title bar and on a dark one.
    ui.painter().rect_filled(rect, round, Color32::from_gray(96));
    ui.painter().rect_stroke(rect, round, Stroke::new(0.8, Color32::from_black_alpha(150)), StrokeKind::Outside);
    if let Some(share) = share {
        ui.painter().rect_filled(ui::filled(rect, (rect.width() * share).max(rect.height())), round, color);
    }
}

fn rest_width(ui: &Ui, facts: &Facts, act: Option<Act>) -> f32 {
    let width = |words: &Words, strong| width_of(ui, words, 13.0, strong);
    match act {
        // Cover, title, beats.
        Some(Act::Song) => 6.0 + 22.0 + 9.0 + facts.song.as_ref().map_or(0.0, |s| width(&Words::Name(s.title.clone()), true)).min(170.0) + 11.0 + 14.0 + 13.0,
        Some(Act::Loads) if facts.loads.running > 1 => 6.0 + circles_width(ui, facts, 5) + 10.0 + width(&pace(facts.loads.down, facts.loads.looking), false) + 14.0,
        Some(Act::Loads) => 6.0 + 22.0 + 9.0 + width(&loads_words(facts), true) + 10.0 + width(&pace(facts.loads.down, facts.loads.looking), false) + 14.0,
        Some(Act::Packs) => 6.0 + 22.0 + 9.0 + width(&percent(facts.packs.share), true) + 10.0 + width(&Words::ours(facts.packs.what.clone()), false) + 14.0,
        // As wide as its widest figures, so that it does not tremble while it counts.
        Some(Act::Timer) => 6.0 + 22.0 + 9.0 + facts.timer.as_ref().map_or(0.0, |t| width(&Words::ours(time_left(t.left()).replace(|c: char| c.is_ascii_digit(), "0")), true)) + 14.0,
        Some(Act::Kept) => 12.0 + 18.0 + 8.0 + width(&Words::Ours(files(facts.kept.len())), true) + 14.0,
        None => 28.0 + width(&Words::Name(time_now()), true) + if facts.charge.percent.is_some() { 28.0 } else { 0.0 },
    }
}

fn files(count: usize) -> String {
    if count == 1 { "1 file".into() } else { format!("{count} files") }
}

fn speed(bytes: u64) -> Words {
    Words::Ours(format!("{}/s", size_text(bytes)))
}

/// How fast it comes, or that nobody gives it at the moment.
fn pace(bytes: u64, looking: bool) -> Words {
    if looking { Words::ours("Looking for people") } else { speed(bytes) }
}

/// How many files of a group are here.
fn count_of((here, all): (usize, usize)) -> Words {
    Words::Name(i18n::numerals(&format!("{here} / {all}")))
}

/// The files of the only thing that runs, when it is a group.
fn only_group(facts: &Facts) -> Option<(usize, usize)> {
    facts.loads.each.first().filter(|_| facts.loads.running == 1)?.files
}

fn loads_words(facts: &Facts) -> Words {
    if let Some(files) = only_group(facts) {
        return count_of(files);
    }
    match facts.loads.share {
        Some(share) => percent(share),
        None => Words::Ours(files(facts.loads.running)),
    }
}

/// The width of a circle for each download, of which at most `most` are shown.
fn circles_width(ui: &Ui, facts: &Facts, most: usize) -> f32 {
    let shown = facts.loads.each.len().min(most);
    let more = facts.loads.running - shown;
    let rest = if more > 0 { 5.0 + width_of(ui, &further(more), 12.5, true) + 2.0 } else { 0.0 };
    (shown as f32 * CIRCLE - 4.0).max(0.0) + rest
}

/// From the start of one circle to that of the next.
const CIRCLE: f32 = 26.0;

fn further(more: usize) -> Words {
    Words::Name(i18n::numerals(&format!("+{more}")))
}

fn circles(ui: &Ui, facts: &Facts, rect: Rect, most: usize) {
    let y = rect.center().y;
    let shown = facts.loads.each.len().min(most);
    for (i, load) in facts.loads.each.iter().take(shown).enumerate() {
        let middle = pos2(part(rect, i as f32 * CIRCLE, CIRCLE - 4.0).center().x, y);
        ring(ui, middle, 9.0, 2.4, load.share.unwrap_or(0.0), LOAD);
        glyph(ui, middle, '\u{E74B}', 8.0, INK);
    }
    let more = facts.loads.running - shown;
    if more > 0 {
        let from = shown as f32 * CIRCLE + 1.0;
        line_at(ui, part(rect, from, rect.width() - from), y, &further(more), 12.5, true, MUTED);
    }
}

fn rest_look(ui: &Ui, facts: &Facts, act: Option<Act>, rect: Rect) {
    let y = rect.center().y;
    let sign = pos2(part(rect, 6.0, 22.0).center().x, y);
    let text = part(rect, 37.0, rect.width() - 37.0 - 13.0);
    match act {
        Some(Act::Song) => {
            let Some(song) = &facts.song else { return };
            line_at(ui, part(text, 0.0, text.width() - 24.0), y, &Words::Name(song.title.clone()), 13.0, true, INK);
            let beat = part(rect, rect.width() - 13.0 - 14.0, 14.0);
            fluent::beat(ui, Rect::from_center_size(beat.center(), vec2(14.0, 12.0)), song.playing, song.tint.unwrap_or(INK));
        }
        Some(Act::Loads) if facts.loads.running > 1 => {
            circles(ui, facts, part(rect, 6.0, rect.width() - 6.0), 5);
            far_at(ui, text, y, &pace(facts.loads.down, facts.loads.looking), 13.0, false, MUTED);
        }
        Some(Act::Loads) => {
            ring(ui, sign, 9.0, 2.4, facts.loads.share.unwrap_or(0.0), LOAD);
            glyph(ui, sign, '\u{E74B}', 8.0, INK);
            line_at(ui, text, y, &loads_words(facts), 13.0, true, INK);
            far_at(ui, text, y, &pace(facts.loads.down, facts.loads.looking), 13.0, false, MUTED);
        }
        Some(Act::Packs) => {
            ring(ui, sign, 9.0, 2.4, facts.packs.share, PACK);
            glyph(ui, sign, ARCHIVE, 8.0, INK);
            line_at(ui, text, y, &percent(facts.packs.share), 13.0, true, INK);
            far_at(ui, text, y, &Words::ours(facts.packs.what.clone()), 13.0, false, MUTED);
        }
        Some(Act::Timer) => {
            let Some(timer) = &facts.timer else { return };
            ring(ui, sign, 9.0, 2.4, timer.share(), TIME);
            line_at(ui, text, y, &Words::ours(time_left(timer.left())), 13.0, true, if timer.runs() { INK } else { MUTED });
        }
        Some(Act::Kept) => {
            glyph(ui, pos2(part(rect, 12.0, 18.0).center().x, y), KEEP, 15.0, INK);
            line_at(ui, part(rect, 38.0, rect.width() - 38.0), y, &Words::Ours(files(facts.kept.len())), 13.0, true, INK);
        }
        None => {
            let inner = rect.shrink2(vec2(14.0, 0.0));
            line_at(ui, inner, y, &Words::Name(time_now()), 13.0, true, INK);
            if let Some(percent) = facts.charge.percent {
                let color = if facts.charge.plugged { GOOD } else if percent <= 15 { BAD } else { MUTED };
                glyph(ui, pos2(part(inner, inner.width() - 20.0, 20.0).center().x, y), battery(percent, facts.charge.plugged), 17.0, color);
            }
        }
    }
}

// --- What just happened ---

/// The sign, its colour, what happened, and more about it.
fn telling(facts: &Facts, news: &News) -> (char, Color32, Words, Words) {
    let left = |p: &u8| Words::Ours(format!("{p}% charged"));
    // Several without a name in common have only their number.
    let own = |name: &String, what: String| if name.is_empty() { Words::Ours(what) } else { Words::Name(name.clone()) };
    let more = |name: &String, what: String| if name.is_empty() { Words::ours("") } else { Words::Ours(what) };
    match news {
        News::Song => {
            let (title, artist) = facts.song.as_ref().map(|s| (s.title.clone(), s.artist.clone())).unwrap_or_default();
            (' ', INK, Words::Name(title), Words::Name(artist))
        }
        News::Finished(name, _, 1) => ('\u{E73E}', GOOD, Words::Name(name.clone()), Words::ours("Download finished")),
        News::Failed(name, 1) => ('\u{E783}', BAD, Words::Name(name.clone()), Words::ours("The download stopped")),
        News::Finished(name, _, n) => ('\u{E73E}', GOOD, own(name, format!("{n} files downloaded")), more(name, format!("{n} files downloaded"))),
        News::Failed(name, n) => ('\u{E783}', BAD, own(name, format!("{n} downloads stopped")), more(name, format!("{n} downloads stopped"))),
        News::Packed(what, name, _) => ('\u{E73E}', GOOD, Words::Name(name.clone()), Words::ours(what.clone())),
        News::Plugged(p) => ('\u{E945}', GOOD, Words::ours("Charging"), left(p)),
        News::Unplugged(p) => (battery(*p, false), INK, Words::ours("On battery"), left(p)),
        News::Low(p) => (battery(*p, false), WARN, Words::ours("The battery is almost empty"), left(p)),
        News::Volume(..) => (' ', INK, Words::ours(""), Words::ours("")),
        News::TimeUp => ('\u{EA8F}', TIME, Words::ours("Time is up"), Words::Name(time_now())),
        News::Kept(n) => (KEEP, LOAD, Words::Ours(format!("{} kept here", files(*n))), Words::ours("Open the Island to take them out")),
    }
}

/// How much room the buttons of the news need.
fn ends(news: &News) -> f32 {
    match news {
        News::TimeUp => 92.0,
        News::Failed(..) => 44.0,
        News::Finished(..) | News::Packed(..) => 44.0,
        News::Song => 40.0,
        _ => 0.0,
    }
}

fn peek_width(ui: &Ui, facts: &Facts, news: &News) -> f32 {
    if matches!(news, News::Volume(..)) {
        return 280.0;
    }
    let (_, _, title, note) = telling(facts, news);
    let words = width_of(ui, &title, 14.5, true).max(width_of(ui, &note, 12.5, false));
    (64.0 + words + 22.0 + ends(news)).clamp(220.0, 372.0)
}

fn peek_look(ui: &Ui, facts: &Facts, news: &News, rect: Rect, done: &mut Vec<Do>) {
    if let News::Volume(level, muted) = news {
        return level_bar(ui, rect.shrink2(vec2(20.0, 0.0)), *level, *muted);
    }
    let (sign, color, title, note) = telling(facts, news);
    let y = rect.center().y;
    // Below the buttons, which get their clicks first.
    let whole = ui.interact(rect, ui.scope_id().with("news"), Sense::click());
    if sign != ' ' {
        let middle = pos2(part(rect, 10.0, 40.0).center().x, y);
        ui.painter().circle_filled(middle, 20.0, mix(Color32::BLACK, color, 0.24));
        glyph(ui, middle, sign, 18.0, color);
    }
    let text = part(rect, 62.0, rect.width() - 62.0 - 20.0 - ends(news));
    if note.is_empty() {
        line_at(ui, text, y, &title, 14.5, true, INK);
    } else {
        line_at(ui, text, y - 9.5, &title, 14.5, true, INK);
        line_at(ui, text, y + 10.5, &note, 12.5, false, MUTED);
    }
    let end = |from: f32| pos2(part(rect, rect.width() - from - 16.0, 32.0).center().x, y);
    match news {
        News::Song => {
            let song = facts.song.as_ref();
            let at = Rect::from_center_size(end(40.0), vec2(18.0, 15.0));
            fluent::beat(ui, at, song.is_some_and(|s| s.playing), song.and_then(|s| s.tint).unwrap_or(INK));
        }
        News::TimeUp => {
            if button(ui, end(76.0), 18.0, '\u{E710}', 14.0, "again") {
                done.extend([Do::Dismiss, Do::Time(300.0)]);
                return;
            }
            if button(ui, end(34.0), 18.0, '\u{E711}', 14.0, "stop") {
                done.push(Do::Dismiss);
                return;
            }
        }
        News::Failed(..) if button(ui, end(34.0), 18.0, '\u{E711}', 13.0, "close") => {
            done.push(Do::Dismiss);
            return;
        }
        News::Finished(..) | News::Packed(..) => glyph(ui, end(32.0), '\u{E838}', 17.0, MUTED),
        _ => {}
    }
    let acts = matches!(news, News::Finished(..) | News::Packed(..) | News::Failed(..));
    if acts && whole.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if whole.clicked() {
        match news {
            News::Finished(_, file, _) | News::Packed(_, _, file) => done.extend([Do::Dismiss, Do::Show(file.clone())]),
            News::Failed(..) => done.extend([Do::Dismiss, Do::Page("downloads")]),
            _ => {}
        }
    }
}

// --- The parts of the open Island ---

fn song_part(ui: &Ui, song: &Song, rect: Rect, done: &mut Vec<Do>) {
    use super::media::Press;
    let tint = song.tint.unwrap_or(INK);
    let top = Rect::from_min_size(rect.min, vec2(rect.width(), 104.0));
    let text = part(top, PAD + 68.0 + 15.0, rect.width() - 2.0 * PAD - 68.0 - 15.0);
    let words = part(text, 0.0, text.width() - 32.0);
    if let Some(page) = song.own {
        let response = ui.interact(top, ui.scope_id().with("song"), Sense::click());
        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if response.clicked() {
            done.push(Do::Page(page));
        }
    }
    let middle = rect.top() + PAD + 34.0;
    let off = if song.artist.is_empty() { 0.0 } else { 12.0 };
    line_at(ui, words, middle - off, &Words::Name(song.title.clone()), 17.0, true, INK);
    if off > 0.0 {
        line_at(ui, words, middle + 12.0, &Words::Name(song.artist.clone()), 13.5, false, MUTED);
    }
    let beat = part(text, text.width() - 18.0, 18.0);
    fluent::beat(ui, Rect::from_center_size(pos2(beat.center().x, middle), vec2(18.0, 16.0)), song.playing, tint);

    // Time runs from left to right in every language, and so do the buttons.
    let y = rect.top() + 110.0;
    let inner = rect.shrink2(vec2(PAD, 0.0));
    let now = song.now();
    if song.length > 0.0 {
        let bar = Rect::from_center_size(pos2(rect.center().x, y), vec2(inner.width() - 96.0, 6.0));
        let response = ui.interact(bar.expand2(vec2(4.0, 11.0)), ui.scope_id().with("seek"), if song.seek { Sense::click_and_drag() } else { Sense::hover() });
        let lit = ui.ctx().animate_bool_with_time(response.id, song.seek && (response.hovered() || response.dragged()), 0.12);
        let held = response.interact_pointer_pos().map(|p| ((p.x - bar.left()) / bar.width()).clamp(0.0, 1.0));
        let share = held.unwrap_or((now / song.length) as f32);
        let bar = bar.expand2(vec2(0.0, lit));
        let round = bar.height() / 2.0;
        ui.painter().rect_filled(bar, round, INK.gamma_multiply(0.2));
        ui.painter().rect_filled(bar.with_max_x(bar.left() + (bar.width() * share).max(bar.height())), round, tint);
        let shown = share as f64 * song.length;
        ui::centered(ui, pos2(inner.left() + 20.0, y), &clock(shown), 11.5, false, MUTED);
        ui::centered(ui, pos2(inner.right() - 20.0, y), &clock(song.length), 11.5, false, MUTED);
        if song.seek && (response.clicked() || response.drag_stopped()) {
            done.push(Do::Song(Press::To(shown)));
        }
    }
    let y = rect.top() + 148.0;
    let middle = rect.center().x;
    let side = |x: f32, symbol: char, on: bool, name: &str| {
        if on {
            button(ui, pos2(middle + x, y), 21.0, symbol, 18.0, name)
        } else {
            glyph(ui, pos2(middle + x, y), symbol, 18.0, INK.gamma_multiply(0.3));
            false
        }
    };
    if side(-62.0, '\u{F8AC}', song.back, "back") {
        done.push(Do::Song(Press::Back));
    }
    if side(62.0, '\u{F8AD}', song.next, "next") {
        done.push(Do::Song(Press::Next));
    }
    // There is more than one: this goes to the next, and says how many there are.
    if song.others > 0 {
        let at = middle + 124.0;
        if side(124.0, '\u{E8AB}', true, "other") {
            done.push(Do::Song(Press::Other));
        }
        ui.painter().circle_filled(pos2(at + 13.0, y - 12.0), 7.5, tint);
        ui::centered(ui, pos2(at + 13.0, y - 12.0), &(song.others + 1).to_string(), 10.0, true, Color32::BLACK);
    }
    let play = ui.interact(Rect::from_center_size(pos2(middle, y), Vec2::splat(46.0)), ui.scope_id().with("play"), Sense::click());
    let radius = if play.is_pointer_button_down_on() { 21.5 } else { 23.0 };
    let lit = ui.ctx().animate_bool_with_time(play.id, play.hovered(), 0.12);
    if play.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    ui.painter().circle_filled(pos2(middle, y), radius, mix(INK, tint, 0.25 * lit));
    let (symbol, nudge) = if song.playing { ('\u{F8AE}', 0.0) } else { ('\u{F5B0}', 1.0) };
    glyph(ui, pos2(middle + nudge, y), symbol, 18.0, Color32::BLACK);
    if play.clicked() {
        done.push(Do::Song(Press::Play));
    }
}

/// Without a song: the time, the day and the battery.
fn head_part(ui: &Ui, facts: &Facts, rect: Rect) {
    let inner = rect.shrink2(vec2(PAD + 4.0, 0.0));
    line_at(ui, inner, rect.top() + 36.0, &Words::Name(time_now()), 34.0, true, INK);
    line_at(ui, inner, rect.top() + 68.0, &Words::Name(day_now()), 13.0, false, MUTED);
    if let Some(charge) = facts.charge.percent {
        let color = if facts.charge.plugged { GOOD } else if charge <= 15 { BAD } else { INK };
        let width = far_at(ui, inner, rect.top() + 36.0, &Words::Ours(format!("{charge}%")), 15.0, true, INK);
        let at = part(inner, inner.width() - width - 34.0, 28.0);
        glyph(ui, pos2(at.center().x, rect.top() + 36.0), battery(charge, facts.charge.plugged), 24.0, color);
        let word = if facts.charge.plugged { "Charging" } else { "On battery" };
        far_at(ui, inner, rect.top() + 68.0, &Words::ours(word), 13.0, false, MUTED);
    }
}

fn loads_part(ui: &Ui, facts: &Facts, rect: Rect, done: &mut Vec<Do>) {
    divide(ui, rect);
    let loads = &facts.loads;
    let whole = ui.interact(rect.shrink2(vec2(8.0, 4.0)), ui.scope_id().with("loads"), Sense::click());
    if whole.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let (shown, more) = loads_lines(facts);
    let mut top = rect.top() + ROW;
    let mut below = || {
        top += LOAD_ROW;
        top - LOAD_ROW / 2.0 - 2.0
    };
    // The unit is a whole phrase in Farsi.
    let speeds = if i18n::rtl() || loads.each.iter().take(shown).any(|l| l.looking) { 118.0 } else { 78.0 };
    for load in loads.each.iter().take(shown) {
        let y = below();
        ring(ui, pos2(part(rect, PAD, 36.0).center().x, y), 9.0, 2.4, load.share.unwrap_or(0.0), LOAD);
        let line = part(rect, PAD + 50.0, rect.width() - 2.0 * PAD - 50.0);
        far_at(ui, line, y, &pace(load.down, load.looking), 12.5, false, MUTED);
        if let Some(words) = load.files.map(count_of).or(load.share.map(percent)) {
            far_at(ui, part(line, 0.0, line.width() - speeds), y, &words, 12.5, false, INK);
        }
        line_at(ui, part(line, 0.0, line.width() - speeds - if load.files.is_some() { 74.0 } else { 44.0 }), y, &Words::Name(load.name.clone()), 13.0, false, INK);
    }
    if more > 0 {
        line_at(ui, part(rect, PAD + 50.0, 200.0), below(), &Words::Ours(format!("and {more} more")), 12.5, false, MUTED);
    }
    let rect = rect.with_max_y(rect.top() + ROW);
    let y = rect.center().y;
    let sign = pos2(part(rect, PAD, 36.0).center().x, y);
    ring(ui, sign, 16.0, 3.4, loads.share.unwrap_or(0.0), LOAD);
    glyph(ui, sign, '\u{E74B}', 13.0, INK);
    let text = part(rect, PAD + 50.0, rect.width() - 2.0 * PAD - 50.0 - 48.0);
    let title = if loads.running > 1 { Words::Ours(format!("{} downloads run", loads.running)) } else { Words::Name(loads.name.clone()) };
    line_at(ui, text, y - 9.5, &title, 14.0, true, INK);
    if loads.running == 0 {
        line_at(ui, text, y + 10.5, &Words::ours("Paused"), 12.5, false, MUTED);
    } else {
        let mut from = 0.0;
        let mut add = |words: Words, color: Color32| {
            let at = line_at(ui, part(text, from, (text.width() - from).max(1.0)), y + 10.5, &words, 12.5, false, color);
            from += at.width() + 12.0;
        };
        if let Some(words) = only_group(facts).map(count_of).or(loads.share.map(percent)) {
            add(words, INK);
        }
        add(pace(loads.down, loads.looking), MUTED);
        if let Some(left) = loads.left {
            add(Words::Ours(format!("{} left", clock(left as f64))), MUTED);
        }
    }
    let end = pos2(part(rect, rect.width() - PAD - 36.0, 36.0).center().x, y);
    if loads.running > 0 {
        if button(ui, end, 18.0, '\u{F8AE}', 14.0, "pause loads") {
            return done.push(Do::PauseLoads);
        }
    } else if button(ui, end, 18.0, '\u{F5B0}', 14.0, "go on") {
        return done.push(Do::GoOnLoads);
    }
    if whole.clicked() {
        done.push(Do::Page("downloads"));
    }
}

fn packs_part(ui: &Ui, facts: &Facts, rect: Rect, done: &mut Vec<Do>) {
    divide(ui, rect);
    let packs = &facts.packs;
    let whole = ui.interact(rect.shrink2(vec2(8.0, 4.0)), ui.scope_id().with("packs"), Sense::click());
    if whole.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let y = rect.center().y;
    let sign = pos2(part(rect, PAD, 36.0).center().x, y);
    ring(ui, sign, 16.0, 3.4, packs.share, PACK);
    glyph(ui, sign, ARCHIVE, 13.0, INK);
    let text = part(rect, PAD + 50.0, rect.width() - 2.0 * PAD - 50.0 - 48.0);
    line_at(ui, text, y - 9.5, &Words::Name(packs.name.clone()), 14.0, true, INK);
    let mut from = 0.0;
    let mut add = |words: Words, color: Color32| {
        let at = line_at(ui, part(text, from, (text.width() - from).max(1.0)), y + 10.5, &words, 12.5, false, color);
        from += at.width() + 12.0;
    };
    if packs.paused {
        add(Words::ours("Paused"), MUTED);
    } else {
        add(percent(packs.share), INK);
        add(Words::ours(packs.what.clone()), MUTED);
        if let Some(bytes) = packs.speed.filter(|s| *s > 0) {
            add(speed(bytes), MUTED);
        }
        if let Some(left) = packs.left {
            add(Words::Ours(format!("{} left", clock(left as f64))), MUTED);
        }
    }
    if packs.count > 1 {
        add(further(packs.count - 1), MUTED);
    }
    let end = pos2(part(rect, rect.width() - PAD - 36.0, 36.0).center().x, y);
    if !packs.paused {
        if button(ui, end, 18.0, '\u{F8AE}', 14.0, "pause packs") {
            return done.push(Do::PausePacks);
        }
    } else if button(ui, end, 18.0, '\u{F5B0}', 14.0, "go on packs") {
        return done.push(Do::GoOnPacks);
    }
    if whole.clicked() {
        done.push(Do::Page("archives"));
    }
}

fn timer_part(ui: &Ui, timer: &super::state::Timer, rect: Rect, done: &mut Vec<Do>) {
    divide(ui, rect);
    let y = rect.center().y;
    let sign = pos2(part(rect, PAD, 36.0).center().x, y);
    ring(ui, sign, 16.0, 3.4, timer.share(), TIME);
    glyph(ui, sign, '\u{E916}', 14.0, INK);
    let text = part(rect, PAD + 50.0, 130.0);
    line_at(ui, text, y, &Words::ours(time_left(timer.left())), 24.0, true, if timer.runs() { TIME } else { MUTED });
    let at = |i: f32| pos2(part(rect, rect.width() - PAD - 36.0 - i * 42.0, 36.0).center().x, y);
    if button(ui, at(0.0), 18.0, '\u{E711}', 13.0, "end timer") {
        done.push(Do::StopTime);
    }
    let symbol = if timer.runs() { '\u{F8AE}' } else { '\u{F5B0}' };
    if button(ui, at(1.0), 18.0, symbol, 14.0, "hold timer") {
        done.push(Do::ToggleTime);
    }
    let more = ui.interact(Rect::from_center_size(at(2.0), Vec2::splat(36.0)), ui.scope_id().with("more time"), Sense::click());
    disc(ui, at(2.0), 18.0, &more, 0.0);
    ui::centered(ui, at(2.0), &i18n::whole("+1"), 13.0, true, INK);
    if more.clicked() {
        done.push(Do::MoreTime(60.0));
    }
}

// --- Something is dragged over it ---

fn drop_look(ui: &Ui, dragged: &Dragged, rect: Rect) {
    let inner = rect.shrink(12.0);
    let gap = 8.0;
    let each = (inner.width() - gap * (dragged.what.len() as f32 - 1.0)) / dragged.what.len().max(1) as f32;
    for (i, target) in dragged.what.iter().enumerate() {
        let place = part(inner, i as f32 * (each + gap), each);
        let (symbol, name, color) = match target {
            Target::Play => ('\u{F5B0}', "Play", GOOD),
            Target::Download => ('\u{E896}', "Download", LOAD),
            Target::Keep => (KEEP, "Keep here", TIME),
        };
        let lit = ui.ctx().animate_bool_with_time(ui.scope_id().with(name), dragged.over == Some(*target), 0.12);
        ui.painter().rect_filled(place, 21.0, mix(Color32::from_gray(26), mix(Color32::BLACK, color, 0.36), lit));
        ui.painter().rect_stroke(place, 21.0, Stroke::new(1.0 + lit, mix(Color32::from_gray(58), color, lit)), StrokeKind::Inside);
        glyph(ui, place.center() - vec2(0.0, 14.0), symbol, 24.0 + 3.0 * lit, mix(Color32::from_gray(225), color, lit));
        ui::centered(ui, place.center() + vec2(0.0, 24.0), name, 13.5, true, INK);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_half_of_the_day_stands_where_people_expect_it() {
        let of = |language, text: &str| time_in(language, text.to_owned());
        assert_eq!(of(Language::Japanese, "6:45 PM"), "午後6:45");
        assert_eq!(of(Language::Chinese, "6:45\u{202F}AM"), "上午6:45");
        assert_eq!(of(Language::Korean, "6:45 PM"), "오후 6:45");
        assert_eq!(of(Language::Arabic, "6:45 PM"), "6:45 م");
        assert_eq!([of(Language::Japanese, "18:45"), of(Language::German, "6:45 PM")], ["18:45", "6:45 PM"]);
    }

    #[test]
    fn the_open_island_stays_on_its_stage() {
        use super::super::state::{Load, Loads, Timer};
        let made = super::super::window::made_up().into_iter().find_map(|(_, f)| f.song);
        for n in [0, 1, 2, 5, 9, 60] {
            for (song, kept, timer) in [(false, false, false), (true, false, false), (true, true, true)] {
                let facts = Facts {
                    loads: Loads { running: n, each: vec![Load::default(); n.min(20)], ..Default::default() },
                    song: made.clone().filter(|_| song),
                    kept: if kept { vec![PathBuf::new()] } else { Vec::new() },
                    timer: timer.then(|| Timer::new(9.0)),
                    packs: super::super::Packs { count: kept as usize, ..Default::default() },
                    ..Default::default()
                };
                assert!(TOP + open_height(&facts) + SHADE <= STAGE.y, "{n} {song} {kept}: {}", open_height(&facts));
                let (shown, more) = loads_lines(&facts);
                assert_eq!(shown + more, if n < 2 { 0 } else { n });
                assert!(shown >= n.min(3) || n < 2, "{n}: {shown}");
            }
        }
    }

    #[test]
    fn a_spring_arrives_and_stops() {
        for (quick, calm) in [(0.36, 0.74), (0.27, 0.95)] {
            let mut s = Spring { at: 34.0, to: 300.0, speed: 0.0 };
            let (mut most, mut steps) = (0f32, 0);
            while s.moves() {
                s.step(1.0 / 60.0, quick, calm);
                most = most.max(s.at);
                steps += 1;
                assert!(steps < 80, "still at {}", s.at);
            }
            // A little too far is what makes it lively. More would look broken.
            assert!(most < 300.0 + 266.0 * 0.05, "{most}");
        }
        // A long pause between two pictures must not throw it off.
        let mut s = Spring { at: 0.0, to: 100.0, speed: 0.0 };
        s.step(0.05, 0.27, 0.95);
        assert!(s.at > 0.0 && s.at < 100.0);
    }
}
