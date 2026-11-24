//! The music player and the video player: two apps of the launcher, made from one player through
//! FFmpeg. Each has its own memory of where the user was in each file, its queue,
//! folders and playlists.

use crate::icons::Icon;
use crate::media::engine::{Engine, Gap, Track};
use crate::media::library::{self, is_audio};
use crate::media::{links, sites};
use crate::media::memory::{self, Memory, Playlist, Repeat, Seen};
use crate::media::preview::Previews;
use crate::media::subs::Subtitles;
use crate::media::tags::{Looker, Tags};
use crate::model::Status;
use crate::tray::{self, Ask};
use crate::{places, win};
use eframe::egui::{self, Color32, ColorImage, Key, Modifiers, TextureHandle};
use eframe::egui_wgpu::RenderState;
use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

mod faces;
mod online;
mod together;
mod view;
use online::{IN_FIRST, Online};
pub use online::{LinkBox, pasted};
pub use view::film_card;

const SPEEDS: [f64; 7] = [0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0];
/// How often the place in a playing file is noted, in memory.
const NOTE_EVERY: Duration = Duration::from_secs(5);
/// How long the player says that a jump led nowhere.
const TOLD: Duration = Duration::from_secs(8);
/// How often the memory goes to the drive while something plays: seldom, to spare the drive, but
/// so that another window can go on from there. It is also written when another file is opened and
/// when the program closes.
const SAVE_EVERY: Duration = Duration::from_secs(15);
/// Files shown in each list of the library.
const ROWS: usize = 60;
/// Which of the two players.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Music,
    Video,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Music => "Music player",
            Kind::Video => "Video player",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Kind::Music => Icon::AppMusic,
            Kind::Video => Icon::AppVideo,
        }
    }

    /// The name of its memory file.
    fn file(self) -> &'static str {
        match self {
            Kind::Music => "music",
            Kind::Video => "video",
        }
    }

    /// A file this player plays. Of some links nobody can tell before they are open.
    pub fn plays(self, path: &str) -> bool {
        match library::is_media(path) {
            true => (self == Kind::Music) == is_audio(path),
            false => links::is_link(path),
        }
    }

    fn library() -> [&'static str; 5] {
        ["Continue", "Recent", "Folders", "Playlists", "Downloads"]
    }
}

/// Glyphs of Windows' symbol font.
mod glyph {
    pub const PLAY: char = '\u{F5B0}';
    pub const PAUSE: char = '\u{F8AE}';
    pub const PREVIOUS: char = '\u{E892}';
    pub const NEXT: char = '\u{E893}';
    pub const BACK_10: char = '\u{ED3C}';
    pub const ON_30: char = '\u{ED3D}';
    pub const VOLUME: char = '\u{E767}';
    pub const MUTE: char = '\u{E74F}';
    pub const FULL: char = '\u{E740}';
    pub const WINDOW: char = '\u{E73F}';
    pub const SHUFFLE: char = '\u{E8B1}';
    pub const REPEAT_ALL: char = '\u{E8EE}';
    pub const REPEAT_ONE: char = '\u{E8ED}';
    pub const SUBTITLES: char = '\u{E7F0}';
    pub const AUDIO: char = '\u{E8D6}';
    pub const STILL: char = '\u{E722}';
    pub const CLOSE: char = '\u{E711}';
    pub const FOLDER: char = '\u{E838}';
    pub const SAVE: char = '\u{E74E}';
    pub const DONE: char = '\u{E73E}';
    pub const LIST: char = '\u{E8FD}';
    pub const MORE: char = '\u{E712}';
    pub const HISTORY: char = '\u{E81C}';
    pub const ADD: char = '\u{E710}';
    pub const CLEAR: char = '\u{E74D}';
    pub const LINK: char = '\u{E71B}';
    pub const PIN: char = '\u{E718}';
    pub const PINNED: char = '\u{E840}';
    pub const KEYS: char = '\u{E765}';
    pub const DOWNLOAD: char = '\u{E896}';
}

/// Shown over the picture for a moment, to answer a key: a symbol, and the time or volume.
struct Flash {
    at: Instant,
    symbol: char,
    text: String,
}

/// "1:02:03" or "12:34".
pub fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// Which subtitles the user wants for the loaded file.
#[derive(Clone, PartialEq, Debug)]
enum Wish {
    /// Said nothing: a file beside the film, or what the film itself wants shown.
    Any,
    Off,
    /// This stream of the film.
    Inside(u32),
    /// The file that is open.
    File,
}

impl Wish {
    /// As it is remembered: "off", "track 3", or the path of a file.
    fn read(text: &str) -> Self {
        match text.strip_prefix("track ").and_then(|n| n.parse().ok()) {
            Some(n) => Self::Inside(n),
            None if text == "off" => Self::Off,
            None => Self::File,
        }
    }
}

