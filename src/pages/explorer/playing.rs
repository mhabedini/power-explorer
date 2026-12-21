//! A film or a song in the preview. Nothing of it is decoded before somebody presses play, and it is let go of
//! as soon as something else is chosen. Where it was left is the one place that the players know too.

use crate::explorer::list::Entry;
use crate::explorer::pictures::{self, About};
use crate::fluent::{self, Words, line, within};
use crate::i18n;
use crate::job::Later;
use crate::media::engine::{Engine, Gap};
use crate::media::library::is_audio;
use crate::media::memory::Memory;
use crate::media::tags::{self, Tags};
use crate::pages::player::clock;
use crate::{ui, win};
use eframe::egui::{self, Color32, Context, CursorIcon, Key, Layout, Modifiers, Rect, Sense, Ui, pos2, vec2};
use eframe::egui_wgpu::RenderState;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// How often the place is written down while it plays.
const NOTE_EVERY: Duration = Duration::from_secs(15);
const BAR: f32 = 28.0;
const BUTTONS: f32 = 40.0;

/// What it shares with the players.
#[derive(Clone, Default)]
pub struct Shared {
    pub gpu: Option<RenderState>,
    /// Where the players remember: the one for music, and the one for films.
    pub places: [Vec<PathBuf>; 2],
}

/// What is known of a file without playing it.
#[derive(Default)]
struct Known {
    about: About,
    tags: Tags,
    /// Where it was left the last time.
    left: Option<f64>,
}

struct Running {
    engine: Engine,
    memory: Option<Memory>,
    /// Its record in the memory.
    key: String,
    loaded: bool,
    /// Once it is loaded: go there, and play or not.
    go_to: Option<f64>,
    play: bool,
    audio: Option<u32>,
    noted: Instant,
    /// The place that was noted last.
    left_at: f64,
}

#[derive(Default)]
pub struct Small {
    shared: Shared,
    file: Option<(String, u64)>,
    known: Later<Known>,
    running: Option<Running>,
    /// Chosen on the bar before it played.
    wanted: Option<f64>,
    dragging: Option<f64>,
    muted: Option<bool>,
    trouble: Option<String>,
    /// It was in view since the last [`Small::end`].
    seen: bool,
    began: bool,
}

impl Running {
    fn new(ctx: &Context, shared: &Shared, path: &str) -> Result<Self, String> {
        let audio = is_audio(path);
        let engine = Engine::new(ctx, shared.gpu.clone().filter(|_| !audio))?;
        let places = &shared.places[usize::from(!audio)];
        let mut memory = (!places.is_empty()).then(|| Memory::load_from(places));
        let mut running = Self { engine, memory: None, key: String::new(), loaded: false, go_to: None, play: true, audio: None, noted: Instant::now(), left_at: 0.0 };
        if let Some(memory) = &mut memory {
            running.engine.set_volume(memory.volume);
            running.engine.set_even(memory.even);
            if memory.remember && let Some(seen) = memory.seen(path) {
                seen.video = !audio;
                (running.key, running.go_to, running.audio) = (seen.key.clone(), seen.resume_at(), seen.audio);
            }
        }
        running.left_at = running.go_to.unwrap_or(0.0);
        running.memory = memory;
        running.engine.open(path);
        Ok(running)
    }

    fn plays(&self) -> bool {
        if self.loaded { !self.engine.paused() && !self.engine.ended() } else { self.play }
    }

    /// Writes down where it is, for the players too.
    fn note(&mut self, shared: &Shared, path: &str, title: Option<&String>) {
        self.noted = Instant::now();
        let (position, duration) = (self.engine.time(), self.engine.duration().unwrap_or(0.0));
        if !self.loaded || (position - self.left_at).abs() <= 0.5 {
            return;
        }
        self.left_at = position;
        let Some(memory) = self.memory.as_mut().filter(|m| m.remember) else { return };
        let Some(seen) = memory.files.iter_mut().find(|s| s.is(&self.key)) else { return };
        seen.leave_at(position, duration);
        if let Some(title) = title {
            seen.title = title.clone();
        }
        memory.save_to(&shared.places[usize::from(!is_audio(path))]);
    }
}

fn know(path: &str, places: &[PathBuf]) -> Known {
    let left = (!places.is_empty()).then(|| Memory::load_from(places)).filter(|m| m.remember).and_then(|mut m| m.seen(path).and_then(|s| s.resume_at()));
    let (about, tags) = win::with_shell(|| (pictures::about(path), tags::tags(path)));
    Known { about, tags, left }
}

