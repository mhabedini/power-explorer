//! One picture, as large as fits, that can be made larger, moved and turned. The Viewer, the preview beside a
//! list and the quick look all show it with this. Nothing here changes a file.

use crate::ui;
use crate::viewer::kind::Kind;
use crate::viewer::picture::Head;
use crate::viewer::worker::{Part, Play, Run, Wish};
use crate::viewer::Trouble;
use eframe::egui::{self, Color32, Context, Mesh, Pos2, Rect, Sense, TextureHandle, TextureOptions, Ui, Vec2, epaint::Vertex, pos2, vec2};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
struct Of {
    file: PathBuf,
    /// When it was changed, so that another version of it is read anew.
    time: u64,
    page: Option<u32>,
}

struct Reading {
    of: Of,
    most: u32,
    run: Run,
}

struct Shown {
    of: Of,
    head: Head,
    /// Where each part goes, as a share of the picture, and what of it is drawn.
    parts: Vec<(Rect, Rect, TextureHandle)>,
    /// More of it than this is not to be had.
    all: bool,
}

/// A picture that moves.
struct Moving {
    play: Play,
    now: Option<TextureHandle>,
    until: Instant,
}

/// How a picture is looked at.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
struct Look {
    /// Points of the screen for one of the picture. `None`: as large as fits.
    zoom: Option<f32>,
    /// From the middle of the stage to that of the picture.
    away: Vec2,
    /// Quarters of a turn to the right, and after that changed left for right.
    turns: u8,
    mirrored: bool,
}

impl Look {
    /// Where a point goes, both from the middle of the picture.
    fn turn(&self, p: Vec2) -> Vec2 {
        let p = match self.turns {
            1 => vec2(-p.y, p.x),
            2 => -p,
            3 => vec2(p.y, -p.x),
            _ => p,
        };
        if self.mirrored { vec2(-p.x, p.y) } else { p }
    }

    fn size(&self, of: Vec2) -> Vec2 {
        if self.turns % 2 == 1 { vec2(of.y, of.x) } else { of }
    }

    /// Larger or smaller, while what is under `at` stays there. `at` is from the middle of the stage.
    fn zoom_to(&mut self, new: f32, old: f32, at: Vec2, fits: f32) {
        const LARGEST: f32 = 64.0;
        let least = fits.min(1.0);
        if new <= least * 1.001 {
            (self.zoom, self.away) = (if fits <= 1.0 { None } else { Some(least) }, Vec2::ZERO);
            return;
        }
        let new = new.min(LARGEST);
        self.away = at - (at - self.away) * new / old;
        self.zoom = Some(new);
    }

    /// The picture does not leave the stage, and stays in the middle where it is smaller.
    fn hold(&mut self, size: Vec2, stage: Vec2) {
        let room = ((size - stage) / 2.0).max(Vec2::ZERO);
        self.away = self.away.clamp(-room, room);
    }
}

#[derive(Default)]
pub struct Stage {
    of: Option<Of>,
    since: Option<Instant>,
    shown: Option<Shown>,
    reading: Option<Reading>,
    /// The one that is likely to be wanted next.
    ahead: Option<Reading>,
    trouble: Option<Trouble>,
    look: Look,
    moving: Option<Moving>,
    pub paused: bool,
    /// How large it was asked for last, and since when, as a window that is made larger asks often.
    asked: Option<(u32, Instant)>,
    /// What was drawn last: one point of the picture in points of the screen, and that when it fits.
    drawn: Option<(f32, f32)>,
}

/// How long the last picture stays while the next one is read.
const STAY: Duration = Duration::from_millis(300);

impl Stage {
    pub fn open(&mut self, file: &Path, time: u64) {
        if self.of.as_ref().is_some_and(|o| o.file == file && o.time == time) {
            return;
        }
        self.begin(Of { file: file.into(), time, page: None });
        self.look = Look::default();
    }