pub struct Player {
    gpu: Option<RenderState>,
    /// Where the memory is kept.
    places: Vec<std::path::PathBuf>,
    kind: Kind,
    /// How far the picture tour has gone.
    toured: usize,
    /// The picture tour wants the menu of subtitles open.
    show_titles_menu: bool,
    show_more_menu: bool,
    /// The picture tour points at the time bar here.
    point: Option<f32>,
    /// Pictures of the open film for its time bar.
    previews: Option<Previews>,
    /// Made the first time the page is opened.
    engine: Option<Result<Engine, String>>,
    memory: Memory,
    queue: Vec<String>,
    /// The file in the queue that is loaded.
    at: Option<usize>,
    /// The order of play: the queue's own, or shuffled.
    order: Vec<usize>,
    /// The fingerprint of the loaded file, to find its record quickly.
    key: Option<String>,
    loaded: bool,
    /// Once the file is loaded: go to this place, and play or not.
    go_to: Option<f64>,
    play_when_loaded: bool,
    /// The place the file was taken up again from, for "Start over".
    resumed: Option<f64>,
    tracks: Vec<Track>,
    /// Subtitles from a file. When there are none, the ones inside the film may show.
    subtitles: Option<Subtitles>,
    /// The subtitles inside the film.
    titles: Vec<Track>,
    wish: Wish,
    /// Subtitles that are pictures, for as long as they show.
    plate: Option<(u64, Vec<TextureHandle>)>,
    delay: f64,
    rate: f64,
    loop_ab: (Option<f64>, Option<f64>),
    full: bool,
    /// The window stays above the others while this player is in view.
    pinned: bool,
    /// The list of keys is open.
    help: bool,
    /// The subtitles that a key put away, to bring them back.
    away: Option<(Option<Subtitles>, Option<u32>)>,
    /// When the mouse last moved over the full-screen picture: the controls show for a while.
    stirred: Instant,
    /// When a jump into a missing part was told. The film plays on, so that goes away by itself.
    told: Option<Instant>,
    noted: Instant,
    /// The place that was noted last. As long as the file rests there, another window may know better.
    left_at: f64,
    saved: Instant,
    dirty: bool,
    message: Option<(Status, String)>,
    looker: Option<Looker>,
    pictures: HashMap<String, Option<TextureHandle>>,
    /// The picture of the one file that is shown large.
    large: Option<(String, Option<TextureHandle>)>,
    /// The colours of each picture, blurred, for the ground behind it.
    washes: HashMap<String, TextureHandle>,
    tags: HashMap<String, Tags>,
    view: usize,
    /// The folder of the library that is open, with its files.
    folder: Option<(String, Vec<String>)>,
    /// Where the pointer drags the time bar to.
    dragging: Option<f64>,
    /// The parts of a link that are not here yet, as last looked.
    to_come: Option<(Instant, String, Vec<(f32, f32)>)>,
    /// Subtitles stay above this height, out from under the controls in full screen.
    lift: f32,
    /// Full screen was drawn last frame: on entering it the controls show for a moment.
    was_full: bool,
    /// The queue and library are open at the side of a video.
    drawer: bool,
    /// The list shown is the queue, not one of the library.
    on_queue: bool,
    flash: Option<Flash>,
    online: Online,
    /// Watch Together.
    side: together::Side,
    /// How far the open link has come, in words, and when that was looked up.
    arrival: (Option<Instant>, String, Option<bool>),
    /// A torrent for the other player.
    pub pass_on: Option<String>,
}

impl Player {
    /// `file` keeps the memory somewhere else than usual, for the picture tour.
    pub fn new(kind: Kind, gpu: Option<RenderState>, file: Option<std::path::PathBuf>) -> Self {
        let places = file.map_or_else(|| vec![places::media(kind.file())], |f| vec![f]);
        // Music needs no pictures drawn.
        let gpu = gpu.filter(|_| kind == Kind::Video);
        let memory = Memory::load_from(&places);
        // The last session goes on in the first window.
        let queue: Vec<String> = if tray::is_guest() { Vec::new() } else { memory.session.queue.clone() };
        let at = (memory.session.at < queue.len()).then_some(memory.session.at);
        let view = memory.session.view.min(4);
        Self {
            gpu,
            places,
            kind,
            toured: 0,
            show_titles_menu: false,
            show_more_menu: false,
            point: None,
            previews: None,
            engine: None,
            order: (0..queue.len()).collect(),
            queue,
            at,
            key: None,
            loaded: false,
            go_to: None,
            play_when_loaded: false,
            resumed: None,
            tracks: Vec::new(),
            subtitles: None,
            titles: Vec::new(),
            wish: Wish::Any,
            plate: None,
            delay: 0.0,
            rate: 1.0,
            loop_ab: (None, None),
            full: false,
            pinned: false,
            help: false,
            away: None,
            stirred: Instant::now(),
            told: None,
            noted: Instant::now(),
            left_at: 0.0,
            saved: Instant::now(),
            dirty: false,
            message: None,
            looker: None,
            pictures: HashMap::new(),
            large: None,
            washes: HashMap::new(),
            tags: HashMap::new(),
            view,
            folder: None,
            dragging: None,
            to_come: None,
            lift: f32::INFINITY,
            was_full: false,
            drawer: false,
            on_queue: true,
            flash: None,
            online: Online::default(),
            side: together::Side::default(),
            arrival: (None, String::new(), None),
            pass_on: None,
            memory,
        }
    }

    /// Where its memory is kept.
    pub fn places(&self) -> Vec<std::path::PathBuf> {
        self.places.clone()
    }

    /// The player was the page open when the program last closed.
    pub fn was_open(&self) -> bool {
        self.memory.session.on_page
    }

    pub fn set_open(&mut self, open: bool) {
        if self.memory.session.on_page != open {
            self.memory.session.on_page = open;
            self.dirty = true;
        }
    }

    pub fn playing(&self) -> bool {
        self.engine().is_some_and(|e| self.loaded && !e.paused() && !e.ended())
    }

    /// For the picture tour: plays the files of the folder `TOOLBOX_MEDIA`, opens the queue beside a
    /// video, goes full screen, then opens the menu of subtitles in the window.
    pub fn tour_step(&mut self, ctx: &egui::Context) {
        let Ok(folder) = std::env::var("TOOLBOX_MEDIA") else {
            match std::env::var("TOOLBOX_LINK") {
                Ok(link) if self.toured == 0 => drop(self.open_link(ctx, &link)),
                _ => self.show_more_menu = true,
            }
            self.toured += 1;
            return;
        };
        match self.toured {
            // Then the link `TOOLBOX_LINK`: the list of what was saved, and the film while it comes.
            n if n >= 4 => match std::env::var("TOOLBOX_LINK") {
                // Pasted by its keys, played, then paused.
                Ok(_) if n == 5 => crate::frame::press_paste(true),
                Ok(link) if n == 6 => {
                    crate::frame::press_paste(false);
                    self.open_link(ctx, &link);
                }
                Ok(_) if n == 7 => {
                    self.toggle_download(ctx);
                    self.seek(self.position().map_or(0.0, |p| p.1 * 0.95));
                    self.stirred = Instant::now() + Duration::from_secs(1);
                }
                _ => {
                    self.clear();
                    self.ask_for_link();
                    if n > 7 {
                        self.show_asking();
                    }
                }
            },
            0 => self.open_paths(ctx, &[folder]),
            1 if self.kind == Kind::Video => (self.drawer, self.point) = (true, Some(0.1)),
            3 => (self.full, self.show_titles_menu) = (false, true),
            _ => {
                self.drawer = false;
                self.full = true;
            }
        }
        self.toured += 1;
    }