impl Small {
    pub fn share(&mut self, shared: Shared) {
        self.shared = shared;
    }

    /// Gets ready for a file. Only its ends are read, by which the players know it again.
    pub fn open(&mut self, ctx: &Context, entry: &Entry) {
        self.seen = true;
        if self.file.as_ref().is_some_and(|f| f.0 == entry.path && (f.1 == entry.time || self.running.is_some())) {
            return;
        }
        self.close();
        self.seen = true;
        self.file = Some((entry.path.clone(), entry.time));
        let (path, places) = (entry.path.clone(), self.shared.places[usize::from(!is_audio(&entry.path))].clone());
        self.known.look(ctx, move || know(&path, &places));
    }

    /// Notes the place, and lets go of the file and of all that it took.
    pub fn close(&mut self) {
        self.note();
        (self.file, self.known, self.running) = (None, Later::default(), None);
        (self.wanted, self.dragging, self.trouble) = (None, None, None);
        (self.seen, self.began) = (false, false);
    }

    /// After everything was drawn. What is no longer in view does not go on.
    pub fn end(&mut self) {
        if !std::mem::take(&mut self.seen) && self.file.is_some() {
            self.close();
        }
    }

    fn note(&mut self) {
        let title = self.known.get().tags.title.clone();
        if let (Some(running), Some((path, _))) = (&mut self.running, &self.file) {
            running.note(&self.shared, path, title.as_ref());
        }
    }

    pub fn file(&self) -> Option<&str> {
        self.file.as_ref().map(|f| f.0.as_str())
    }

    pub fn plays(&self) -> bool {
        self.running.as_ref().is_some_and(Running::plays)
    }

    pub fn plays_film(&self) -> bool {
        self.running.as_ref().is_some_and(|r| r.plays() && r.engine.has_video())
    }

    /// It began since the last call, so everything else is to be silent.
    pub fn has_begun(&mut self) -> bool {
        std::mem::take(&mut self.began)
    }

    #[cfg(test)]
    pub fn is_open(&self) -> bool {
        self.running.as_ref().is_some_and(|r| r.loaded)
    }

    #[cfg(test)]
    pub fn runs_at(&self) -> f64 {
        self.running.as_ref().map_or(0.0, |r| r.engine.time())
    }

    #[cfg(test)]
    pub fn trouble(&self) -> Option<&str> {
        self.trouble.as_deref()
    }

    #[cfg(test)]
    pub fn left(&mut self) -> Option<f64> {
        self.known.get().left
    }

    pub fn time(&mut self) -> f64 {
        match &self.running {
            Some(r) if r.loaded => r.engine.time(),
            _ => self.wanted.or(self.known.get().left).unwrap_or(0.0),
        }
    }

    pub fn length(&mut self) -> Option<f64> {
        self.running.as_ref().and_then(|r| r.engine.duration()).or(self.known.get().about.length)
    }

    pub fn pause(&mut self) {
        if let Some(running) = &mut self.running {
            running.play = false;
            running.engine.pause();
        }
        self.note();
    }

    pub fn toggle(&mut self, ctx: &Context) {
        if self.plays() {
            return self.pause();
        }
        self.trouble = None;
        self.began = true;
        if let Some(running) = &mut self.running {
            running.play = true;
            if running.loaded {
                if running.engine.ended() {
                    running.engine.seek(0.0);
                }
                running.engine.play();
            }
            return;
        }
        let Some((path, _)) = &self.file else { return };
        match Running::new(ctx, &self.shared, path) {
            Ok(mut running) => {
                running.go_to = self.wanted.take().or(running.go_to);
                let muted = self.muted.or(running.memory.as_ref().map(|m| m.muted)).unwrap_or(false);
                running.engine.set_muted(muted);
                self.muted = Some(muted);
                self.running = Some(running);
            }
            Err(why) => self.trouble = Some(why),
        }
        ctx.request_repaint();
    }

    fn toggle_mute(&mut self) {
        let muted = !self.muted.unwrap_or(false);
        self.muted = Some(muted);
        if let Some(running) = &self.running {
            running.engine.set_muted(muted);
        }
    }