    fn begin(&mut self, of: Of) {
        self.reading = self.ahead.take_if(|a| a.of == of);
        (self.of, self.since, self.trouble, self.moving, self.asked) = (Some(of), Some(Instant::now()), None, None, None);
        self.paused = false;
    }

    pub fn close(&mut self) {
        *self = Self::default();
    }

    pub fn file(&self) -> Option<&Path> {
        Some(&self.of.as_ref()?.file)
    }

    pub fn head(&self) -> Option<&Head> {
        let shown = self.shown.as_ref()?;
        (Some(&shown.of) == self.of.as_ref()).then_some(&shown.head)
    }

    pub fn trouble(&self) -> Option<&Trouble> {
        self.trouble.as_ref()
    }

    /// Nothing is on its way.
    pub fn is_ready(&self) -> bool {
        self.trouble.is_some() || self.head().is_some() && self.reading.is_none()
    }

    pub fn moves(&self) -> bool {
        self.head().is_some_and(|h| h.moves)
    }

    pub fn page(&mut self, page: u32) {
        if let (Some(head), Some(of)) = (self.head(), self.of.clone())
            && page < head.pages
            && page != head.page
        {
            self.begin(Of { page: Some(page), ..of });
        }
    }

    /// 1 is one point of the picture on one of the screen.
    pub fn zoom(&self) -> Option<f32> {
        self.drawn.map(|d| d.0)
    }

    pub fn fits(&self) -> bool {
        self.look.zoom.is_none()
    }

    pub fn zoom_by(&mut self, by: f32) {
        if let Some((now, fits)) = self.drawn {
            self.look.zoom_to(now * by, now, Vec2::ZERO, fits);
        }
    }

    pub fn fit(&mut self) {
        (self.look.zoom, self.look.away) = (None, Vec2::ZERO);
    }

    pub fn whole(&mut self) {
        (self.look.zoom, self.look.away) = (Some(1.0), Vec2::ZERO);
    }

    pub fn turn(&mut self, right: bool) {
        // As seen, so the other way round when left and right have changed places.
        self.look.turns = (self.look.turns + if right == self.look.mirrored { 3 } else { 1 }) % 4;
        self.look.away = Vec2::ZERO;
    }

    pub fn mirror(&mut self) {
        self.look.mirrored = !self.look.mirrored;
        self.look.away.x = -self.look.away.x;
    }

    /// Reads another one meanwhile, as soon as this one is there.
    pub fn prepare(&mut self, ctx: &Context, file: &Path, time: u64) {
        if !self.is_ready() || self.ahead.as_ref().is_some_and(|a| a.of.file == file) {
            return;
        }
        let Some((most, _)) = self.asked else { return };
        let of = Of { file: file.into(), time, page: None };
        self.ahead = Some(Reading { run: start(ctx, &of, most), of, most });
    }