    /// Stops the sound, as when the other player starts or the video player is left.
    pub fn pause(&mut self) {
        if self.playing()
            && let Some(engine) = self.engine()
        {
            engine.pause();
            self.note();
        }
    }

    /// Plays or pauses, from the launcher.
    pub fn play_pause(&mut self) {
        self.toggle();
    }

    pub fn fullscreen(&self) -> bool {
        self.full && self.at.is_some()
    }

    /// Something is open, and not only kept from the last time.
    pub fn is_open(&self) -> bool {
        self.engine.is_some() && self.at.is_some()
    }

    pub fn pinned(&self) -> bool {
        self.pinned && self.at.is_some()
    }

    fn engine(&self) -> Option<&Engine> {
        self.engine.as_ref()?.as_ref().ok()
    }

    /// Sets up the engine, and takes up the last session where it was left, paused.
    pub fn enter(&mut self, ctx: &egui::Context) {
        if self.engine.is_none() {
            let made = Engine::new(ctx, self.gpu.clone());
            if let Ok(engine) = &made {
                engine.set_volume(self.memory.volume);
                engine.set_muted(self.memory.muted);
                engine.set_even(self.memory.even);
            }
            self.engine = Some(made);
            if self.looker.is_none() {
                self.looker = Some(Looker::new(ctx.clone()));
            }
            if let Some(at) = self.at
                // Nothing goes over the network before the user says so.
                && self.queue.get(at).is_some_and(|p| links::local(p).is_some_and(|f| f.exists()))
            {
                let position = self.memory.session.position;
                self.load(ctx, at, false);
                // Another window may have gone on with it since.
                let position = self.record().map_or(position, |s| s.position);
                if position > 0.0 {
                    self.go_to = Some(position);
                    self.left_at = position;
                }
            } else {
                self.at = None;
            }
        }
    }

    /// Files, folders and playlists from a dialog, a drop or the command line: they become the
    /// queue, and the first one plays.
    pub fn open_paths(&mut self, ctx: &egui::Context, paths: &[String]) {
        if let [link] = paths
            && (links::is_link(link) || links::is_torrent_file(link))
            && self.open_link(ctx, link)
        {
            return;
        }
        let mut files = Vec::new();
        for path in paths {
            if links::is_web(path) {
                files.push(path.clone());
            } else if Path::new(path).is_dir() {
                files.extend(library::scan(path).into_iter().filter(|p| self.kind.plays(p)));
            } else if library::is_playlist(path) {
                files.extend(library::read_m3u(path).into_iter().filter(|p| self.kind.plays(p)));
            } else if self.kind.plays(path) {
                files.push(path.clone());
            }
        }
        if files.is_empty() {
            self.message = Some((
                Status::Warn,
                match self.kind {
                    Kind::Music => "None of these are music files.",
                    Kind::Video => "None of these are video files.",
                }
                .into(),
            ));
            return;
        }
        self.enter(ctx);
        self.play_list(ctx, files, 0);
    }

    fn play_list(&mut self, ctx: &egui::Context, files: Vec<String>, first: usize) {
        self.on_queue = true;
        self.note();
        self.queue = files.iter().map(|f| sites::to_play(f, self.kind == Kind::Music)).collect();
        self.order = (0..self.queue.len()).collect();
        if self.memory.shuffle {
            self.shuffle(first);
        }
        self.load(ctx, first.min(self.queue.len() - 1), true);
    }