    pub fn go(&mut self, to: f64) {
        let end = self.length().unwrap_or(f64::MAX);
        let to = to.clamp(0.0, end);
        match &mut self.running {
            Some(r) if r.loaded => {
                r.engine.seek(to);
                self.trouble = None;
            }
            Some(r) => r.go_to = Some(to),
            None => self.wanted = Some(to),
        }
    }

    /// The keys of the players, but for those that go through the folder.
    pub fn keys(&mut self, ctx: &Context) -> bool {
        if self.file.is_none() {
            return false;
        }
        let pressed = |with, key| ctx.input_mut(|i| i.modifiers.matches_exact(with) && i.consume_key(with, key));
        if pressed(Modifiers::NONE, Key::K) {
            self.toggle(ctx);
            return true;
        }
        if pressed(Modifiers::NONE, Key::M) {
            self.toggle_mute();
            return true;
        }
        for (with, by) in [(Modifiers::SHIFT, 60.0), (Modifiers::CTRL, 30.0)] {
            for (key, way) in [(Key::ArrowLeft, -1.0), (Key::ArrowRight, 1.0)] {
                if pressed(with, key) {
                    let to = self.time() + way * by;
                    self.go(to);
                    return true;
                }
            }
        }
        false
    }

    /// What the engine said since the last picture.
    fn listen(&mut self) {
        let Some(running) = &mut self.running else { return };
        let heard = running.engine.heard();
        if heard.loaded {
            running.loaded = true;
            if let Some(stream) = running.audio.take() {
                running.engine.choose_track(stream);
            }
            // Last, since choosing a track starts again where the clock is.
            if let Some(at) = running.go_to.take() {
                running.engine.seek(at);
            }
            if running.play {
                running.engine.play();
            }
        }
        if let Some(gap) = heard.missing {
            self.trouble = Some(gap.text().into());
            if gap != Gap::There {
                self.note();
            }
        }
        if let Some(why) = heard.error {
            self.trouble = Some(why.text());
            self.running = None;
        } else if heard.ended || self.running.as_ref().is_some_and(|r| r.plays() && r.noted.elapsed() >= NOTE_EVERY) {
            self.note();
        }
    }

    /// What is known of it, for the list of facts.
    pub fn facts(&mut self) -> Vec<(&'static str, String)> {
        let length = self.length();
        let known = self.known.get();
        let mut facts = Vec::new();
        facts.extend(length.map(|l| ("Length", i18n::numerals(&clock(l)))));
        facts.extend(known.about.points.map(|[w, h]| ("Points", i18n::numerals(&format!("{w} × {h}")))));
        for (name, tag) in [("Title", &known.tags.title), ("Artist", &known.tags.artist), ("Album", &known.tags.album)] {
            facts.extend(tag.as_ref().map(|t| (name, i18n::own_way(t))));
        }
        facts
    }