    /// True when it was clicked twice. `wait` is for a list that the user goes through quickly: what is chosen only for a
    /// moment is not read.
    pub fn show(&mut self, ui: &mut Ui, rect: Rect, wait: Duration) -> bool {
        let ctx = ui.ctx().clone();
        let scale = ctx.pixels_per_point();
        let response = ui.interact(rect, ui.scope_id().with("stage"), Sense::click_and_drag());
        self.arrive(&ctx);
        self.ask(&ctx, rect.size() * scale, wait);
        if self.shown.as_ref().is_some_and(|s| Some(&s.of) != self.of.as_ref()) {
            // The one before, for a moment, so that nothing flickers.
            match self.since.map(|s| s.elapsed()) {
                Some(gone) if gone < STAY && self.trouble.is_none() => ctx.request_repaint_after(STAY - gone),
                _ => self.shown = None,
            }
        }
        let painter = ui.painter_at(rect);
        let Some(shown) = &self.shown else {
            self.drawn = None;
            match &self.trouble {
                Some(why) => {
                    let p = ui::c();
                    ui::glyph(ui, rect.center() - vec2(0.0, 34.0), '\u{E7BA}', 30.0, p.muted);
                    ui::centered_in(ui, rect.center() + vec2(0.0, 18.0), why.text(), 13.5, p.ink, (rect.width() - 24.0).min(420.0));
                }
                None if self.since.is_some_and(|s| s.elapsed() > STAY) => ui::spinner_at(ui, rect.center(), 28.0),
                None => ctx.request_repaint_after(STAY),
            }
            return response.double_clicked();
        };
        let full = vec2(shown.head.full[0] as f32, shown.head.full[1] as f32);
        let seen = self.look.size(full);
        // Counted in points of the screen as they are lit, whatever Windows makes larger.
        let stage = rect.size() * scale;
        let fits = (stage.x / seen.x).min(stage.y / seen.y);
        // A drawing has no size of its own that would matter.
        let fits = if shown.head.kind == Kind::Svg { fits } else { fits.min(1.0) };
        let now = self.look.zoom.unwrap_or(fits);
        if let Some(at) = ui.input(|i| i.pointer.hover_pos()).filter(|_| response.hovered()) {
            let (pinch, turned) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta().y));
            let by = pinch * (turned / 240.0).exp();
            if by != 1.0 {
                self.look.zoom_to(now * by, now, (at - rect.center()) * scale, fits);
            }
        }
        if response.dragged() {
            self.look.away += response.drag_delta() * scale;
        }
        let zoom = self.look.zoom.unwrap_or(fits);
        self.look.hold(seen * zoom, stage);
        self.drawn = Some((zoom, fits));
        if response.hovered() && (seen * zoom).x.max((seen * zoom).y / stage.y * stage.x) > stage.x + 1.0 {
            ctx.set_cursor_icon(if response.dragged() { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
        }

        // On whole points, or a picture in its own size would be blurred.
        let size = seen * zoom;
        let corner = ((rect.center().to_vec2() * scale + self.look.away - size / 2.0).round() + size / 2.0) / scale;
        let place = |share: Pos2| corner.to_pos2() + self.look.turn((share.to_vec2() - Vec2::splat(0.5)) * full) * zoom / scale;
        if !shown.head.opaque {
            let whole = Rect::from_center_size(corner.to_pos2(), size / scale).intersect(rect);
            painter.add(chequered(&ctx, whole));
        }
        let moving = step(&mut self.moving, &ctx, self.paused);
        match moving {
            Some(texture) => {
                painter.add(piece(&texture, UNIT, UNIT, &place));
            }
            None => {
                for (at, uv, texture) in &shown.parts {
                    painter.add(piece(texture, *at, *uv, &place));
                }
            }
        }
        response.double_clicked()
    }

    /// Takes what was read.
    fn arrive(&mut self, ctx: &Context) {
        let Some(answer) = self.reading.as_ref().and_then(|r| r.run.take()) else { return };
        let Some(Reading { of, most, .. }) = self.reading.take() else { return };
        match answer {
            Ok((head, parts)) => {
                let all = most == 0 || head.size == head.full && head.kind != Kind::Svg;
                let same = self.shown.as_ref().is_some_and(|s| s.of == of);
                if !same {
                    self.moving = head.moves.then(|| {
                        let (wish, wake) = (Wish { file: of.file.clone(), page: None, most: most.clamp(256, 2048) }, ctx.clone());
                        Moving { play: Play::start(wish, move || wake.request_repaint()), now: None, until: Instant::now() }
                    });
                }
                self.shown = Some(Shown { parts: textures(ctx, &head, parts), of, head, all });
            }
            // A larger copy of what is there already may be too much. Then this one has to do.
            Err(why) => match &mut self.shown {
                Some(shown) if shown.of == of => shown.all = true,
                _ => self.trouble = Some(why),
            },
        }
    }

    /// Asks for the picture, or for more of its points once they would be seen.
    fn ask(&mut self, ctx: &Context, stage: Vec2, wait: Duration) {
        let Some(of) = self.of.clone().filter(|_| self.trouble.is_none()) else { return };
        let mine = self.shown.as_ref().filter(|s| s.of == of);
        // Not a new size for each point that the window grows.
        let round = |n: f32| ((n / 256.0).ceil() as u32).max(1) * 256;
        let most = match mine {
            None => round(stage.x.max(stage.y)),
            Some(shown) => {
                let full = shown.head.full.map(|n| n as f32);
                let long = full[0].max(full[1]);
                let fits = self.drawn.map_or(1.0, |d| d.1);
                let need = long * self.look.zoom.unwrap_or(fits);
                let have = shown.head.size[0].max(shown.head.size[1]) as f32;
                if shown.all || need <= have * 1.02 {
                    return;
                }
                match shown.head.kind {
                    Kind::Svg => {
                        const MOST: u32 = 8192;
                        if have as u32 >= MOST {
                            return;
                        }
                        round(need * 1.2).min(MOST)
                    }
                    _ if need > long * 0.5 => 0,
                    _ => round(need * 1.2),
                }
            }
        };
        if self.reading.as_ref().is_some_and(|r| r.of == of && (mine.is_none() || r.most == most)) {
            return;
        }
        // While it still changes, nothing is read for it.
        const REST: Duration = Duration::from_millis(140);
        let pause = if mine.is_some() { REST } else { wait };
        let since = match self.asked {
            Some((m, since)) if m == most => since,
            _ => {
                let now = Instant::now();
                self.asked = Some((most, now));
                now
            }
        };
        if since.elapsed() < pause {
            return ctx.request_repaint_after(pause - since.elapsed());
        }
        self.reading = Some(Reading { run: start(ctx, &of, most), of, most });
    }
}