    /// A new order of play, with `first` at its head.
    fn shuffle(&mut self, first: usize) {
        let mut seed = memory::now() ^ (self.queue.len() as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut rest: Vec<usize> = (0..self.queue.len()).filter(|&i| i != first).collect();
        for i in (1..rest.len()).rev() {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            rest.swap(i, (seed % (i as u64 + 1)) as usize);
        }
        self.order = std::iter::once(first).filter(|&f| f < self.queue.len()).chain(rest).collect();
    }

    /// Loads a file of the queue, at the place it was left.
    fn load(&mut self, ctx: &egui::Context, index: usize, play: bool) {
        // This also takes in where other windows left their files.
        self.save();
        let Some(path) = self.queue.get(index).cloned() else { return };
        if links::is_link(&path) && links::local(&path).is_none() && !tray::may(&Ask::Play(vec![path.clone()])) {
            if self.at.is_none() || !self.loaded {
                (self.queue, self.order, self.at) = (Vec::new(), Vec::new(), None);
            }
            self.message = Some((Status::Pass, IN_FIRST.into()));
            return;
        }
        self.at = Some(index);
        self.loaded = false;
        self.previews = None;
        self.message = None;
        self.tracks.clear();
        self.loop_ab = (None, None);
        self.play_when_loaded = play;
        self.go_to = None;
        self.resumed = None;
        self.delay = 0.0;
        self.rate = 1.0;
        self.away = None;
        (self.wish, self.subtitles, self.plate) = (Wish::Any, None, None);
        self.titles.clear();
        self.key = None;
        if self.memory.remember
            && let Some(seen) = self.memory.seen(&path)
        {
            self.key = Some(seen.key.clone());
            self.go_to = seen.resume_at();
            self.resumed = self.go_to;
            self.rate = seen.rate;
            self.delay = seen.delay;
            if let Some(chosen) = &seen.subtitle {
                self.wish = Wish::read(chosen);
                if self.wish == Wish::File {
                    self.subtitles = Subtitles::load(chosen);
                }
            }
            seen.last = memory::now();
            seen.video = !is_audio(&path);
            self.dirty = true;
        }
        self.left_at = self.go_to.unwrap_or(0.0);
        // Subtitles that sit beside the video are taken without asking.
        if self.subtitles.is_none() && matches!(self.wish, Wish::Any | Wish::File) && !is_audio(&path) {
            self.wish = Wish::Any;
            self.subtitles = links::subtitles(&path).iter().find_map(|s| Subtitles::load(s));
        }
        self.arrival = (None, String::new(), None);
        self.picture_of(&path);
        match &mut self.engine {
            Some(Ok(engine)) => {
                engine.open(&path);
                engine.set_rate(self.rate);
            }
            Some(Err(why)) => self.message = Some((Status::Fail, why.clone())),
            None => {}
        }
        self.loaded_together(&path, play);
        self.remember_session();
        ctx.request_repaint();
    }

    fn record(&mut self) -> Option<&mut Seen> {
        let key = self.key.as_ref()?;
        let files = &mut self.memory.files;
        // Another window may have found that it is the same as another one.
        let at = files.iter().position(|s| s.key == *key).or_else(|| files.iter().position(|s| s.is(key)))?;
        files.get_mut(at)
    }

    /// Writes down where the loaded file is.
    fn note(&mut self) {
        let Some(engine) = self.engine() else { return };
        if !self.loaded || !self.memory.remember {
            return;
        }
        let (position, duration) = (engine.time(), engine.duration().unwrap_or(0.0));
        let subtitle = match self.wish {
            Wish::Off => Some("off".to_owned()),
            Wish::Inside(n) => Some(format!("track {n}")),
            Wish::Any | Wish::File => self.subtitles.as_ref().map(|s| s.path.clone()),
        };
        let (rate, delay) = (self.rate, self.delay);
        let audio = self.tracks.iter().find(|t| t.on).map(|t| t.stream).filter(|_| self.tracks.len() > 1);
        let title = self.current().and_then(|p| self.tags.get(p).and_then(|t| t.title.clone()).or_else(|| sites::title(p)));
        let moved = (position - self.left_at).abs() > 0.5;
        if moved {
            self.left_at = position;
        }
        if let Some(seen) = self.record() {
            if moved {
                seen.leave_at(position, duration);
            }
            if duration > 0.0 {
                seen.duration = duration;
            }
            (seen.rate, seen.delay, seen.subtitle, seen.audio) = (rate, delay, subtitle, audio);
            if let Some(title) = title {
                seen.title = title;
            }
        }
        self.memory.session.position = position;
        self.noted = Instant::now();
        self.dirty = true;
    }

    fn remember_session(&mut self) {
        if !self.memory.remember {
            return;
        }
        self.memory.session.queue = self.queue.clone();
        self.memory.session.at = self.at.unwrap_or(0);
        self.memory.session.view = self.view;
        self.dirty = true;
    }

    /// Writes the memory to its file now.
    pub fn save(&mut self) {
        self.note();
        if self.memory.remember {
            self.memory.session.view = self.view;
            self.memory.save_to(&self.places);
        }
        self.dirty = false;
        self.saved = Instant::now();
    }

    /// The next file in the order of play, or `None` at the end without repeat.
    fn next_index(&self, by_hand: bool) -> Option<usize> {
        let at = self.at?;
        if self.memory.repeat == Repeat::One && !by_hand {
            return Some(at);
        }
        let place = self.order.iter().position(|&i| i == at)?;
        match self.order.get(place + 1) {
            Some(&next) => Some(next),
            None if self.memory.repeat == Repeat::All || by_hand && self.order.len() > 1 => self.order.first().copied(),
            None => None,
        }
    }

    fn previous(&mut self, ctx: &egui::Context) {
        // Past the first seconds, back to the start of this one, as players do.
        if self.engine().is_some_and(|e| e.time() > 4.0) {
            return self.seek(0.0);
        }
        let Some(at) = self.at else { return };
        let place = self.order.iter().position(|&i| i == at).unwrap_or(0);
        let back = if place == 0 { *self.order.last().unwrap_or(&at) } else { self.order[place - 1] };
        self.load(ctx, back, true);
    }

    fn next(&mut self, ctx: &egui::Context) {
        if let Some(next) = self.next_index(true) {
            self.load(ctx, next, true);
        }
    }

    fn seek(&mut self, seconds: f64) {
        // A broadcast is only where it is.
        if self.is_live() || self.seek_together(seconds) {
            return;
        }
        if let Some(engine) = self.engine() {
            let end = engine.duration().unwrap_or(f64::MAX);
            engine.seek(seconds.clamp(0.0, end));
        }
        self.resumed = None;
        if self.loaded {
            (self.told, self.message) = (None, None);
        }
        self.note();
    }

    /// It has no end, like a radio station.
    fn is_live(&self) -> bool {
        self.loaded && self.current().is_some_and(links::is_link) && self.engine().is_some_and(|e| e.duration().is_none())
    }

    fn toggle(&mut self) {
        // It was a request to try again.
        self.message.take_if(|m| m.1 == Gap::Lost.text());
        if self.toggle_together() {
            return;
        }
        let Some(engine) = self.engine() else { return };
        if !self.loaded {
            self.play_when_loaded = !self.play_when_loaded;
        } else if engine.paused() || engine.ended() {
            if engine.ended() {
                engine.seek(0.0);
            }
            engine.play();
        } else {
            engine.pause();
            self.note();
        }
    }

    fn set_volume(&mut self, volume: f64) {
        self.memory.volume = volume.clamp(0.0, 2.0);
        self.memory.muted = false;
        if let Some(engine) = self.engine() {
            engine.set_volume(self.memory.volume);
            engine.set_muted(false);
        }
        self.dirty = true;
    }

    fn toggle_mute(&mut self) {
        self.memory.muted = !self.memory.muted;
        if let Some(engine) = self.engine() {
            engine.set_muted(self.memory.muted);
        }
        self.dirty = true;
    }

    fn set_rate(&mut self, rate: f64) {
        self.rate = rate;
        if self.rate_together(rate) {
            return;
        }
        if let Some(engine) = self.engine() {
            engine.set_rate(rate);
        }
        self.note();
    }

    fn step_rate(&mut self, up: bool) {
        let at = SPEEDS.iter().position(|&s| (s - self.rate).abs() < 0.01).unwrap_or(2);
        let to = if up { (at + 1).min(SPEEDS.len() - 1) } else { at.saturating_sub(1) };
        self.set_rate(SPEEDS[to]);
    }

    /// A, then B, then off: plays the part between them over and over.
    fn mark_ab(&mut self) {
        let Some(time) = self.engine().map(Engine::time) else { return };
        self.loop_ab = match self.loop_ab {
            (None, _) => (Some(time), None),
            (Some(a), None) if time > a + 0.5 => (Some(a), Some(time)),
            (Some(_), None) => (Some(time), None),
            _ => (None, None),
        };
    }

    /// Every frame, whichever page is open: what the engine said, the A-B loop, the next file,
    /// and writing the memory down from time to time.
    pub fn tick(&mut self, ctx: &egui::Context) {
        self.look(ctx);
        self.tick_online(ctx);
        self.tick_together(ctx);
        if self.kind == Kind::Video && self.playing() {
            let title = self.current().map(|p| self.title_of(p)).unwrap_or_default();
            if let Some(Ok(engine)) = &mut self.engine
                && let Some(soon) = engine.show_small(|| title)
            {
                ctx.request_repaint_after(soon);
            }
        }
        self.follow_script(ctx);
        let Some(Ok(engine)) = &self.engine else { return };
        let heard = engine.heard();
        if heard.loaded {
            self.loaded = true;
            engine.set_rate(self.rate);
            self.tracks = engine.tracks();
            match self.wish {
                Wish::Inside(n) => engine.choose_subtitles(Some(n)),
                Wish::Any if self.subtitles.is_none() => {}
                _ => engine.choose_subtitles(None),
            }
            self.titles = engine.subtitles();
            let wanted = self.record().and_then(|s| s.audio);
            if let (Some(stream), Some(Ok(engine))) = (wanted, &self.engine)
                && self.tracks.iter().any(|t| t.stream == stream && !t.on)
            {
                engine.choose_track(stream);
                self.tracks = engine.tracks();
            }
            if let Some(Ok(engine)) = &self.engine {
                // Last, since choosing a track starts again where the clock is.
                if let Some(at) = self.go_to.take() {
                    engine.seek(at);
                }
                if self.play_when_loaded {
                    engine.play();
                }
            }
        }
        if let Some(trouble) = heard.error {
            self.loaded = false;
            self.message = Some((Status::Fail, trouble.text()));
        }
        let Some(Ok(engine)) = &self.engine else { return };
        if let (Some(a), Some(b)) = self.loop_ab
            && engine.time() >= b
            && self.plays_together().is_none()
        {
            engine.seek(a);
        }
        if let Some(gap) = heard.missing {
            self.message = Some((Status::Warn, gap.text().into()));
            self.told = (gap == Gap::There).then(Instant::now);
            self.note();
        }
        if let Some(told) = self.told {
            if told.elapsed() >= TOLD {
                self.told = None;
                // Something else may have been said since.
                self.message.take_if(|m| m.1 == Gap::There.text());
            } else {
                ctx.request_repaint_after(TOLD);
            }
        }
        if heard.ended {
            self.note();
            match self.next_index(false).filter(|_| self.may_go_on()) {
                Some(next) => self.load(ctx, next, true),
                None => self.remember_session(),
            }
        }
        if self.kind == Kind::Video
            && self.loaded
            && self.previews.is_none()
            && self.engine().is_some_and(Engine::has_video)
            && self.current().is_some_and(|p| links::local(p).is_some())
            && let Some(duration) = self.engine().and_then(Engine::duration)
        {
            self.prepare_previews(ctx, duration);
        }
        if self.playing() && self.noted.elapsed() >= NOTE_EVERY {
            self.note();
        }
        if self.dirty && self.saved.elapsed() >= SAVE_EVERY {
            self.save();
        }
    }

    /// The pictures for the time bar are made ahead, from the moment the film runs.
    fn prepare_previews(&mut self, ctx: &egui::Context, duration: f64) {
        let Some(path) = self.current() else { return };
        if self.previews.as_ref().is_none_or(|p| p.path != path) {
            self.previews = Previews::new(ctx, path, duration);
        }
    }

    /// Takes in tags and pictures as they are read.
    fn look(&mut self, ctx: &egui::Context) {
        let Some(looker) = &self.looker else { return };
        for found in looker.answers() {
            let load = |name: &str, image: ColorImage| {
                ctx.load_texture(format!("{name} {}", found.path), image, egui::TextureOptions::LINEAR)
            };
            if found.large {
                self.large = Some((found.path.clone(), found.picture.map(|i| load("large", i))));
                continue;
            }
            if let Some(image) = &found.picture {
                self.washes.insert(found.path.clone(), load("wash", wash(image)));
            }
            self.pictures.insert(found.path.clone(), found.picture.map(|i| load("media", i)));
            self.tags.insert(found.path, found.tags);
        }
    }

    /// Plays a file where it was left, with the rest of its folder after it, for the next episode
    /// or song.
    pub fn go_on_with(&mut self, ctx: &egui::Context, path: &str) {
        self.enter(ctx);
        if links::is_link(path) {
            let list = if self.queue.len() > 1 && self.queue.iter().any(|q| q == path) { self.queue.clone() } else { links::with_others(path, |p| self.kind.plays(p)) };
            let first = list.iter().position(|l| l == path).unwrap_or(0);
            return self.play_list(ctx, list, first);
        }
        let folder = Path::new(path).parent().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
        let mut files: Vec<String> = std::fs::read_dir(&folder)
            .map(|d| d.flatten().map(|e| e.path().to_string_lossy().into_owned()).filter(|p| self.kind.plays(p)).collect())
            .unwrap_or_default();
        files.sort_by(|a, b| library::natural(a, b));
        let first = files.iter().position(|f| f.eq_ignore_ascii_case(path)).unwrap_or_else(|| {
            files.insert(0, path.to_owned());
            0
        });
        self.play_list(ctx, files, first);
    }

    /// The same film in another quality, from where it is now.
    fn choose_quality(&mut self, ctx: &egui::Context, word: &str) {
        let (Some(at), Some(path)) = (self.at, self.current().map(str::to_owned)) else { return };
        let link = sites::with(&path, word);
        if link == path {
            return;
        }
        let (time, plays) = (self.engine().map_or(0.0, Engine::time), !self.loaded || self.playing());
        self.note();
        self.queue[at] = link;
        self.load(ctx, at, plays);
        (self.go_to, self.resumed) = (Some(time).filter(|t| *t > 1.0), None);
    }

    /// To a place in the file, from outside the window.
    pub fn go_to(&mut self, seconds: f64) {
        self.seek(seconds);
    }

    /// The previous file, from the launcher.
    pub fn back(&mut self, ctx: &egui::Context) {
        self.previous(ctx);
    }

    /// Files stopped half way that are still there, the latest first, for the launcher.
    pub fn to_go_on_with(&self, most: usize) -> Vec<Seen> {
        self.memory.unfinished().into_iter().filter(|s| links::is_there(&s.path)).take(most).cloned().collect()
    }

    /// The picture of a file, read in the background. Works before the player is opened.
    pub fn thumbnail(&mut self, ctx: &egui::Context, path: &str) -> Option<TextureHandle> {
        if self.looker.is_none() {
            self.looker = Some(Looker::new(ctx.clone()));
        }
        self.picture_of(path)
    }

    /// Where the loaded file is, and how long it is, in seconds.
    pub fn position(&self) -> Option<(f64, f64)> {
        let engine = self.engine().filter(|_| self.loaded)?;
        Some((engine.time(), engine.duration()?))
    }

    /// The artist of the loaded file, from its tags.
    pub fn artist(&self) -> Option<String> {
        self.current().and_then(|p| self.tags.get(p)).and_then(|t| t.artist.clone())
    }

    /// The file that is loaded.
    fn current(&self) -> Option<&str> {
        self.at.and_then(|i| self.queue.get(i)).map(String::as_str)
    }

    pub fn current_path(&self) -> Option<String> {
        self.current().map(str::to_owned)
    }

    /// The next file of the queue, from the launcher.
    pub fn skip(&mut self, ctx: &egui::Context) {
        self.next(ctx);
    }

    /// The picture of a file to show large: at first the small one, then a sharp one.
    pub fn large_picture(&mut self, ctx: &egui::Context, path: &str) -> Option<TextureHandle> {
        let small = self.thumbnail(ctx, path);
        if links::is_link(path) && links::local(path).is_none() {
            return small;
        }
        match &self.large {
            Some((of, sharp)) if of == path => sharp.clone().or(small),
            _ => {
                if let Some(looker) = &mut self.looker {
                    looker.ask(path, true);
                    // The one before is let go when this one comes, and may be wanted again.
                    if let Some((before, _)) = &self.large {
                        looker.forget(before, true);
                    }
                }
                small
            }
        }
    }

    /// The colours of a file's picture, blurred, to lay behind it.
    pub fn wash_of(&self, path: &str) -> Option<&TextureHandle> {
        self.washes.get(path)
    }

    fn flash(&mut self, symbol: char, text: String) {
        self.flash = Some(Flash { at: Instant::now(), symbol, text });
    }

    fn picture_of(&mut self, path: &str) -> Option<TextureHandle> {
        match self.pictures.get(path) {
            Some(p) => p.clone(),
            None => {
                if let Some(looker) = &mut self.looker
                    && (!links::is_link(path) || links::local(path).is_some() || sites::poster(path).is_some())
                {
                    looker.ask(path, false);
                }
                None
            }
        }
    }

    /// The name to show: the title in the file's tags, or else its file name.
    pub fn title_of(&self, path: &str) -> String {
        self.tags
            .get(path)
            .and_then(|t| t.title.clone())
            .or_else(|| sites::title(path))
            .or_else(|| self.memory.by_path(path).map(|s| s.title.clone()).filter(|t| !t.is_empty()))
            .unwrap_or_else(|| library::title(path))
    }

    // --- Keys ---

    /// Goes to a time, and says which.
    fn jump(&mut self, seconds: f64) {
        let before = self.engine().map_or(0.0, Engine::time);
        let to = seconds.clamp(0.0, self.engine().and_then(Engine::duration).unwrap_or(f64::MAX));
        self.seek(to);
        self.flash(if to < before { '\u{EB9E}' } else { '\u{EB9D}' }, clock(to));
    }

    /// Changes the volume, and says how loud it is.
    fn louder(&mut self, by: f64) {
        if by != 0.0 {
            // It stops at 100% on its way.
            let (old, new) = (self.memory.volume, self.memory.volume + by);
            let past = (old < 0.999 && new > 1.0) || (old > 1.001 && new < 1.0);
            self.set_volume(if past || (new - 1.0).abs() < 0.001 { 1.0 } else { new });
        }
        let symbol = if self.memory.muted { glyph::MUTE } else { glyph::VOLUME };
        self.flash(symbol, format!("{:.0}%", self.memory.volume * 100.0));
    }

    fn pin(&mut self) {
        self.pinned = !self.pinned;
        self.flash(if self.pinned { glyph::PINNED } else { glyph::PIN }, String::new());
    }

    /// Puts the subtitles away, or brings them back.
    fn toggle_titles(&mut self) {
        let inside = self.titles.iter().find(|t| t.on).map(|t| t.stream);
        if self.subtitles.is_some() || inside.is_some() {
            self.away = Some((self.subtitles.take(), inside));
            self.wish = Wish::Off;
            self.show_titles(None);
            return self.flash(glyph::SUBTITLES, "Off".into());
        }
        let away = self.away.take();
        let beside = || self.current().and_then(|p| links::subtitles(p).iter().find_map(|f| Subtitles::load(f)));
        let first = self.titles.first().map(|t| t.stream);
        let (file, inside) = away.unwrap_or_else(|| beside().map_or((None, first), |s| (Some(s), None)));
        if file.is_none() && inside.is_none() {
            return self.flash(glyph::SUBTITLES, "None found".into());
        }
        self.wish = if file.is_some() { Wish::File } else { inside.map_or(Wish::Off, Wish::Inside) };
        self.subtitles = file;
        self.show_titles(inside);
        self.flash(glyph::SUBTITLES, String::new());
    }

    fn next_track(&mut self) {
        if self.tracks.len() < 2 {
            return;
        }
        let next = &self.tracks[(self.tracks.iter().position(|t| t.on).unwrap_or(0) + 1) % self.tracks.len()];
        let (stream, name) = (next.stream, next.name());
        if let Some(engine) = self.engine() {
            engine.choose_track(stream);
            self.tracks = engine.tracks();
            self.note();
        }
        self.flash(glyph::AUDIO, crate::i18n::whole(&name));
    }

    fn keys(&mut self, ctx: &egui::Context) {
        if self.help {
            self.help = !self.show_keys(ctx) && !ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F1));
            return;
        }
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F1)) {
            self.help = true;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::O)) {
            self.ask_for_files(ctx);
        }
        if self.kind == Kind::Video && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::W)) {
            self.toggle_side();
        }
        if self.at.is_none() {
            return;
        }
        // Enter and Space belong to a button that was reached with Tab.
        let on_button = ctx.memory(|m| m.focused().is_some());
        let pressed = |key: Key, mods: Modifiers| ctx.input_mut(|i| i.consume_key(mods, key));
        let none = Modifiers::NONE;
        if !on_button && pressed(Key::Space, none) || pressed(Key::K, none) {
            self.toggle();
            self.flash(if self.playing() { glyph::PLAY } else { glyph::PAUSE }, String::new());
        }
        let time = self.engine().map_or(0.0, Engine::time);
        if pressed(Key::ArrowLeft, Modifiers::SHIFT) {
            self.jump(time - 60.0);
        } else if pressed(Key::ArrowLeft, Modifiers::CTRL) {
            self.jump(time - 30.0);
        } else if pressed(Key::ArrowLeft, none) {
            self.jump(time - 5.0);
        }
        if pressed(Key::ArrowRight, Modifiers::SHIFT) {
            self.jump(time + 60.0);
        } else if pressed(Key::ArrowRight, Modifiers::CTRL) {
            self.jump(time + 30.0);
        } else if pressed(Key::ArrowRight, none) {
            self.jump(time + 5.0);
        }
        if pressed(Key::ArrowUp, none) {
            self.louder(0.05);
        }
        if pressed(Key::ArrowDown, none) {
            self.louder(-0.05);
        }
        if pressed(Key::M, none) {
            self.toggle_mute();
            self.louder(0.0);
        }
        if pressed(Key::Enter, Modifiers::ALT) || !on_button && pressed(Key::Enter, none) || pressed(Key::F, none) || pressed(Key::F11, none) {
            self.full = !self.full;
        }
        if pressed(Key::T, none) {
            self.pin();
        }
        if pressed(Key::Home, none) {
            self.jump(0.0);
        }
        const TENTHS: [Key; 10] =
            [Key::Num0, Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9];
        for (n, key) in TENTHS.into_iter().enumerate() {
            if pressed(key, none)
                && let Some(d) = self.engine().and_then(Engine::duration)
            {
                self.jump(d * n as f64 / 10.0);
            }
        }
        if pressed(Key::B, none) {
            self.mark_ab();
            self.flash(glyph::REPEAT_ONE, ["", "A", "A-B"][self.loop_ab.0.iter().chain(&self.loop_ab.1).count()].into());
        }
        if self.kind == Kind::Video {
            if pressed(Key::S, none) {
                self.save_still();
            }
            if pressed(Key::V, none) {
                self.toggle_titles();
            }
            if pressed(Key::A, none) {
                self.next_track();
            }
            for (key, by) in [(Key::G, -0.5), (Key::H, 0.5)] {
                if pressed(key, none) {
                    self.delay = ((self.delay + by) * 10.0).round() / 10.0;
                    self.note();
                    self.flash(glyph::SUBTITLES, format!("Delay: {} s", trim(self.delay)));
                }
            }
        } else {
            if pressed(Key::S, none) {
                self.toggle_shuffle();
            }
            if pressed(Key::R, none) {
                self.next_repeat();
            }
        }
        if pressed(Key::Escape, none) {
            if self.drawer || self.side.open { (self.drawer, self.side.open) = (false, false) } else { self.full = false }
        }
        if self.kind == Kind::Video && pressed(Key::L, none) {
            self.drawer = !self.drawer;
            self.side.open &= !self.drawer;
        }
        if pressed(Key::N, none) || pressed(Key::PageDown, none) {
            self.next(ctx);
        }
        if pressed(Key::P, none) || pressed(Key::PageUp, none) {
            self.previous(ctx);
        }
        if pressed(Key::OpenBracket, none) {
            self.step_rate(false);
        }
        if pressed(Key::CloseBracket, none) {
            self.step_rate(true);
        }
        if pressed(Key::Backspace, none) {
            self.set_rate(1.0);
            self.flash(glyph::PLAY, "1x".into());
        }
    }

    // --- The queue ---

    fn save_still(&mut self) {
        let Some((size, rgba)) = self.engine().and_then(Engine::still) else { return };
        let name = self.current().map(library::title).unwrap_or_default();
        let time = clock(self.engine().map_or(0.0, Engine::time)).replace(':', "-");
        let folder = win::pictures().unwrap_or_else(std::env::temp_dir).join("Power Explorer");
        let path = folder.join(format!("{name} {time}.png"));
        let written = std::fs::create_dir_all(&folder).and_then(|()| write_png(&path, size, &rgba));
        let path = path.to_string_lossy().into_owned();
        self.message = Some(match written {
            Ok(()) => {
                let _ = crate::explorer::reveal(&path);
                (Status::Pass, format!("Saved the picture as {path}."))
            }
            Err(e) => (Status::Fail, format!("The picture could not be saved: {e}")),
        });
    }

    fn add(&mut self, files: Vec<String>) {
        let files: Vec<String> = files.into_iter().filter(|f| self.kind.plays(f)).collect();
        let first = self.queue.len();
        self.queue.extend(files);
        self.order.extend(first..self.queue.len());
        self.remember_session();
    }

    fn take_out(&mut self, ctx: &egui::Context, i: usize) {
        let playing = self.at == Some(i);
        self.queue.remove(i);
        self.order.retain(|&o| o != i);
        for o in &mut self.order {
            if *o > i {
                *o -= 1;
            }
        }
        match self.at {
            Some(a) if a > i => self.at = Some(a - 1),
            _ => {}
        }
        if self.queue.is_empty() {
            return self.clear();
        }
        if playing {
            let next = i.min(self.queue.len() - 1);
            self.load(ctx, next, true);
        }
        self.remember_session();
    }

    fn clear(&mut self) {
        self.note();
        if let Some(Ok(engine)) = &mut self.engine {
            engine.pause();
            engine.open("");
        }
        self.queue.clear();
        self.order.clear();
        self.at = None;
        self.loaded = false;
        self.full = false;
        self.subtitles = None;
        self.titles.clear();
        self.plate = None;
        self.message = None;
        self.memory.session.position = 0.0;
        self.remember_session();
    }

    fn save_playlist(&mut self) {
        let name = format!("Playlist {}", self.memory.playlists.len() + 1);
        self.memory.playlists.push(Playlist { name, paths: self.queue.clone() });
        self.dirty = true;
        self.view = 3;
        self.on_queue = false;
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        if self.engine.is_some() || self.dirty {
            self.save();
        }
    }
}