    /// The picture and the bar below it. `face` draws what there is before it plays. True when it is to go on in
    /// the player itself. `large` is the quick look, which has keys.
    pub fn show(&mut self, ui: &mut Ui, rect: Rect, large: bool, face: impl FnOnce(&mut Ui, Rect)) -> bool {
        let ctx = ui.ctx().clone();
        self.listen();
        let p = ui::c();
        let mut leave = false;
        let foot = rect.with_min_y(rect.bottom() - BAR - BUTTONS);
        let mut room = rect.with_max_y(foot.top() - 6.0);
        if let Some(why) = &self.trouble {
            ui::centered_in(ui, pos2(rect.center().x, room.bottom() - 20.0), why, 12.5, p.muted, rect.width());
            room.max.y -= 44.0;
        }

        let picture = self.running.as_mut().and_then(|r| r.engine.picture());
        let film = self.running.as_ref().is_some_and(|r| !r.loaded || r.engine.has_video());
        match picture {
            Some((id, [w, h])) if film => {
                let (w, h) = (w as f32, h as f32);
                let scale = (room.width() / w).min(room.height() / h);
                let at = Rect::from_center_size(room.center(), vec2(w, h) * scale);
                if large {
                    ui.painter().rect_filled(room, 0.0, Color32::BLACK);
                }
                ui.painter().image(id, at, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            }
            _ => face(ui, room),
        }
        let plays = self.plays();
        if plays {
            if film { ui::next_picture(&ctx) } else { ctx.request_repaint_after(Duration::from_millis(100)) }
        }
        let hint = match (plays, large) {
            (false, true) => "Play (K)",
            (true, true) => "Pause (K)",
            (false, false) => "Play",
            (true, false) => "Pause",
        };
        // A click on the picture plays and pauses, and two go to the player.
        let on = ui.interact(room, ui.scope_id().with("film"), Sense::click());
        if on.double_clicked() {
            leave = true;
        } else if on.clicked() {
            self.toggle(&ctx);
        }
        let waits = self.running.as_ref().is_some_and(|r| !r.loaded && r.play || r.engine.waits());
        if waits {
            ui.painter().circle_filled(room.center(), 28.0, Color32::from_black_alpha(140));
            ui::spinner_at(ui, room.center(), 30.0);
        } else if !plays && room.height() > 60.0 {
            let at = Rect::from_center_size(room.center(), vec2(52.0, 52.0));
            if fluent::play_at(ui, at, ui.scope_id().with("play"), false, hint).clicked() {
                self.toggle(&ctx);
            }
        }

        let ltr = Layout::left_to_right(egui::Align::Center);
        let (time, length) = (self.time(), self.length());
        within(ui, foot.with_max_y(foot.top() + BAR), ltr, |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            // Hours need more room.
            let wide = if length.unwrap_or(time) >= 3600.0 { 54.0 } else { 42.0 };
            let write = |ui: &mut Ui, text: &str| {
                let (room, _) = ui.allocate_exact_size(vec2(wide, BAR), Sense::hover());
                ui::centered(ui, room.center(), text, 12.0, false, p.ink);
            };
            write(ui, &clock(self.dragging.unwrap_or(time)));
            let share = length.filter(|l| *l > 0.0).map_or(0.0, |l| (time / l) as f32);
            let slid = ui.add_enabled_ui(length.is_some(), |ui| ui::slider(ui, share, foot.width() - 2.0 * wide)).inner;
            if let Some(length) = length {
                self.dragging = slid.dragging.map(|f| f64::from(f) * length);
                if let Some(f) = slid.set {
                    self.go(f64::from(f) * length);
                }
                if let Some(f) = slid.hover {
                    slid.response.on_hover_ui_at_pointer(|ui| {
                        ui::in_theme(|| ui::label(ui, &clock(f64::from(f) * length)));
                    });
                }
            }
            write(ui, &length.map_or_else(|| "--:--".into(), clock));
        });
        let row = foot.with_min_y(foot.bottom() - BUTTONS);
        let mut used = 0.0;
        within(ui, row, ltr, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            if fluent::icon_button(ui, if plays { '\u{F8AE}' } else { '\u{F5B0}' }, hint, false).clicked() {
                self.toggle(&ctx);
            }
            let muted = self.muted.unwrap_or(false);
            let mute = match (muted, large) {
                (false, true) => "Mute (M)",
                (true, true) => "Unmute (M)",
                (false, false) => "Sound off",
                (true, false) => "Sound on",
            };
            if fluent::icon_button(ui, if muted { '\u{E74F}' } else { '\u{E767}' }, mute, false).clicked() {
                self.toggle_mute();
            }
            used = ui.min_rect().width();
        });
        within(ui, row.with_min_x(row.left() + used + 6.0), Layout::right_to_left(egui::Align::Center), |ui| {
            leave |= ui::quiet(ui, Some('\u{E8A7}'), "Open in the player", "").clicked();
        });
        if on.hovered() {
            ctx.set_cursor_icon(CursorIcon::PointingHand);
        }
        // In the quick look there is room to say what is heard.
        let tags = &self.known.get().tags;
        if large && !film && let Some(title) = &tags.title {
            let text = tags.artist.as_ref().map_or_else(|| title.clone(), |a| format!("{title}  ·  {a}"));
            let words = Rect::from_x_y_ranges(row.left() + used + 14.0..=(row.right() - 190.0).max(row.left() + used + 14.0), row.y_range());
            line(ui, words.with_min_y(row.top() + 11.0), &Words::Name(i18n::own_way(&text)), 13.0, false, p.muted);
        }
        if leave {
            self.close();
        }
        leave
    }
}

impl Drop for Small {
    fn drop(&mut self) {
        self.note();
    }
}

/// These endings are of films and of code. What is in the file decides.
pub fn may_be_code(name: &str) -> bool {
    ["ts", "mts"].contains(&crate::viewer::ending(name).as_str())
}

/// The place that is written down for a file.
#[cfg(test)]
pub fn place_of(file: &std::path::Path, of: &str) -> Option<f64> {
    Memory::load_from(&[file.to_owned()]).by_path(of).map(|s| s.position)
}