fn start(ctx: &Context, of: &Of, most: u32) -> Run {
    let wake = ctx.clone();
    let side = ctx.input(|i| i.raw.max_texture_side).unwrap_or(2048);
    Run::start(Wish { file: of.file.clone(), page: of.page, most }, side, move || wake.request_repaint())
}

const UNIT: Rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));

fn textures(ctx: &Context, head: &Head, parts: Vec<Part>) -> Vec<(Rect, Rect, TextureHandle)> {
    let [w, h] = head.size.map(|n| n as f32);
    // The points of something small are meant to be seen, those of a photo are not.
    const SMALL: u32 = 256;
    let how = if head.full[0].max(head.full[1]) <= SMALL && head.kind != Kind::Svg { TextureOptions { magnification: egui::TextureFilter::Nearest, ..TextureOptions::LINEAR } } else { TextureOptions::LINEAR };
    parts
        .into_iter()
        .map(|part| {
            let ([x, y], size) = (part.at.map(|n| n as f32), part.image.resolution().map(|n| n as f32));
            // Of the two points that neighbours share, each draws one.
            let inner = |at: f32, long: f32, whole: f32| (if at > 0.0 { 1.0 } else { 0.0 }, if at + long < whole { long - 1.0 } else { long });
            let ((left, right), (top, bottom)) = (inner(x, size[0], w), inner(y, size[1], h));
            let at = Rect::from_min_max(pos2((x + left) / w, (y + top) / h), pos2((x + right) / w, (y + bottom) / h));
            let uv = Rect::from_min_max(pos2(left / size[0], top / size[1]), pos2(right / size[0], bottom / size[1]));
            (at, uv, ctx.load_texture("picture", part.image, how))
        })
        .collect()
}

/// The picture of now of one that moves.
fn step(moving: &mut Option<Moving>, ctx: &Context, paused: bool) -> Option<TextureHandle> {
    let moving = moving.as_mut()?;
    let now = Instant::now();
    if !paused && now >= moving.until {
        match moving.play.next() {
            Some((image, wait)) => {
                match &mut moving.now {
                    Some(texture) if texture.resolution() == image.resolution() => texture.set(image, TextureOptions::LINEAR),
                    other => *other = Some(ctx.load_texture("moving picture", image, TextureOptions::LINEAR)),
                }
                // In step with the clock, unless it fell behind.
                const BEHIND: Duration = Duration::from_millis(200);
                let begun = if now.duration_since(moving.until) > BEHIND { now } else { moving.until };
                moving.until = begun + Duration::from_secs_f32(wait);
            }
            // It wakes the window when it comes.
            None => return moving.now.clone(),
        }
    }
    if !paused {
        ctx.request_repaint_after(moving.until.saturating_duration_since(Instant::now()));
    }
    moving.now.clone()
}