/// "1.25" without trailing zeros.
fn trim(n: f64) -> String {
    let s = format!("{n:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// How much is left, or that it was seen to the end.
fn left_note(seen: Option<&Seen>) -> String {
    match seen {
        Some(s) if s.finished || s.watched && s.resume_at().is_none() => "Watched".into(),
        Some(s) if s.resume_at().is_some() && s.duration > 0.0 => format!("{} left", clock(s.duration - s.position)),
        Some(s) if s.duration > 0.0 => clock(s.duration),
        _ => String::new(),
    }
}

/// The colours of a picture in a few dots, which drawn large make a soft ground for it. All about as
/// bright as each other, so that text over them stays easy to read.
fn wash(image: &ColorImage) -> ColorImage {
    const SIDE: usize = 10;
    let [w, h] = image.resolution();
    let pixels = image.pixels();
    let mut dots = Vec::with_capacity(SIDE * SIDE);
    for y in 0..SIDE {
        for x in 0..SIDE {
            // A wide look around each dot, so that no edge of the picture is left.
            let span = |at: usize, size: usize| {
                let middle = (2 * at + 1) * size / (2 * SIDE);
                (middle.saturating_sub(size / 5), (middle + size / 5).min(size.saturating_sub(1)))
            };
            let ((x0, x1), (y0, y1)) = (span(x, w), span(y, h));
            let (mut sum, mut count) = ([0u32; 3], 0);
            for py in (y0..=y1).step_by((h / 40).max(1)) {
                for px in (x0..=x1).step_by((w / 40).max(1)) {
                    let c = pixels[py * w + px];
                    for (s, v) in sum.iter_mut().zip([c.r(), c.g(), c.b()]) {
                        *s += v as u32;
                    }
                    count += 1;
                }
            }
            let [r, g, b] = sum.map(|s| (s / count.max(1)) as u8);
            let mut hsv = egui::ecolor::Hsva::from(Color32::from_rgb(r, g, b));
            hsv.s = (hsv.s * 1.35).min(0.85);
            hsv.v = 0.6;
            dots.push(Color32::from(hsv));
        }
    }
    ColorImage::new([SIDE, SIDE], dots)
}

fn filters(kind: Kind) -> Vec<win::Filter<'static>> {
    let patterns = |list: &[&str]| list.iter().map(|e| format!("*.{e}")).collect::<Vec<_>>().join(";");
    let (name, list): (&str, &[&str]) = match kind {
        Kind::Music => ("Music and playlists", &library::AUDIO),
        Kind::Video => ("Video and playlists", &library::VIDEO),
    };
    let with_lists: Vec<&str> = list.iter().chain(["m3u", "m3u8"].iter()).copied().collect();
    vec![(name, patterns(&with_lists)), ("All files", "*.*".to_owned())]
}

fn write_png(path: &Path, [w, h]: [usize; 2], rgba: &[u8]) -> std::io::Result<()> {
    let file = std::fs::File::create(path)?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), w as u32, h as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(std::io::Error::other)?;
    writer.write_image_data(rgba).map_err(std::io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pulling the picture asks to move the window. A click does not, nor does a pull that began on
    /// the controls, or in full screen.
    #[test]
    fn the_picture_moves_the_window() {
        let folder = crate::scratch::Scratch::new("pull");
        let mut player = Player::new(Kind::Video, None, Some(folder.join("video.json")));
        let ctx = egui::Context::default();
        crate::ui::install(&ctx, true);
        let mut time = 0.0;
        let mut pull = |player: &mut Player, from: egui::Pos2, by: f32| {
            let at = |x: f32| from + egui::vec2(x, 0.0);
            let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            let steps = [
                vec![],
                vec![egui::Event::PointerMoved(from)],
                vec![button(from, true)],
                vec![egui::Event::PointerMoved(at(by / 2.0))],
                vec![egui::Event::PointerMoved(at(by))],
                vec![button(at(by), false)],
            ];
            let mut asked = 0;
            for events in steps {
                time += 0.1;
                let screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0)));
                let input = egui::RawInput { screen_rect, time: Some(time), events, ..Default::default() };
                let out = ctx.run_ui(input, |ui| player.show_stage(ui));
                asked += out.viewport_output.values().flat_map(|v| &v.commands).filter(|c| **c == egui::ViewportCommand::StartDrag).count();
            }
            asked
        };
        let middle = egui::pos2(500.0, 300.0);
        assert_eq!(pull(&mut player, middle, 60.0), 1);
        assert_eq!(pull(&mut player, middle, 1.0), 0);
        assert_eq!(pull(&mut player, egui::pos2(500.0, 660.0), 60.0), 0);
        player.full = true;
        assert_eq!(pull(&mut player, middle, 60.0), 0);
    }

    /// A black and a white picture give the same grey, and a red one stays red.
    #[test]
    fn washes_are_even() {
        let of = |color| wash(&ColorImage::filled([64, 48], color)).pixels()[0];
        assert_eq!(of(Color32::BLACK), of(Color32::WHITE));
        let red = of(Color32::from_rgb(200, 30, 30));
        assert!(red.r() > red.g() + 60 && red.g() == red.b(), "{red:?}");
    }

    #[test]
    fn the_choice_of_subtitles_is_remembered() {
        assert_eq!(Wish::read("off"), Wish::Off);
        assert_eq!(Wish::read("track 3"), Wish::Inside(3));
        assert_eq!(Wish::read(r"C:\track 3.srt"), Wish::File);
    }

    #[test]
    fn times_read_well() {
        assert_eq!(clock(5.4), "0:05");
        assert_eq!(clock(754.0), "12:34");
        assert_eq!(clock(3723.0), "1:02:03");
        assert_eq!(trim(1.25), "1.25");
        assert_eq!(trim(2.0), "2");
        assert_eq!(trim(0.5), "0.5");
    }
}