/// A part of the picture, turned as it is looked at.
fn piece(texture: &TextureHandle, at: Rect, uv: Rect, place: &impl Fn(Pos2) -> Pos2) -> Mesh {
    let mut mesh = Mesh::with_texture(texture.id());
    let corners = |r: Rect| [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()];
    mesh.vertices = corners(at).into_iter().zip(corners(uv)).map(|(at, uv)| Vertex { pos: place(at), uv, color: Color32::WHITE }).collect();
    mesh.indices = vec![0, 1, 2, 0, 2, 3];
    mesh
}

/// Stands for nothing, as in every program for pictures.
fn chequered(ctx: &Context, rect: Rect) -> Mesh {
    let dark = ui::c().dark;
    let id = egui::Id::unique(("chequered", dark));
    let texture = ctx.data(|d| d.get_temp::<TextureHandle>(id)).unwrap_or_else(|| {
        let [a, b] = if dark { [46, 58] } else { [255, 232] }.map(Color32::from_gray);
        let how = TextureOptions { wrap_mode: egui::TextureWrapMode::Repeat, ..TextureOptions::NEAREST };
        let made = ctx.load_texture("chequered", egui::ColorImage::new([2, 2], vec![a, b, b, a]), how);
        ctx.data_mut(|d| d.insert_temp(id, made.clone()));
        made
    });
    const FIELD: f32 = 16.0;
    let mut mesh = Mesh::with_texture(texture.id());
    mesh.add_rect_with_uv(rect, Rect::from_min_size(Pos2::ZERO, rect.size() / FIELD), Color32::WHITE);
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_turns_as_it_is_seen() {
        let mut stage = Stage::default();
        // The upper left corner of the picture.
        let corner = |s: &Stage| s.look.turn(vec2(-2.0, -1.0));
        stage.turn(true);
        assert_eq!(corner(&stage), vec2(1.0, -2.0), "to the upper right");
        assert_eq!(stage.look.size(vec2(4.0, 2.0)), vec2(2.0, 4.0));
        stage.mirror();
        assert_eq!(corner(&stage), vec2(-1.0, -2.0));
        stage.turn(true);
        assert_eq!(corner(&stage), vec2(2.0, -1.0), "to the right again, though it is mirrored");
        stage.turn(false);
        stage.mirror();
        stage.turn(false);
        assert_eq!(stage.look, Look::default());
    }

    #[test]
    fn what_is_pointed_at_stays_there() {
        let mut look = Look::default();
        let (at, stage, size) = (vec2(100.0, -50.0), vec2(800.0, 600.0), vec2(4000.0, 3000.0));
        look.zoom_to(0.4, 0.2, at, 0.2);
        look.hold(size * 0.4, stage);
        // The point under the pointer, in points of the picture from its middle.
        assert!(((at - look.away) / 0.4 - at / 0.2).length() < 0.01);
        // It cannot be pulled out of the window.
        look.away = vec2(9999.0, -9999.0);
        look.hold(size * 0.4, stage);
        assert_eq!(look.away, vec2(400.0, -300.0));
        look.zoom_to(0.1, 0.4, at, 0.2);
        assert_eq!((look.zoom, look.away), (None, Vec2::ZERO), "no smaller than what fits");
        // One that is smaller than the window, and a drawing, which fills it.
        look.zoom_to(3.0, 1.0, at, 1.0);
        look.hold(vec2(20.0, 20.0) * 3.0, stage);
        assert_eq!((look.zoom, look.away), (Some(3.0), Vec2::ZERO));
        look.zoom_to(0.5, 3.0, at, 10.0);
        assert_eq!(look.zoom, Some(1.0));
    }
}
