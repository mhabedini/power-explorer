//! Plays one file through FFmpeg. Three threads work for it: one reads the file ahead, one decodes
//! the pictures and one the sound, which the speakers then fetch. They meet in [`State`].
//!
//! The clock runs by itself and is kept in step with what is heard, and the window shows the
//! picture that is due by the clock. A jump gives the state a new `turn`, by which each thread sees
//! that what it holds belongs to the place before.

use super::ffmpeg::{self, Decoder, Frame, Got, How, Input, Mixer, Packet, Parameters, Scaler, layout::*};
use super::loud::Loud;
use super::screen::{self, Look, Screen};
use super::stretch::Stretch;
use super::subs::{self, Cue};
use super::web::{self, Opened};
use super::{join, links, torrent};
use crate::i18n;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use eframe::egui::{self, ColorImage};
use eframe::egui_wgpu::RenderState;
use std::cell::Cell;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Seconds read ahead: when less than the first is left, up to the second is read in one go, so
/// that a drive can rest between.
const READ_LOW: f64 = 5.0;
const READ_HIGH: f64 = 15.0;
/// Seconds to have before it goes on, after it ran dry.
const STORE: f64 = 2.5;
/// Bytes read ahead at most, and when one stream still lacks everything.
const READ_MOST: usize = 96 << 20;
const READ_LAST: usize = 256 << 20;
/// Seconds of sound decoded ahead, and before it starts to play.
const SOUND_AHEAD: f64 = 0.25;
const SOUND_START: f64 = 0.08;
/// Pictures decoded ahead: this many, or as many as fit in this many bytes, but at least three.
const PICTURES: usize = 8;
const PICTURE_BYTES: usize = 64 << 20;
/// Seconds by which sound and clock may differ before one of them is set by force.
const APART: f64 = 0.08;
/// The speakers are let go after a pause of this long, so that the computer may sleep.
const REST: Duration = Duration::from_secs(2);
/// How often a file with missing parts is looked at again.
const GROWS: Duration = Duration::from_secs(4);

/// Nothing is heard, for the picture tour and the tests.
pub static SILENT: AtomicBool = AtomicBool::new(cfg!(test));

/// Why a file does not play.
#[derive(Clone, Debug, PartialEq)]
pub enum Trouble {
    Missing,
    Denied,
    /// Protected against copying.
    Locked,
    /// Not a media file, or a broken one.
    Unknown,
    /// Nothing decodes this format.
    NoDecoder(String),
    Other(String),
    /// Of a link, in words for the user.
    Link(String),
}

impl Trouble {
    fn from(code: i32) -> Self {
        match code {
            AVERROR_ENOENT => Self::Missing,
            AVERROR_EACCES => Self::Denied,
            AVERROR_INVALIDDATA | AVERROR_DEMUXER_NOT_FOUND | AVERROR_EOF => Self::Unknown,
            _ => Self::Other(ffmpeg::meaning(code)),
        }
    }

    pub fn text(&self) -> String {
        match self {
            Self::Missing => "The file is no longer there.".into(),
            Self::Denied => "Windows did not let the player open this file. Another program may be using it.".into(),
            Self::Locked => "This file is protected against copying, so it can only be played by the shop's own app.".into(),
            Self::Unknown => "This is not a media file, or it is damaged.".into(),
            Self::NoDecoder(format) => format!("The player has no decoder for this format: {format}"),
            Self::Other(why) => format!("The file could not be played: {why}"),
            Self::Link(why) => why.clone(),
        }
    }
}

/// What the engine said since it was last asked.
#[derive(Default, Debug)]
pub struct Heard {
    pub loaded: bool,
    pub ended: bool,
    pub error: Option<Trouble>,
    pub missing: Option<Gap>,
}

/// A part that the file does not have, as when a download stopped half way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gap {
    /// A jump led into it, so it plays on from where it was.
    There,
    /// What was playing goes no further, and is paused.
    Ahead,
    /// What came over the network comes no more.
    Lost,
}

impl Gap {
    pub fn text(self) -> &'static str {
        match self {
            Self::There => "This file is not complete. The part you chose is missing from it.",
            Self::Ahead => "This file is not complete. What comes next is missing from it.",
            Self::Lost => "The connection was lost. Press play to try again.",
        }
    }
}

/// One track of sound or of subtitles in the file.
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    /// The stream number in the file.
    pub stream: u32,
    pub on: bool,
    words: bool,
    label: Label,
}

impl Track {
    /// "Director's comments (English)", in the language of the window.
    pub fn name(&self) -> String {
        let l = &self.label;
        let language = l.language.as_deref().and_then(i18n::language);
        let name = match (&l.title, language) {
            (Some(t), Some(l)) if !t.to_lowercase().contains(&l.to_lowercase()) => format!("{t} ({l})"),
            (Some(t), _) => t.clone(),
            (None, Some(l)) => l,
            (None, None) if self.words => i18n::tr(&format!("Subtitles {}", l.number)),
            (None, None) => i18n::tr(&format!("Track {}", l.number)),
        };
        l.note.map_or(name.clone(), |note| format!("{name} · {}", i18n::tr(note)))
    }
}

/// What the file says about a track.
#[derive(Clone, Debug, PartialEq)]
struct Label {
    title: Option<String>,
    language: Option<String>,
    number: usize,
    note: Option<&'static str>,
}

/// Subtitles that are pictures, as on DVD and Blu-ray.
pub struct Plate {
    pub id: u64,
    start: f64,
    end: f64,
    /// The screen they were made for, in pixels, and whether that is the picture itself.
    pub whole: [u32; 2],
    pub fits: bool,
    /// Where each part goes on it.
    pub parts: Vec<([u32; 2], ColorImage)>,
}

// --- What the threads share ---

struct Clock {
    at: f64,
    since: Option<Instant>,
    rate: f64,
}

impl Clock {
    fn now(&self) -> f64 {
        self.at + self.since.map_or(0.0, |s| s.elapsed().as_secs_f64() * self.rate)
    }

    fn set(&mut self, to: f64) {
        self.at = to;
        self.since = self.since.map(|_| Instant::now());
    }

    fn run(&mut self, on: bool) {
        if on != self.since.is_some() {
            self.at = self.now();
            self.since = on.then(Instant::now);
        }
    }

    fn speed(&mut self, rate: f64) {
        if rate != self.rate {
            self.set(self.now());
            self.rate = rate;
        }
    }
}

/// What is read of one stream and not yet decoded.
#[derive(Default)]
struct Lane {
    on: Option<usize>,
    packets: VecDeque<(Packet, f64)>,
    bytes: usize,
    /// The decoder has given out everything.
    done: bool,
}

impl Lane {
    fn seconds(&self) -> f64 {
        match (self.packets.front(), self.packets.back()) {
            (Some(a), Some(b)) => (b.1 - a.1).max(0.0),
            _ => 0.0,
        }
    }

    fn put(&mut self, packet: Packet, time: f64) {
        self.bytes += packet.get().size as usize;
        self.packets.push_back((packet, time));
    }

    fn take(&mut self) -> Option<Packet> {
        let (packet, _) = self.packets.pop_front()?;
        self.bytes -= packet.get().size as usize;
        Some(packet)
    }

    fn clear(&mut self) {
        self.packets.clear();
        self.bytes = 0;
        self.done = false;
    }
}

/// A decoded picture that waits for its time.
struct Shot {
    frame: Frame,
    look: Look,
    at: f64,
    bytes: usize,
    /// Copied from the graphics card into memory of our own, which can be used again.
    ours: bool,
}

/// Decoded sound that waits for the speakers.
struct Chunk {
    sound: Vec<f32>,
    /// Samples already played, and the time in the file of the first of all.
    played: usize,
    time: f64,
    rate: f64,
}

struct State {
    /// The user wants it to play.
    playing: bool,
    rate: f64,
    /// Goes up with each jump.
    turn: u32,
    /// A jump the reader has not made yet, and where the last one went.
    jump: Option<f64>,
    target: f64,
    /// Where it played before the jump, to go back to when that leads nowhere.
    before: Option<f64>,
    /// Set by each jump, so that the reader stops waiting for the drive.
    again: Arc<AtomicBool>,
    clock: Clock,
    /// Enough is decoded to start, and the clock runs if `playing`.
    ready: bool,
    ended: bool,
    /// The file is read to its end.
    all_read: bool,
    /// It is not the end, only the last there is before a missing part.
    cut: bool,
    /// Such a part was met, so it is worth looking for all of them. These are their times.
    suspect: bool,
    gaps: Arc<Vec<(f64, f64)>>,
    /// Places of a file that arrives, with their times.
    index: Arc<Vec<(u64, f64)>>,
    /// The reader is catching up. When not, a stream without packets has none here.
    filling: bool,
    sound: Lane,
    video: Lane,
    chunks: VecDeque<Chunk>,
    /// Samples in one second of the sound, over all channels.
    pace: f64,
    shots: VecDeque<Shot>,
    /// Memory of pictures that were shown.
    spare: Vec<Frame>,
    /// A picture was shown since the last jump.
    shown: bool,
    /// When the last sound and picture end.
    sound_end: f64,
    video_end: f64,
    loaded: bool,
    /// It comes over the network, so it may have to wait.
    arrives: bool,
    /// It ran dry, and waits for a little store before it goes on.
    ran_dry: bool,
    duration: Option<f64>,
    /// The size of the pictures as they are stored.
    size: [u32; 2],
    tracks: Vec<(usize, Label)>,
    /// The subtitles, and whether they are words.
    titles: Vec<(usize, Label, bool)>,
    title: Option<usize>,
    cues: HashMap<usize, Vec<Cue>>,
    plates: Vec<Arc<Plate>>,
    heard: Heard,
}

impl State {
    fn new() -> Self {
        Self {
            playing: false,
            rate: 1.0,
            turn: 0,
            jump: None,
            target: 0.0,
            before: None,
            again: Arc::new(AtomicBool::new(false)),
            clock: Clock { at: 0.0, since: None, rate: 1.0 },
            ready: false,
            ended: false,
            all_read: false,
            cut: false,
            suspect: false,
            gaps: Arc::default(),
            index: Arc::default(),
            filling: true,
            sound: Lane::default(),
            video: Lane::default(),
            chunks: VecDeque::new(),
            pace: 96000.0,
            shots: VecDeque::new(),
            spare: Vec::new(),
            shown: false,
            sound_end: 0.0,
            video_end: 0.0,
            loaded: false,
            arrives: false,
            ran_dry: false,
            duration: None,
            size: [0, 0],
            tracks: Vec::new(),
            titles: Vec::new(),
            title: None,
            cues: HashMap::new(),
            plates: Vec::new(),
            heard: Heard::default(),
        }
    }

    /// Leaves everything and starts again at `to`.
    fn go(&mut self, to: f64) {
        if self.ready {
            self.before = Some(self.clock.now());
        }
        self.again.store(true, Relaxed);
        self.turn = self.turn.wrapping_add(1);
        self.jump = Some(to);
        self.target = to;
        self.sound.clear();
        self.video.clear();
        self.chunks.clear();
        while let Some(shot) = self.shots.pop_front() {
            self.keep(shot);
        }
        self.shown = false;
        self.ready = false;
        self.ended = false;
        (self.all_read, self.cut) = (false, false);
        self.filling = true;
        self.ran_dry = false;
        (self.sound_end, self.video_end) = (0.0, 0.0);
        self.clock.run(false);
        self.clock.set(to);
    }

    /// The file has nothing where the last jump went, so it goes back.
    fn turn_back(&mut self) {
        self.heard.missing = Some(if self.arrives { Gap::Lost } else { Gap::There });
        self.suspect = true;
        match self.before.take() {
            Some(at) => self.go(at),
            None if self.target > 0.0 => self.go(0.0),
            None => (self.jump, self.all_read, self.cut) = (None, true, true),
        }
    }

    /// Keeps the memory of a picture that is done with.
    fn keep(&mut self, shot: Shot) {
        if shot.ours && self.spare.len() < 3 {
            self.spare.push(shot.frame);
        }
    }

    /// Nothing comes for this stream, though the file goes on.
    fn is_dry(&self, lane: &Lane) -> bool {
        !self.filling && !self.all_read && lane.packets.is_empty()
    }

    fn sound_ahead(&self) -> f64 {
        self.chunks.iter().map(|c| c.sound.len() - c.played).sum::<usize>() as f64 / self.pace
    }

    /// Starts the clock once there is something to hear and to see.
    fn start_if_ready(&mut self) {
        if self.ready || !self.loaded || self.jump.is_some() {
            return;
        }
        if self.ran_dry && self.filling && !self.all_read && self.stored() < STORE {
            return;
        }
        let sound = self.sound.on.is_none() || self.sound.done || self.is_dry(&self.sound) || self.sound_ahead() >= SOUND_START;
        let video = self.video.on.is_none() || self.video.done || self.is_dry(&self.video) || self.shown || !self.shots.is_empty();
        if sound && video {
            self.ready = true;
            self.ran_dry = false;
            self.clock.run(self.playing);
        }
    }

    /// Seconds that are read and not yet decoded, of the stream that has the least.
    fn stored(&self) -> f64 {
        [&self.sound, &self.video].iter().filter(|l| l.on.is_some() && !l.done).map(|l| l.seconds()).fold(f64::INFINITY, f64::min)
    }

    /// Stops the clock when the network is too slow, until there is something again.
    fn mind_the_network(&mut self) {
        if !self.arrives || !self.ready || !self.playing || self.all_read || !self.filling || self.ended {
            return;
        }
        let now = self.clock.now();
        let sound = self.sound.on.is_some() && !self.sound.done && self.sound.packets.is_empty() && self.sound_ahead() <= 0.02;
        let video = self.video.on.is_some() && !self.video.done && self.video.packets.is_empty() && self.video_end <= now;
        if sound || video {
            self.ready = false;
            self.ran_dry = true;
            self.clock.run(false);
        }
    }

    /// Room for another decoded picture. Ones that were never fetched make room when they are over,
    /// as when the window is minimised.
    fn has_room(&mut self) -> bool {
        let full = |s: &Self| s.shots.len() >= PICTURES || s.shots.len() >= 3 && s.shots.iter().map(|s| s.bytes).sum::<usize>() > PICTURE_BYTES;
        let now = self.clock.now();
        while full(self) && self.ready && self.shots.get(1).is_some_and(|next| next.at <= now) {
            if let Some(old) = self.shots.pop_front() {
                self.keep(old);
            }
        }
        !full(self)
    }

    /// Whether the reader should go on.
    fn wants_more(&mut self) -> bool {
        let lanes = [&self.sound, &self.video];
        let on = || lanes.iter().filter(|l| l.on.is_some());
        let least = on().map(|l| l.seconds()).fold(f64::INFINITY, f64::min) / self.rate.max(1.0);
        let bytes = self.sound.bytes + self.video.bytes;
        let empty = on().any(|l| l.packets.is_empty());
        // The network is less even than a drive.
        let more = if self.arrives { 3.0 } else { 1.0 };
        let enough = least >= more * if self.filling { READ_HIGH } else { READ_LOW };
        let full = bytes >= if empty { READ_LAST } else { READ_MOST };
        // Once full, only a good part of it used up makes it read again.
        let still_full = !self.filling && bytes >= READ_MOST / 2;
        self.filling = !(enough || full || still_full);
        self.filling
    }

    /// Whether everything was heard and seen.
    fn is_over(&self) -> bool {
        let now = self.clock.now();
        let sound = self.sound.on.is_none() || self.sound.done && self.chunks.is_empty() && now >= self.sound_end;
        let video = self.video.on.is_none() || self.video.done && now >= self.video_end;
        self.all_read && self.ready && sound && video
    }
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
    /// Also read by FFmpeg while it waits for the drive.
    stop: Arc<AtomicBool>,
    /// The loudness, as the bits of a number from 0 to 2.
    volume: Arc<AtomicU32>,
    /// Quiet sound is made louder.
    even: Arc<AtomicBool>,
    /// The speakers are gone and must be found again.
    broken: AtomicBool,
    wake: egui::Context,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn wait<'a>(&self, state: MutexGuard<'a, State>, most: Duration) -> MutexGuard<'a, State> {
        self.changed.wait_timeout(state, most).unwrap_or_else(|e| e.into_inner()).0
    }

    fn stopped(&self) -> bool {
        self.stop.load(Relaxed)
    }

    /// The next sound for the speakers. `later` is how long it takes until it is heard.
    fn fill(&self, out: &mut [f32], channels: usize, later: f64, loud: &mut Loud) {
        let volume = if self.stopped() { 0.0 } else { f32::from_bits(self.volume.load(Relaxed)) };
        let mut done = 0;
        let mut s = self.lock();
        s.mind_the_network();
        if s.playing && s.ready && !s.ended && !self.stopped() {
            if let Some(head) = s.chunks.front() {
                let time = head.time + head.played as f64 / s.pace * head.rate;
                let off = time - (s.clock.now() + later * s.clock.rate);
                if off > APART {
                    // This sound belongs later in the film.
                    done = ((off / head.rate * s.pace) as usize / channels * channels).min(out.len());
                    out[..done].fill(0.0);
                } else {
                    // A little at a time, so that the pictures run smoothly.
                    let by = if off < -APART { off } else { off * 0.05 };
                    let now = s.clock.now();
                    s.clock.set(now + by);
                }
            }
            while done < out.len() {
                let Some(chunk) = s.chunks.front_mut() else { break };
                let count = (chunk.sound.len() - chunk.played).min(out.len() - done);
                out[done..done + count].copy_from_slice(&chunk.sound[chunk.played..chunk.played + count]);
                chunk.played += count;
                done += count;
                let (rate, over) = (chunk.rate, chunk.played >= chunk.sound.len());
                s.clock.speed(rate);
                if over {
                    s.chunks.pop_front();
                }
            }
            if done < out.len() {
                if s.sound.done || s.is_dry(&s.sound) {
                    let rate = s.rate;
                    s.clock.speed(rate);
                } else {
                    // The decoder fell behind: everything waits for it.
                    s.ready = false;
                    s.clock.run(false);
                }
            }
        }
        let hz = (s.pace / channels as f64) as f32;
        drop(s);
        self.changed.notify_all();
        #[cfg(test)]
        tests::PLAYED.lock().unwrap().push((Instant::now() + Duration::from_secs_f64(later), out[..done].to_vec()));

        let (sound, rest) = out.split_at_mut(done);
        loud.shape(sound, rest, channels, hz, volume, self.even.load(Relaxed));
    }
}

// --- Reading ---

/// What the reader found out about the file, for the decoders.
struct Known {
    sound: HashMap<usize, Parameters>,
    video: Option<(Parameters, Shape)>,
}

/// The shape of the pictures, and how long each stays when the file does not say.
#[derive(Clone, Copy)]
struct Shape {
    pixel: AVRational,
    angle: u32,
    lasts: f64,
}

fn look_at(input: &Input, shared: &Shared, pictures: bool) -> Result<Known, Trouble> {
    let count = input.streams().len();
    let parameters: Vec<Parameters> = (0..count).filter_map(|i| input.parameters(i)).collect();
    let disposition: Vec<i32> = input.streams().iter().map(|s| s.disposition).collect();
    let of_kind = |kind: i32| (0..count).filter(move |&i| parameters_kind(input, i) == kind);
    if parameters.iter().any(Parameters::is_locked) {
        return Err(Trouble::Locked);
    }

    let video = input.best(AVMEDIA_TYPE_VIDEO).filter(|&i| pictures && disposition[i] & AV_DISPOSITION_ATTACHED_PIC == 0);
    let sound = input.best(AVMEDIA_TYPE_AUDIO);
    if video.is_none() && sound.is_none() {
        let stuck = parameters.iter().find(|p| [AVMEDIA_TYPE_VIDEO, AVMEDIA_TYPE_AUDIO].contains(&p.get().codec_type));
        return Err(match stuck {
            Some(p) if p.get().codec_id != AV_CODEC_ID_NONE => Trouble::NoDecoder(p.format().unwrap_or_default()),
            _ => Trouble::Unknown,
        });
    }

    let label = |i: usize, number: usize, note: Option<&'static str>| Label {
        title: input.note(Some(i), c"title"),
        language: input.note(Some(i), c"language"),
        number,
        note,
    };
    let tracks = of_kind(AVMEDIA_TYPE_AUDIO)
        .filter(|&i| parameters[i].can_be_decoded())
        .enumerate()
        .map(|(n, i)| {
            let surround = parameters[i].get().ch_layout.nb_channels > 2;
            (i, label(i, n + 1, surround.then_some("surround")))
        })
        .collect();
    let titles: Vec<(usize, Label, bool)> = of_kind(AVMEDIA_TYPE_SUBTITLE)
        .filter(|&i| parameters[i].can_be_decoded())
        .enumerate()
        .map(|(n, i)| {
            let forced = disposition[i] & AV_DISPOSITION_FORCED != 0;
            (i, label(i, n + 1, forced.then_some("foreign parts only")), parameters[i].is_text())
        })
        .collect();
    // Subtitles that the film itself wants shown.
    let title = titles
        .iter()
        .map(|t| t.0)
        .find(|&i| disposition[i] & (AV_DISPOSITION_DEFAULT | AV_DISPOSITION_FORCED) != 0)
        .filter(|_| video.is_some());

    let mut s = shared.lock();
    (s.tracks, s.titles, s.title) = (tracks, titles, title);
    (s.sound.on, s.video.on) = (sound, video);
    s.duration = input.duration();
    s.size = video.map_or([0, 0], |i| [parameters[i].get().width, parameters[i].get().height].map(|n| n.max(0) as u32));
    drop(s);

    let shape = |i: usize| {
        let stream = input.streams()[i];
        let rate = ffmpeg::seconds(stream.avg_frame_rate);
        let lasts = if rate > 0.1 { 1.0 / rate } else { 0.04 };
        Shape { pixel: stream.sample_aspect_ratio, angle: parameters[i].angle(), lasts }
    };
    let video = video.and_then(|i| Some((input.parameters(i)?, shape(i))));
    let sound = parameters.into_iter().enumerate().filter(|(_, p)| p.get().codec_type == AVMEDIA_TYPE_AUDIO).collect();
    Ok(Known { sound, video })
}

fn parameters_kind(input: &Input, i: usize) -> i32 {
    input.streams().get(i).and_then(|s| unsafe { s.codecpar.as_ref() }).map_or(-1, |p| p.codec_type)
}

/// A file, or what a link leads to.
fn open_any(path: &str, shared: &Arc<Shared>) -> Result<Input, Trouble> {
    let stop = &shared.stop;
    if let Some(file) = links::local(path) {
        return Input::open(&file.to_string_lossy(), stop).map_err(Trouble::from);
    }
    shared.lock().arrives = true;
    let name = links::file_name(path);
    let what = |code: i32| match Trouble::from(code) {
        // The site said why, and FFmpeg only that it could not read.
        Trouble::Other(_) if let Some(why) = web::why(path) => Trouble::Link(why),
        Trouble::Unknown | Trouble::Missing => Trouble::Link("What this link gives is not a video or song that can be played.".into()),
        other => other,
    };
    if links::is_torrent(path) {
        let body = torrent::shelf().open(path, stop).map_err(Trouble::Link)?;
        return Input::arriving(body, &name, stop).map_err(what);
    }
    let store = web::store();
    match store.open(path, stop).map_err(Trouble::Link)? {
        Opened::File(body) => Input::arriving(body, &name, stop).map_err(what),
        Opened::Pair(bodies) => {
            let mut all = bodies.into_iter().map(|b| Input::arriving(b, &name, stop).map_err(what));
            let mut film = all.next().unwrap_or(Err(Trouble::Unknown))?;
            if let Some(sound) = all.next() {
                film.beside(sound?);
            }
            Ok(film)
        }
        Opened::Stream { list, url, kind } => {
            let saved = store.begin_stream(path, path).map_err(Trouble::Link)?;
            let input = Input::stream(list, &url, kind, saved.piece_folder(), links::pause_flag(path), stop).map_err(what);
            match &input {
                Ok(input) if input.duration().is_some() => {
                    let shared = shared.clone();
                    std::thread::spawn(move || {
                        crate::files::lower_priority();
                        // The player goes first.
                        let may = || {
                            let mut s = shared.lock();
                            while !shared.stopped() && !(s.ready && (!s.filling || s.stored() > STORE) || s.all_read) {
                                s = shared.wait(s, Duration::from_millis(200));
                            }
                            !shared.stopped()
                        };
                        if may() {
                            join::join(&saved, &shared.stop, may);
                            shared.wake.request_repaint();
                        }
                    });
                }
                // A broadcast has no end, so there is no file to make of it.
                _ => store.drop_stream(path),
            }
            input
        }
    }
}

/// Opens the file, starts the decoders, and reads until told to stop.
fn read(shared: Arc<Shared>, path: String, pictures: bool) {
    let opened = open_any(&path, &shared).and_then(|input| {
        let known = look_at(&input, &shared, pictures)?;
        Ok((input, known))
    });
    let (mut input, known) = match opened {
        Ok(o) => o,
        Err(trouble) => {
            if !shared.stopped() {
                shared.lock().heard.error = Some(trouble);
                shared.wake.request_repaint();
            }
            return;
        }
    };
    let bases: Vec<f64> = input.streams().iter().map(|s| ffmpeg::seconds(s.time_base)).collect();
    let mut titles: HashMap<usize, Decoder> = HashMap::new();
    let title_parameters: HashMap<usize, Parameters> =
        shared.lock().titles.iter().filter_map(|t| Some((t.0, input.parameters(t.0)?))).collect();

    let raw = known.video.as_ref().is_some_and(|v| v.0.get().codec_id == AV_CODEC_ID_RAWVIDEO);
    if let Some((parameters, shape)) = known.video {
        let shared = shared.clone();
        std::thread::spawn(move || Pictures::new(shared, parameters, shape).run());
    }
    if let Some(map) = input.map(&path) {
        let shared = shared.clone();
        std::thread::spawn(move || find_gaps(&shared, map));
    }
    if !known.sound.is_empty() {
        let shared = shared.clone();
        std::thread::spawn(move || Sounds::new(shared, known.sound).run());
    }
    {
        let index = Arc::new(if shared.lock().arrives { input.index() } else { Vec::new() });
        let mut s = shared.lock();
        s.index = index;
        s.loaded = true;
        s.heard.loaded = true;
        choose_streams(&mut input, &s);
    }
    shared.changed.notify_all();
    shared.wake.request_repaint();

    input.heed(shared.lock().again.clone());
    let start = input.start();
    let may_skip = input.may_skip_in_time();
    // What is taken off the times of the file, so that it starts at zero and never skips.
    let mut off = start;
    let mut last: Option<f64> = None;
    let mut failures = 0;
    let mut turn = 0;
    // Something came since the last jump. After a hole, nothing can be decoded up to a key picture.
    let (mut found, mut broken) = (false, false);
    let blank = |p: &Packet, s: &State| s.video.on == Some(p.get().stream_index as usize) && !raw && p.is_blank();
    loop {
        let mut s = shared.lock();
        loop {
            if shared.stopped() {
                return;
            }
            if s.jump.is_some() || !s.all_read && s.wants_more() {
                break;
            }
            s.start_if_ready();
            s.mind_the_network();
            if s.is_over() && s.cut {
                if s.playing {
                    s.playing = false;
                    s.clock.run(false);
                    s.heard.missing = Some(if s.arrives { Gap::Lost } else { Gap::Ahead });
                    shared.wake.request_repaint();
                }
            } else if s.is_over() && !s.ended {
                s.ended = true;
                s.clock.run(false);
                s.heard.ended = true;
                shared.wake.request_repaint();
            }
            // Near the end it looks often, so that the next file starts at once.
            let most = if s.all_read && s.playing && !s.ended { 15 } else { 200 };
            s = shared.wait(s, Duration::from_millis(most));
        }
        if let Some(to) = s.jump {
            turn = s.turn;
            s.again.store(false, Relaxed);
            choose_streams(&mut input, &s);
            let video = s.video.on;
            drop(s);
            let went = match video {
                Some(i) if may_skip => seek_to_key(&mut input, i, bases[i], start, to),
                _ => input.seek(to + start),
            };
            titles.clear();
            let mut s = shared.lock();
            if s.turn == turn {
                s.jump = None;
                if !went && input.is_missing() {
                    s.turn_back();
                } else if went && let Some(at) = input.late() {
                    // What lies before that is missing.
                    s.target = at - start;
                    s.clock.set(at - start);
                } else if !went && let Some(at) = last {
                    // It cannot be done in this file, so it goes on from where it was.
                    s.target = at;
                    s.clock.set(at);
                }
            }
            off = start;
            last = None;
            (found, broken) = (false, false);
            shared.changed.notify_all();
            continue;
        }
        drop(s);

        let mut packet = match input.read() {
            Ok(p) => p,
            Err(code) => {
                failures += 1;
                // A damaged part is passed over.
                let missing = input.is_missing();
                if code == AVERROR_EOF || failures > 200 || missing || shared.stopped() {
                    let mut s = shared.lock();
                    // A film that was cut short ends long before its time. Broadcasts do not say theirs.
                    let length = s.duration.filter(|_| s.video.on.is_some() && !may_skip).unwrap_or(0.0);
                    let short = match last {
                        Some(last) if found => last < length - (length * 0.05).max(10.0),
                        _ => s.target < length - 1.0,
                    };
                    if s.turn != turn {
                    } else if !found && (missing || short) {
                        s.turn_back();
                    } else {
                        (s.all_read, s.cut) = (true, missing || short);
                        s.suspect |= s.cut;
                    }
                    failures = 0;
                    shared.changed.notify_all();
                }
                continue;
            }
        };
        failures = 0;
        let p = packet.get();
        let stream = p.stream_index as usize;
        let base = bases.get(stream).copied().unwrap_or(0.0);
        if base <= 0.0 {
            continue;
        }
        let stamp = if p.dts != AV_NOPTS_VALUE { p.dts } else { p.pts };
        let mut time = if stamp == AV_NOPTS_VALUE { last.unwrap_or(0.0) } else { stamp as f64 * base - off };
        if may_skip && let Some(before) = last && (time - before).abs() > 10.0 {
            off += time - before;
            time = before;
        }
        packet.shift(-(off / base).round() as i64);

        if let Some(parameters) = title_parameters.get(&stream) {
            take_title(&shared, &mut titles, parameters, stream, &packet, turn);
            continue;
        }
        let mut s = shared.lock();
        if s.turn != turn {
            continue;
        }
        if blank(&packet, &s) {
            broken = true;
            continue;
        }
        if s.sound.on == Some(stream) {
            // Sound alone may be silence.
            found |= s.video.on.is_none() || !packet.is_blank();
            s.sound.put(packet, time);
        } else if s.video.on == Some(stream) {
            broken &= packet.get().flags & AV_PKT_FLAG_KEY == 0;
            if broken {
                continue;
            }
            found = true;
            s.video.put(packet, time);
        } else {
            continue;
        }
        last = Some(time);
        if s.arrives {
            s.start_if_ready();
        }
        drop(s);
        shared.changed.notify_all();
    }
}

/// Looks for missing parts of the film beside its playing, which goes first at the drive.
fn find_gaps(shared: &Shared, mut map: ffmpeg::Map) {
    let quiet = |s: &State| s.ready && s.jump.is_none();
    let go_on = || {
        let mut s = shared.lock();
        while !quiet(&s) && !shared.stopped() {
            s = shared.wait(s, Duration::from_millis(200));
        }
        !shared.stopped()
    };
    if map.seems_whole(go_on) {
        // It may still lack a small part, which is noticed when it is met.
        let mut s = shared.lock();
        while !s.suspect && !shared.stopped() {
            s = shared.wait(s, Duration::from_secs(5));
        }
    }
    while let Some(gaps) = map.gaps(go_on) {
        let whole = gaps.is_empty();
        let base = shared.lock().duration.unwrap_or(0.0);
        shared.lock().gaps = Arc::new(gaps.into_iter().filter(|g| g.0 < base).collect());
        shared.wake.request_repaint();
        if whole {
            return;
        }
        // The file may still be downloaded, by this program or another one. A few small looks tell.
        loop {
            let next = Instant::now() + GROWS;
            let mut s = shared.lock();
            while !shared.stopped() && Instant::now() < next {
                s = shared.wait(s, GROWS);
            }
            drop(s);
            if shared.stopped() {
                return;
            }
            if map.has_grown() {
                break;
            }
        }
    }
}

fn yet_to_come(stands: &links::Stands, index: &[(u64, f64)], length: f64) -> Vec<(f32, f32)> {
    let here: Vec<(f32, f32)> = match stands {
        links::Stands::Shares(all) => all.clone(),
        links::Stands::Bytes(all, size) => {
            let share = |at: u64| {
                let near = |at: u64, size: u64| (at as f64 / size.max(1) as f64) as f32;
                if index.is_empty() || length <= 0.0 {
                    return near(at, *size);
                }
                // Between two places of which the time is known it is as good as even.
                let next = index.partition_point(|e| e.0 <= at);
                let (from, a) = if next == 0 { return 0.0 } else { index[next - 1] };
                let (to, b) = index.get(next).copied().unwrap_or((*size, length));
                ((a + (b - a) * near(at - from, to.saturating_sub(from)).min(1.0) as f64) / length).clamp(0.0, 1.0) as f32
            };
            all.iter().map(|r| (share(r.0), share(r.1))).collect()
        }
    };
    // Smaller ones are not seen.
    const LEAST: f32 = 0.003;
    let (mut gaps, mut from) = (Vec::new(), 0.0f32);
    for (a, b) in here.into_iter().chain([(1.0, 1.0)]) {
        if a - from > LEAST {
            gaps.push((from, a));
        }
        from = from.max(b);
    }
    gaps
}

/// Broadcast files have no list of the pictures that can be decoded alone, so a jump lands anywhere.
/// Goes back until there is such a picture before `to`, from which the way to it is decoded.
fn seek_to_key(input: &mut Input, video: usize, base: f64, start: f64, to: f64) -> bool {
    for back in [0.0, 1.0, 3.0, 8.0, 20.0, 60.0] {
        let from = start + (to - back).max(0.0);
        if !input.seek(from) {
            return false;
        }
        while let Ok(packet) = input.read() {
            let p = packet.get();
            if p.stream_index as usize != video || packet.is_blank() {
                continue;
            }
            let time = if p.pts != AV_NOPTS_VALUE { p.pts as f64 * base - start } else { to };
            if time > to + 0.001 {
                break;
            }
            if p.flags & AV_PKT_FLAG_KEY != 0 {
                return input.seek(from);
            }
        }
        if input.is_missing() {
            return false;
        }
        if to <= back {
            break;
        }
    }
    input.seek(start + to)
}

/// Tells FFmpeg which streams are wanted. Subtitles in words are all read, so that changing between
/// them needs no jump.
fn choose_streams(input: &mut Input, s: &State) {
    let titles: Vec<usize> = s.titles.iter().filter(|t| t.2 || s.title == Some(t.0)).map(|t| t.0).collect();
    let (sound, video) = (s.sound.on, s.video.on);
    input.only(|i| sound == Some(i) || video == Some(i) || titles.contains(&i));
}

/// Decodes subtitles right away, since they are few and small.
fn take_title(shared: &Shared, decoders: &mut HashMap<usize, Decoder>, of: &Parameters, stream: usize, packet: &Packet, turn: u32) {
    let decoder = match decoders.entry(stream) {
        std::collections::hash_map::Entry::Occupied(d) => d.into_mut(),
        std::collections::hash_map::Entry::Vacant(d) => match Decoder::open(of, How::One) {
            Ok(new) => d.insert(new),
            Err(_) => return,
        },
    };
    let p = packet.get();
    let base = ffmpeg::seconds(of.base);
    if p.pts == AV_NOPTS_VALUE {
        return;
    }
    let time = p.pts as f64 * base;
    let lasts = p.duration.max(0) as f64 * base;
    let mut found = None;
    decoder.subtitle(packet, |sub| {
        let parts: Vec<_> = ffmpeg::parts(sub).filter(|r| r.kind == SUBTITLE_BITMAP).filter_map(title_picture).collect();
        // Without an end of its own it stays until the next one.
        let ends = match sub.end_display_time {
            0 if lasts > 0.0 => lasts,
            0 | u32::MAX => f64::INFINITY,
            ms => ms as f64 / 1000.0,
        };
        found = Some((ffmpeg::all_words(sub), parts, sub.start_display_time as f64 / 1000.0, ends));
    });
    let Some((text, parts, after, ends)) = found else { return };
    let (start, end) = (time + after, time + ends);

    let mut s = shared.lock();
    if s.turn != turn {
        return;
    }
    if of.is_text() {
        let cues = s.cues.entry(stream).or_default();
        let at = cues.partition_point(|c| c.start < start);
        // After a jump back the same words come again.
        let known = cues[at..].iter().take_while(|c| c.start == start).any(|c| c.text == text);
        if !text.is_empty() && !known {
            cues.insert(at, Cue { start, end: if end.is_finite() { end } else { start + 5.0 }, text });
        }
    } else if s.title == Some(stream) {
        let whole = [decoder.size(), s.size].into_iter().find(|s| !s.contains(&0)).unwrap_or([720, 576]);
        let fits = whole == s.size;
        // The one before goes when this one comes, also when this one is empty.
        for plate in &mut s.plates {
            if plate.start < start && plate.end > start {
                let parts = plate.parts.clone();
                *plate = Arc::new(Plate { id: plate.id, start: plate.start, end: start, whole: plate.whole, fits: plate.fits, parts });
            }
        }
        s.plates.retain(|p| p.end > start - 60.0 && p.start < start);
        if !parts.is_empty() {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            s.plates.push(Arc::new(Plate { id: NEXT.fetch_add(1, Relaxed), start, end, whole, fits, parts }));
        }
    }
}

/// A subtitle picture: each pixel is a number in a list of colours.
fn title_picture(r: &AVSubtitleRect) -> Option<([u32; 2], ColorImage)> {
    let (w, h, pitch) = (r.w as usize, r.h as usize, r.linesize[0] as usize);
    if r.w <= 0 || r.h <= 0 || r.linesize[0] < r.w || r.data[0].is_null() || r.data[1].is_null() || w * h > 1 << 26 {
        return None;
    }
    let (pixels, colours) = unsafe {
        let colours = std::slice::from_raw_parts(r.data[1] as *const [u8; 4], (r.nb_colors.max(0) as usize).min(256));
        (std::slice::from_raw_parts(r.data[0], pitch * (h - 1) + w), colours)
    };
    let mut image = ColorImage::filled([w, h], egui::Color32::TRANSPARENT);
    for (from, to) in pixels.chunks(pitch).zip(image.pixels_mut().chunks_exact_mut(w)) {
        for (&number, pixel) in from.iter().zip(to) {
            if let Some(&[b, g, r, a]) = colours.get(number as usize) {
                *pixel = egui::Color32::from_rgba_unmultiplied(r, g, b, a);
            }
        }
    }
    Some(([r.x.max(0) as u32, r.y.max(0) as u32], image))
}

// --- Pictures ---

struct Pictures {
    shared: Arc<Shared>,
    parameters: Parameters,
    shape: Shape,
    how: How,
    decoder: Option<Decoder>,
    scaler: Option<Scaler>,
    turn: u32,
    /// Pictures before this time are decoded, but not shown.
    from: f64,
    /// When the next picture starts, if it does not say.
    next: f64,
    /// The last picture that was passed over, for a jump beyond the last one of all.
    passed: Option<(Frame, f64, f64)>,
    put_any: bool,
    put_last: Instant,
    /// Failures since the last good picture, and whether this decoder ever gave one.
    failures: u32,
    works: bool,
}

/// What a decoding thread does next.
enum Job {
    Turn,
    Decode(Packet),
    Finish,
}

impl Pictures {
    fn new(shared: Arc<Shared>, parameters: Parameters, shape: Shape) -> Self {
        let mut new = Self {
            shared,
            parameters,
            shape,
            how: How::Card,
            decoder: None,
            scaler: None,
            turn: 0,
            from: 0.0,
            next: 0.0,
            passed: None,
            put_any: false,
            put_last: Instant::now(),
            failures: 0,
            works: false,
        };
        new.decoder = Decoder::open(&new.parameters, How::Card).ok();
        if new.decoder.is_none() {
            new.on_cores();
        }
        new
    }

    fn on_cores(&mut self) {
        self.how = How::Cores;
        (self.failures, self.works) = (0, false);
        // The one on the card goes first.
        self.decoder = None;
        self.decoder = Decoder::open(&self.parameters, How::Cores).ok();
    }

    /// The card does not do this film, so the processor does, from the same place.
    fn leave_card(&mut self) {
        self.on_cores();
        let mut s = self.shared.lock();
        if s.turn == self.turn {
            let to = s.clock.now().max(self.from);
            s.go(to);
        }
        self.shared.changed.notify_all();
    }

    fn run(mut self) {
        let mut finished = false;
        while let Some(job) = self.next_job(finished) {
            match job {
                Job::Turn => {
                    finished = false;
                    if let Some(d) = &mut self.decoder {
                        d.flush();
                        d.hurry(false);
                    }
                    self.next = self.from;
                    self.passed = None;
                    self.put_any = false;
                }
                Job::Decode(packet) => {
                    let sent = self.decoder.as_mut().map_or(Ok(()), |d| d.send(Some(&packet)));
                    if sent.is_err() {
                        self.failures += 1;
                    }
                    self.receive();
                    let hopeless = self.failures >= if self.works { 30 } else { 3 };
                    if self.how == How::Card && hopeless {
                        ffmpeg::forget_card();
                        self.leave_card();
                    }
                }
                Job::Finish => {
                    let _ = self.decoder.as_mut().map(|d| d.send(None));
                    self.receive();
                    if !self.put_any && let Some((frame, at, lasts)) = self.passed.take() {
                        self.put(frame, at, lasts);
                    }
                    finished = true;
                    let mut s = self.shared.lock();
                    if s.turn == self.turn {
                        s.video.done = true;
                        s.start_if_ready();
                    }
                    self.shared.changed.notify_all();
                }
            }
        }
    }

    fn next_job(&mut self, finished: bool) -> Option<Job> {
        let shared = self.shared.clone();
        let mut s = shared.lock();
        loop {
            if shared.stopped() {
                return None;
            }
            if s.turn != self.turn {
                // The jump may still be corrected by the reader.
                if s.jump.is_none() {
                    (self.turn, self.from) = (s.turn, s.target);
                    return Some(Job::Turn);
                }
            } else if s.has_room() {
                if let Some(packet) = s.video.take() {
                    shared.changed.notify_all();
                    return Some(Job::Decode(packet));
                }
                if s.all_read && !finished {
                    return Some(Job::Finish);
                }
            }
            let most = Duration::from_millis(if s.playing { 10 } else { 100 });
            s = shared.wait(s, most);
        }
    }

    fn receive(&mut self) {
        let mut frame = Frame::new();
        loop {
            let Some(decoder) = &mut self.decoder else { return };
            match decoder.receive(&mut frame) {
                Got::More | Got::End => return,
                Got::Failed => {
                    self.failures += 1;
                    return;
                }
                Got::Frame => {
                    self.failures = 0;
                    if self.how == How::Card && !self.works && frame.get().format != AV_PIX_FMT_D3D11 {
                        // The card declined, and one core alone would be slow.
                        return self.leave_card();
                    }
                    self.works = true;
                    if !self.sort(frame.take()) {
                        return;
                    }
                }
            }
        }
    }

    /// Shows a picture, or passes over it. Returns `false` when it belongs to the place before a jump.
    fn sort(&mut self, frame: Frame) -> bool {
        let f = frame.get();
        let base = ffmpeg::seconds(self.parameters.base);
        let stamp = if f.best_effort_timestamp != AV_NOPTS_VALUE { f.best_effort_timestamp } else { f.pts };
        let at = if stamp == AV_NOPTS_VALUE { self.next } else { stamp as f64 * base };
        let lasts = if f.duration > 0 { (f.duration as f64 * base).min(10.0) } else { self.shape.lasts };
        self.next = at + lasts;
        if at + lasts <= self.from + 0.001 {
            self.passed = Some((frame, at, lasts));
            return true;
        }
        let (late, right) = {
            let s = self.shared.lock();
            let running = s.playing && s.ready;
            (if running { s.clock.now() - at } else { 0.0 }, s.turn == self.turn)
        };
        if !right {
            return false;
        }
        // A computer too slow for the film leaves pictures out, but always shows some.
        if let Some(d) = &mut self.decoder {
            if late > 0.3 {
                d.hurry(true);
            } else if late < 0.05 {
                d.hurry(false);
            }
        }
        if late > 0.1 && self.put_any && self.put_last.elapsed() < Duration::from_millis(150) {
            return true;
        }
        self.put(frame, at, lasts)
    }

    fn put(&mut self, frame: Frame, at: f64, lasts: f64) -> bool {
        let look = Look::of(&frame, self.shape.pixel, self.shape.angle);
        let f = frame.get();
        let (format, width, height) = (f.format, f.width as u32, f.height as u32);
        let mut ours = false;
        let frame = if format == AV_PIX_FMT_D3D11 {
            ours = true;
            let spare = self.shared.lock().spare.pop();
            match ffmpeg::from_card(&frame, spare) {
                Some(f) => f,
                None => {
                    self.failures += 1;
                    return true;
                }
            }
        } else {
            frame
        };
        let fits = width.max(height) <= 8192;
        let frame = if fits && screen::takes(frame.get().format) {
            frame
        } else {
            ours = false;
            let part = if fits { 1.0 } else { 8192.0 / width.max(height) as f64 };
            let side = |n: u32| ((n as f64 * part) as u32).max(1);
            match self.scaler.get_or_insert_with(Scaler::new).rgba(&frame, side(width), side(height)) {
                Some(f) => f,
                None => return true,
            }
        };
        let f = frame.get();
        let bytes = f.linesize.iter().take(3).map(|l| l.unsigned_abs() as usize).sum::<usize>() * f.height as usize;
        let shared = self.shared.clone();
        let mut s = shared.lock();
        while !s.has_room() {
            if shared.stopped() || s.turn != self.turn {
                return false;
            }
            let most = Duration::from_millis(if s.playing { 10 } else { 100 });
            s = shared.wait(s, most);
        }
        if s.turn != self.turn {
            return false;
        }
        s.video_end = at + lasts;
        s.shots.push_back(Shot { frame, look, at, bytes, ours });
        s.start_if_ready();
        if !s.shown {
            // The window may be asleep, as after a jump in a paused film.
            shared.wake.request_repaint();
        }
        drop(s);
        shared.changed.notify_all();
        self.put_any = true;
        self.put_last = Instant::now();
        true
    }
}

// --- Sound ---

struct Speaker {
    stream: cpal::Stream,
    running: bool,
}

/// The channels and samples in a second of the speakers.
pub(super) fn speakers() -> Option<(cpal::Device, cpal::StreamConfig)> {
    if SILENT.load(Relaxed) {
        return None;
    }
    let device = cpal::default_host().default_output_device()?;
    let config = device.default_output_config().ok()?.config();
    (config.channels > 0 && config.sample_rate > 0).then_some((device, config))
}

impl Speaker {
    fn open(shared: &Arc<Shared>, device: &cpal::Device, config: cpal::StreamConfig) -> Option<Self> {
        let channels = config.channels as usize;
        let (source, trouble) = (shared.clone(), shared.clone());
        let mut loud = Loud::default();
        let stream = device
            .build_output_stream(
                config,
                move |data: &mut [f32], info: &cpal::OutputCallbackInfo| {
                    let t = info.timestamp();
                    let later = t.playback.saturating_duration_since(t.callback).as_secs_f64().min(0.5);
                    source.fill(data, channels, later, &mut loud);
                },
                move |error: cpal::Error| {
                    use cpal::ErrorKind::{DeviceChanged, RealtimeDenied, Xrun};
                    if !matches!(error.kind(), DeviceChanged | RealtimeDenied | Xrun) {
                        trouble.broken.store(true, Relaxed);
                        trouble.changed.notify_all();
                    }
                },
                None,
            )
            .ok()?;
        stream.play().ok()?;
        Some(Self { stream, running: true })
    }

    fn run(&mut self, on: bool) {
        if on != self.running {
            let _ = if on { self.stream.play() } else { self.stream.pause() };
            self.running = on;
        }
    }
}

struct Sounds {
    shared: Arc<Shared>,
    parameters: HashMap<usize, Parameters>,
    speaker: Option<Speaker>,
    /// Without speakers the sound is thrown away in their place, so that the film goes on.
    dumb: (Instant, Loud),
    channels: u16,
    hz: u32,
    /// When speakers were last looked for.
    tried: Option<Instant>,
    paused: Option<Instant>,
    turn: u32,
    stream: Option<usize>,
    decoder: Option<Decoder>,
    mixer: Option<Mixer>,
    stretch: Option<Stretch>,
    from: f64,
    next: f64,
    rate: f64,
}

impl Sounds {
    fn new(shared: Arc<Shared>, parameters: HashMap<usize, Parameters>) -> Self {
        let (channels, hz) = speakers().map_or((2, 48000), |(_, c)| (c.channels, c.sample_rate));
        let stream = {
            let mut s = shared.lock();
            s.pace = channels as f64 * hz as f64;
            s.sound.on
        };
        let mut new = Self {
            shared,
            parameters,
            speaker: None,
            dumb: (Instant::now(), Loud::default()),
            channels,
            hz,
            tried: None,
            paused: None,
            // A jump may have come before this, and is noticed by its turn.
            turn: 0,
            stream: None,
            decoder: None,
            mixer: None,
            stretch: None,
            from: 0.0,
            next: 0.0,
            rate: 1.0,
        };
        new.choose(stream);
        new
    }

    fn choose(&mut self, stream: Option<usize>) {
        if self.stream != stream {
            self.stream = stream;
            self.decoder = stream.and_then(|i| Decoder::open(self.parameters.get(&i)?, How::One).ok());
        } else if let Some(d) = &mut self.decoder {
            d.flush();
        }
    }

    fn run(mut self) {
        let mut finished = false;
        while let Some(job) = self.next_job(finished) {
            match job {
                Job::Turn => {
                    finished = false;
                    let on = self.shared.lock().sound.on;
                    self.choose(on);
                    (self.mixer, self.stretch) = (None, None);
                    self.next = self.from;
                }
                Job::Decode(packet) => {
                    if let Some(d) = &mut self.decoder {
                        let _ = d.send(Some(&packet));
                    }
                    self.receive();
                }
                Job::Finish => {
                    if let Some(d) = &mut self.decoder {
                        let _ = d.send(None);
                    }
                    self.receive();
                    if let Some(mixer) = &mut self.mixer {
                        let time = self.next - mixer.held();
                        let rest = mixer.mix(None);
                        self.play(time, rest);
                    }
                    if let Some((time, rest)) = self.stretch.take().and_then(|mut s| s.rest()) {
                        self.put(time, rest, 1.0);
                    }
                    finished = true;
                    let mut s = self.shared.lock();
                    if s.turn == self.turn {
                        s.sound.done = true;
                        s.start_if_ready();
                    }
                    self.shared.changed.notify_all();
                }
            }
        }
    }

    /// Looks after the speakers, and waits until there is something to decode.
    fn next_job(&mut self, finished: bool) -> Option<Job> {
        let shared = self.shared.clone();
        loop {
            let playing = {
                let mut s = shared.lock();
                if shared.stopped() {
                    return None;
                }
                self.rate = s.rate;
                if s.turn != self.turn {
                    if s.jump.is_none() {
                        (self.turn, self.from) = (s.turn, s.target);
                        return Some(Job::Turn);
                    }
                } else if s.sound_ahead() < SOUND_AHEAD {
                    if let Some(packet) = s.sound.take() {
                        shared.changed.notify_all();
                        return Some(Job::Decode(packet));
                    }
                    if s.all_read && !finished {
                        return Some(Job::Finish);
                    }
                }
                let playing = s.playing && !s.ended;
                let ready = !playing || self.speaker.as_ref().is_some_and(|s| s.running);
                if ready && !shared.broken.load(Relaxed) {
                    drop(shared.wait(s, Duration::from_millis(if playing { 20 } else { 200 })));
                }
                playing
            };
            self.mind_speakers(playing);
        }
    }

    fn mind_speakers(&mut self, playing: bool) {
        if self.shared.broken.swap(false, Relaxed) {
            self.speaker = None;
            self.tried = None;
        }
        if !playing {
            // Paused for a while: an open stream would keep the computer awake.
            let since = *self.paused.get_or_insert_with(Instant::now);
            if since.elapsed() > REST && let Some(speaker) = &mut self.speaker {
                speaker.run(false);
            }
            self.dumb.0 = Instant::now();
            return;
        }
        self.paused = None;
        if let Some(speaker) = &mut self.speaker {
            return speaker.run(true);
        }
        if self.tried.is_none_or(|t| t.elapsed() > Duration::from_secs(2)) {
            self.tried = Some(Instant::now());
            if let Some((device, config)) = speakers() {
                let now = (config.channels, config.sample_rate);
                self.speaker = Speaker::open(&self.shared, &device, config);
                if self.speaker.is_some() && now != (self.channels, self.hz) {
                    // Other speakers than before: what is decoded does not fit them.
                    (self.channels, self.hz) = now;
                    let mut s = self.shared.lock();
                    s.pace = now.0 as f64 * now.1 as f64;
                    let to = s.clock.now();
                    s.go(to);
                    self.shared.changed.notify_all();
                }
                if self.speaker.is_some() {
                    return;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(5));
        let passed = self.dumb.0.elapsed().as_secs_f64().min(0.1);
        self.dumb.0 = Instant::now();
        let mut nothing = vec![0.0; (passed * self.hz as f64) as usize * self.channels as usize];
        self.shared.fill(&mut nothing, self.channels as usize, 0.0, &mut self.dumb.1);
    }

    fn receive(&mut self) {
        let mut frame = Frame::new();
        while let Some(decoder) = &mut self.decoder {
            let Got::Frame = decoder.receive(&mut frame) else { return };
            let f = frame.get();
            let base = self.stream.and_then(|i| self.parameters.get(&i)).map_or(0.0, |p| ffmpeg::seconds(p.base));
            let stamp = if f.best_effort_timestamp != AV_NOPTS_VALUE { f.best_effort_timestamp } else { f.pts };
            let mut time = if stamp == AV_NOPTS_VALUE { self.next } else { stamp as f64 * base };
            if f.sample_rate <= 0 || f.nb_samples <= 0 {
                continue;
            }
            self.next = time + f.nb_samples as f64 / f.sample_rate as f64;
            if self.next <= self.from {
                continue;
            }
            if self.mixer.as_ref().is_none_or(|m| !m.fits(&frame, self.channels, self.hz)) {
                self.mixer = Mixer::new(&frame, self.channels, self.hz);
            }
            let Some(mixer) = &mut self.mixer else { continue };
            time -= mixer.held();
            let sound = mixer.mix(Some(&frame));
            self.play(time, sound);
        }
    }

    /// Sound that starts at `time`, from where the last jump went on, and at the speed chosen.
    fn play(&mut self, mut time: f64, mut sound: Vec<f32>) {
        let channels = self.channels as usize;
        if time < self.from {
            let before = ((self.from - time) * self.hz as f64) as usize * channels;
            sound.drain(..before.min(sound.len()));
            time = self.from;
        }
        if sound.is_empty() {
            return;
        }
        if self.stretch.as_ref().is_some_and(|s| s.rate() != self.rate)
            && let Some((time, rest)) = self.stretch.take().and_then(|mut s| s.rest())
        {
            self.put(time, rest, 1.0);
        }
        if self.rate == 1.0 {
            return self.put(time, sound, 1.0);
        }
        let stretch = self.stretch.get_or_insert_with(|| Stretch::new(channels, self.hz as f64, self.rate));
        if let Some((time, sound)) = stretch.push(time, &sound) {
            self.put(time, sound, self.rate);
        }
    }

    fn put(&self, time: f64, sound: Vec<f32>, rate: f64) {
        let mut s = self.shared.lock();
        if s.turn != self.turn {
            return;
        }
        s.sound_end = time + sound.len() as f64 / s.pace * rate;
        s.chunks.push_back(Chunk { sound, played: 0, time, rate });
        s.start_if_ready();
    }
}

// --- What the player sees ---

pub struct Engine {
    now: Option<Arc<Shared>>,
    volume: Arc<AtomicU32>,
    even: Arc<AtomicBool>,
    level: Cell<f64>,
    muted: Cell<bool>,
    rate: Cell<f64>,
    screen: Option<Screen>,
    /// The screen shows this file, and not the one before.
    fresh: bool,
    wake: egui::Context,
    /// Small ones for the Island.
    tiles: super::tile::Tiles,
    /// When the window last took a picture.
    taken: Option<Instant>,
    /// Pictures that were put on the card so far.
    drawn: u64,
}

impl Engine {
    /// `gpu` is the window's graphics, to show pictures in. Without it only the sound plays.
    pub fn new(wake: &egui::Context, gpu: Option<RenderState>) -> Result<Self, String> {
        ffmpeg::find().ok_or("The player's FFmpeg libraries are missing. Install Power Explorer again to put them back.")?;
        let screen = gpu.map(Screen::new);
        let volume = Arc::new(AtomicU32::new(1f32.to_bits()));
        let (level, muted, rate) = (Cell::new(1.0), Cell::new(false), Cell::new(1.0));
        Ok(Self { now: None, volume, even: Arc::default(), level, muted, rate, screen, fresh: false, wake: wake.clone(), tiles: Default::default(), taken: None, drawn: 0 })
    }

    /// Opens a file, paused. An empty path only lets go of the one before.
    pub fn open(&mut self, path: &str) {
        self.stop();
        if path.is_empty() {
            return;
        }
        let shared = Arc::new(Shared {
            state: Mutex::new(State::new()),
            changed: Condvar::new(),
            stop: Arc::new(AtomicBool::new(false)),
            volume: self.volume.clone(),
            even: self.even.clone(),
            broken: AtomicBool::new(false),
            wake: self.wake.clone(),
        });
        self.now = Some(shared.clone());
        self.set_rate(self.rate.get());
        let (path, pictures) = (path.to_owned(), self.screen.is_some());
        std::thread::spawn(move || read(shared, path, pictures));
    }

    /// The threads end by themselves, since one may be waiting for a slow drive.
    fn stop(&mut self) {
        if let Some(shared) = self.now.take() {
            shared.stop.store(true, Relaxed);
            shared.changed.notify_all();
        }
        self.fresh = false;
        if let Some(screen) = &mut self.screen {
            screen.clear();
        }
    }

    fn with<T>(&self, act: impl FnOnce(&mut State) -> T) -> Option<T> {
        let shared = self.now.as_ref()?;
        let out = act(&mut shared.lock());
        shared.changed.notify_all();
        Some(out)
    }

    fn see<T>(&self, look: impl FnOnce(&State) -> T) -> Option<T> {
        self.now.as_ref().map(|shared| look(&shared.lock()))
    }

    /// What the engine said since the last call.
    pub fn heard(&self) -> Heard {
        if let Some(shared) = &self.now {
            shared.lock().mind_the_network();
        }
        self.now.as_ref().map(|s| std::mem::take(&mut s.lock().heard)).unwrap_or_default()
    }

    pub fn play(&self) {
        self.set_playing(true);
    }

    pub fn pause(&self) {
        self.set_playing(false);
    }

    fn set_playing(&self, on: bool) {
        self.with(|s| {
            if on && s.arrives && s.cut && s.is_over() {
                // Tries the network again.
                let now = s.clock.now();
                s.go(now);
            }
            s.playing = on;
            let running = on && s.ready && !s.ended;
            s.clock.run(running);
        });
    }

    pub fn paused(&self) -> bool {
        !self.see(|s| s.playing).unwrap_or(false)
    }

    /// It should play, but waits for what comes over the network.
    pub fn waits(&self) -> bool {
        self.see(|s| s.arrives && !s.ended && (!s.loaded || !s.ready && !s.all_read)).unwrap_or(false)
    }

    pub fn ended(&self) -> bool {
        self.see(|s| s.ended).unwrap_or(false)
    }

    /// Seconds from the start.
    pub fn time(&self) -> f64 {
        self.see(|s| s.clock.now().clamp(0.0, s.duration.unwrap_or(f64::MAX))).unwrap_or(0.0)
    }

    /// Seconds, or `None` before the file is loaded or when it does not say.
    pub fn duration(&self) -> Option<f64> {
        self.see(|s| s.duration)?
    }

    /// The parts of the film that its file does not have, in seconds. Known some seconds after it is
    /// opened.
    pub fn gaps(&self) -> Arc<Vec<(f64, f64)>> {
        self.see(|s| s.gaps.clone()).unwrap_or_default()
    }

    /// Which parts of a film that arrives are not here yet, as shares of its length.
    pub fn yet_to_come(&self, stands: &links::Stands) -> Vec<(f32, f32)> {
        let (index, length) = self.see(|s| (s.index.clone(), s.duration.unwrap_or(0.0))).unwrap_or_default();
        yet_to_come(stands, &index, length)
    }

    pub fn seek(&self, seconds: f64) {
        self.with(|s| s.go(seconds.max(0.0)));
    }

    /// Makes quiet sound louder.
    pub fn set_even(&self, on: bool) {
        self.even.store(on, Relaxed);
    }

    /// 1 is the sound as it is, 2 twice as loud.
    pub fn set_volume(&self, volume: f64) {
        self.level.set(volume.clamp(0.0, 2.0));
        self.tell_volume();
    }

    pub fn set_muted(&self, muted: bool) {
        self.muted.set(muted);
        self.tell_volume();
    }

    fn tell_volume(&self) {
        let volume = if self.muted.get() { 0.0 } else { self.level.get() as f32 };
        self.volume.store(volume.to_bits(), Relaxed);
    }

    pub fn set_rate(&self, rate: f64) {
        self.rate.set(rate);
        self.with(|s| {
            s.rate = rate;
            // With sound, the clock changes when the sound at the new speed is heard.
            if s.chunks.is_empty() {
                s.clock.speed(rate);
            }
        });
    }

    pub fn has_video(&self) -> bool {
        self.see(|s| s.video.on.is_some()).unwrap_or(false)
    }

    /// The tracks of sound.
    pub fn tracks(&self) -> Vec<Track> {
        let track = |s: &State, (stream, label): &(usize, Label)| Track {
            stream: *stream as u32,
            on: s.sound.on == Some(*stream),
            words: false, label: label.clone(),
        };
        self.see(|s| s.tracks.iter().map(|t| track(s, t)).collect()).unwrap_or_default()
    }

    /// Plays this track of sound and no other.
    pub fn choose_track(&self, stream: u32) {
        self.with(|s| {
            if s.sound.on != Some(stream as usize) && s.tracks.iter().any(|t| t.0 == stream as usize) {
                s.sound.on = Some(stream as usize);
                let to = s.clock.now();
                s.go(to);
            }
        });
    }

    /// The subtitles inside the file.
    pub fn subtitles(&self) -> Vec<Track> {
        let track = |s: &State, t: &(usize, Label, bool)| Track { stream: t.0 as u32, on: s.title == Some(t.0), words: true, label: t.1.clone() };
        self.see(|s| s.titles.iter().map(|t| track(s, t)).collect()).unwrap_or_default()
    }

    pub fn choose_subtitles(&self, stream: Option<u32>) {
        self.with(|s| {
            let stream = stream.map(|i| i as usize);
            let Some(&(_, _, words)) = s.titles.iter().find(|t| Some(t.0) == stream) else {
                s.title = None;
                return;
            };
            if s.title != stream {
                s.title = stream;
                if !words {
                    // Pictures are only read for the one that is shown.
                    s.plates.clear();
                    let to = s.clock.now();
                    s.go(to);
                }
            }
        });
    }

    /// The words of the chosen subtitles at a time.
    pub fn words(&self, time: f64) -> Option<String> {
        self.see(|s| subs::all_at(s.cues.get(&s.title?)?, time))?
    }

    /// The chosen subtitles at a time, when they are pictures.
    pub fn plate(&self, time: f64) -> Option<Arc<Plate>> {
        self.see(|s| {
            s.title?;
            s.plates.iter().rev().find(|p| p.start <= time && time < p.end).cloned()
        })?
    }

    /// The picture that is due. `None` for sound alone, and until the first picture is there.
    pub fn picture(&mut self) -> Option<(egui::TextureId, [u32; 2])> {
        self.taken = Some(Instant::now());
        self.take_picture()
    }

    /// Lets the Island show the film in small, when it asks for it. Gives how soon to come again.
    pub fn show_small(&mut self, title: impl FnOnce() -> String) -> Option<Duration> {
        if self.screen.is_none() || self.now.is_none() {
            return None;
        }
        let (title, length) = (title(), self.duration().unwrap_or(0.0));
        if !self.tiles.wanted(&title, length) {
            return None;
        }
        // While the window is closed or on another page, nobody else takes the pictures.
        if self.taken.is_none_or(|t| t.elapsed() > Duration::from_millis(300)) {
            self.take_picture();
        }
        let (gpu, view) = self.screen.as_ref().filter(|_| self.fresh)?.source()?;
        self.tiles.collect(gpu);
        if self.tiles.is_due() {
            self.tiles.make(gpu, view, &title, length);
        }
        Some(super::tile::EVERY / 2)
    }

    fn take_picture(&mut self) -> Option<(egui::TextureId, [u32; 2])> {
        let shared = self.now.clone()?;
        let screen = self.screen.as_mut()?;
        let mut due: Option<Shot> = None;
        {
            let mut s = shared.lock();
            // Pictures are drawn a little after they are fetched.
            let now = s.clock.now() + 0.004;
            while s.shots.front().is_some_and(|f| f.at <= now || !s.shown) {
                if let Some(old) = std::mem::replace(&mut due, s.shots.pop_front()) {
                    s.keep(old);
                }
                s.shown = true;
            }
        }
        if let Some(shot) = due {
            shared.changed.notify_all();
            self.drawn += 1;
            self.fresh |= screen.show(&shot.frame, &shot.look).is_some();
            shared.lock().keep(shot);
        }
        if self.fresh { screen.picture() } else { None }
    }

    /// The picture last shown, as RGBA pixels, for saving it.
    pub fn still(&self) -> Option<([usize; 2], Vec<u8>)> {
        self.screen.as_ref().filter(|_| self.fresh)?.still()
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wait_for(what: &str, seconds: u64, mut done: impl FnMut() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < Duration::from_secs(seconds), "waited too long: {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn near(a: f64, b: f64, by: f64) -> bool {
        (a - b).abs() <= by
    }

    /// `TOOLBOX_NET=folder` holds film.mp4 and hls/index.m3u8 with its pieces, and live.m3u8 without an end.
    #[test]
    #[ignore]
    fn plays_links() {
        let folder = std::env::var("TOOLBOX_NET").unwrap();
        let film = std::fs::read(format!("{folder}/film.mp4")).unwrap();
        let mut files = vec![("/film.mp4", "video/mp4", film.clone())];
        for file in std::fs::read_dir(format!("{folder}/hls")).unwrap().flatten() {
            let name: &'static str = Box::leak(format!("/hls/{}", file.file_name().to_string_lossy()).into_boxed_str());
            let kind = if name.ends_with("m3u8") { "application/vnd.apple.mpegurl" } else { "video/mp2t" };
            files.push((name, kind, std::fs::read(file.path()).unwrap()));
        }
        let site = web::tests::site(files, true);
        let gpu = crate::media::screen::tests::gpu();
        let new = || Engine::new(&egui::Context::default(), Some(gpu.clone())).unwrap();
        let jump = |engine: &mut Engine, to: f64| {
            let start = Instant::now();
            engine.seek(to);
            let mut from = None;
            wait_for(&format!("a jump to {to}"), 12, || {
                engine.picture();
                engine.heard();
                engine.see(|s| s.shown && s.ready) == Some(true) && engine.time() > *from.get_or_insert(engine.time())
            });
            println!("  to {to}: {} ms, at {:.2}", start.elapsed().as_millis(), engine.time());
            assert!(near(engine.time(), to, 0.6), "{}", engine.time());
        };
        for path in ["/film.mp4", "/hls/index.m3u8"] {
            println!("{path}");
            let url = format!("{}{path}", site.address);
            // About three times as fast as the film needs.
            site.slow.store(7000, Relaxed);
            let mut engine = new();
            engine.open(&url);
            engine.play();
            let start = Instant::now();
            wait_for("loading", 15, || engine.heard().loaded);
            println!("  loaded after {} ms, {:?} s", start.elapsed().as_millis(), engine.duration());
            assert!(near(engine.duration().unwrap(), 60.0, 0.3));
            jump(&mut engine, 45.0);
            jump(&mut engine, 10.0);
            // Too slow for a while: it waits, and goes on.
            site.slow.store(150_000, Relaxed);
            wait_for("running dry", 50, || { engine.heard(); engine.picture(); engine.waits() });
            let stood = engine.time();
            std::thread::sleep(Duration::from_millis(300));
            assert!(near(engine.time(), stood, 0.05), "the clock stands");
            site.slow.store(0, Relaxed);
            wait_for("going on", 20, || { engine.heard(); engine.picture(); !engine.waits() && engine.time() > stood + 0.2 });
            wait_for("the whole file", 40, || { engine.heard(); web::store().finished(&url).is_some() });
            let file = web::store().finished(&url).unwrap();
            println!("  saved {file:?}, {} bytes", std::fs::metadata(&file).unwrap().len());
            engine.open("");
            // Now without the site.
            site.off.store(true, Relaxed);
            engine.open(&url);
            engine.play();
            wait_for("loading it from the disk", 5, || engine.heard().loaded);
            assert!(near(engine.duration().unwrap(), 60.0, 0.3));
            jump(&mut engine, 30.0);
            jump(&mut engine, 55.0);
            engine.open("");
            site.off.store(false, Relaxed);
            let saved = web::store().find(&url).unwrap();
            assert!(!saved.part().exists() && !saved.piece_folder().is_some_and(|f| f.exists()));
            web::store().delete(&url).unwrap();
        }
        // The site is gone for good while it plays.
        let url = format!("{}/film.mp4?2", site.address);
        site.slow.store(20_000, Relaxed);
        let mut engine = new();
        engine.open(&url);
        engine.play();
        wait_for("loading", 15, || engine.heard().loaded);
        jump(&mut engine, 5.0);
        site.off.store(true, Relaxed);
        wait_for("saying so", 50, || { engine.picture(); engine.heard().missing == Some(Gap::Lost) });
        println!("lost at {:.1}", engine.time());
        (site.off.store(false, Relaxed), site.slow.store(0, Relaxed));
        let at = engine.time();
        engine.play();
        wait_for("going on after that", 10, || { engine.picture(); engine.heard(); engine.time() > at + 0.3 });
        engine.open("");
        // A broadcast: nothing is kept.
        let url = format!("{}/hls/live.m3u8", site.address);
        engine.open(&url);
        engine.play();
        wait_for("a broadcast", 15, || { engine.picture(); engine.heard(); engine.time() > 0.5 && engine.see(|s| s.shown) == Some(true) });
        assert!(engine.duration().is_none() && web::store().find(&url).is_none());
        engine.open("");
        engine.open(&format!("{}/none.mp4", site.address));
        let mut said = None;
        wait_for("an error", 10, || { said = said.take().or(engine.heard().error); said.is_some() });
        println!("{}", said.unwrap().text());
        engine.open("");
    }

    #[test]
    fn what_is_here_is_told_as_time() {
        use links::Stands::{Bytes, Shares};
        // Without an index, bytes are as good as time.
        assert_eq!(yet_to_come(&Bytes(vec![(0, 25), (50, 75)], 100), &[], 200.0), [(0.25, 0.5), (0.75, 1.0)]);
        assert_eq!(yet_to_come(&Shares(vec![(0.0, 0.4)]), &[], 200.0), [(0.4, 1.0)]);
        assert_eq!(yet_to_come(&Bytes(vec![(0, 100)], 100), &[], 200.0), []);
        assert_eq!(yet_to_come(&Bytes(Vec::new(), 100), &[], 200.0), [(0.0, 1.0)]);
        // The first half of the time takes most of the file. The end holds the index only.
        let index = [(10, 0.0), (810, 100.0)];
        let gaps = yet_to_come(&Bytes(vec![(0, 410), (990, 1000)], 1000), &index, 200.0);
        assert_eq!(gaps.len(), 1);
        assert!((gaps[0].0 - 0.25).abs() < 0.001 && gaps[0].1 > 0.95, "{gaps:?}");
    }

    /// Two seconds of a tone, in a WAV file made here, played to nobody.
    #[test]
    fn plays_jumps_and_ends() {
        let folder = crate::scratch::Scratch::new("tone");
        let path = folder.join("tone.wav");
        let samples: Vec<u8> =
            (0..32000).flat_map(|i| (((i as f32 * 0.1).sin() * 8000.0) as i16).to_le_bytes()).collect();
        let mut wav = b"RIFF".to_vec();
        wav.extend((36 + samples.len() as u32).to_le_bytes());
        wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
        wav.extend(16000u32.to_le_bytes());
        wav.extend(32000u32.to_le_bytes());
        wav.extend(b"\x02\0\x10\0data");
        wav.extend((samples.len() as u32).to_le_bytes());
        wav.extend(samples);
        std::fs::write(&path, wav).unwrap();

        let mut engine = Engine::new(&egui::Context::default(), None).unwrap();
        engine.open(&path.to_string_lossy());
        wait_for("loading", 5, || engine.heard().loaded);
        assert!(near(engine.duration().unwrap(), 2.0, 0.01));
        assert!(engine.paused() && !engine.has_video() && engine.tracks().len() == 1);

        engine.play();
        wait_for("sound", 5, || engine.time() > 0.3);
        engine.pause();
        let at = engine.time();
        std::thread::sleep(Duration::from_millis(60));
        assert_eq!(engine.time(), at);

        // The time is right at once after a jump, and goes on from there.
        engine.seek(1.2);
        assert!(near(engine.time(), 1.2, 1e-6));
        engine.set_rate(2.0);
        engine.play();
        let start = Instant::now();
        wait_for("the end", 5, || engine.heard().ended);
        let took = start.elapsed().as_secs_f64();
        assert!((0.3..0.9).contains(&took), "{took}");
        assert!(engine.ended() && near(engine.time(), 2.0, 0.05), "{}", engine.time());

        // And again from the start.
        engine.seek(0.0);
        assert!(!engine.ended());
        wait_for("going on", 5, || engine.time() > 0.2);
        engine.open("");
        assert!(engine.paused() && engine.duration().is_none());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn says_why_it_does_not_play() {
        let mut engine = Engine::new(&egui::Context::default(), None).unwrap();
        let mut trouble = |path: &str| {
            engine.open(path);
            let mut found = None;
            wait_for("an answer", 5, || {
                found = engine.heard().error;
                found.is_some()
            });
            found.unwrap()
        };
        assert_eq!(trouble(r"C:\no such folder\film.mkv"), Trouble::Missing);
        assert_eq!(trouble(concat!(env!("CARGO_MANIFEST_DIR"), r"\Cargo.toml")), Trouble::Unknown);
    }

    /// `TOOLBOX_LINK=https://... cargo test plays_from_a_site -- --ignored --nocapture`: plays it while
    /// it downloads, jumps, and says how long each took.
    #[test]
    #[ignore]
    fn plays_from_a_site() {
        for link in std::env::var("TOOLBOX_LINK").unwrap().split(' ') {
            let link = crate::media::sites::tidy(link).unwrap();
            let gpu = crate::media::screen::tests::gpu();
            let mut engine = Engine::new(&egui::Context::default(), Some(gpu)).unwrap();
            let start = Instant::now();
            let mut last = start;
            let mut step = |what: &str, engine: &mut Engine, done: &dyn Fn(&mut Engine, bool) -> bool| {
                loop {
                    let heard = engine.heard();
                    assert!(heard.error.is_none(), "{link}: {}, {:?}", heard.error.unwrap().text(), web::news());
                    let drawn = engine.picture().is_some();
                    if done(engine, drawn) {
                        break;
                    }
                    assert!(start.elapsed() < Duration::from_secs(50), "{link}: too slow: {what} at {}", engine.time());
                    std::thread::sleep(Duration::from_millis(5));
                }
                println!("{link}: {what} after {:.2?} at {:.1}", last.elapsed(), engine.time());
                last = Instant::now();
            };
            engine.open(&link);
            let video = !crate::media::sites::wants_sound(&link);
            step("open with a picture", &mut engine, &|e, drawn| e.duration().is_some() && (drawn || !video) || drawn);
            engine.play();
            step("two seconds", &mut engine, &|e, _| e.time() > 2.0);
            let Some(length) = engine.duration() else { continue };
            for part in [0.6, 0.9, 0.3] {
                let to = part * length;
                engine.seek(to);
                step("jumped", &mut engine, &|e, _| (to + 0.2..to + 5.0).contains(&e.time()));
            }
            println!("  {:?}, {:?}", engine.tracks(), engine.gaps());
        }
    }

    /// `TOOLBOX_MEDIA=folder cargo test plays_every_file -- --ignored --nocapture`. Plays a bit of each
    /// file from the start, the middle and near the end, without sound.
    #[test]
    #[ignore]
    fn plays_every_file() {
        let folder = std::env::var("TOOLBOX_MEDIA").unwrap();
        let gpu = crate::media::screen::tests::gpu();
        let mut files: Vec<_> = std::fs::read_dir(folder).unwrap().flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
        files.sort();
        files.retain(|f| crate::media::library::is_media(&f.to_string_lossy()));
        let (next, bad) = (std::sync::atomic::AtomicUsize::new(0), Mutex::new(Vec::new()));
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    while let Some(file) = files.get(next.fetch_add(1, Relaxed)) {
                        let path = file.to_string_lossy().into_owned();
                        let video = !crate::media::library::is_audio(&path);
                        let mut engine = Engine::new(&egui::Context::default(), Some(gpu.clone()).filter(|_| video)).unwrap();
                        let result = try_file(&mut engine, &path, video);
                        let name = file.file_name().unwrap().to_string_lossy();
                        println!("{name:<24} {}", result.as_ref().unwrap_or_else(|e| e));
                        if result.is_err() {
                            bad.lock().unwrap().push(path);
                        }
                    }
                });
            }
        });
        let bad = bad.into_inner().unwrap();
        assert!(bad.is_empty(), "{bad:?}");
    }

    /// `TOOLBOX_MEDIA=folder cargo test shows_subtitles_inside -- --ignored --nocapture`, with films
    /// whose subtitles show at 2 and at 4 seconds.
    #[test]
    #[ignore]
    fn shows_subtitles_inside() {
        let gpu = crate::media::screen::tests::gpu();
        for file in std::fs::read_dir(std::env::var("TOOLBOX_MEDIA").unwrap()).unwrap().flatten() {
            let path = file.path().to_string_lossy().into_owned();
            let mut engine = Engine::new(&egui::Context::default(), Some(gpu.clone())).unwrap();
            engine.open(&path);
            wait_for("the file", 10, || engine.heard().loaded || !engine.subtitles().is_empty());
            for track in engine.subtitles() {
                engine.choose_subtitles(Some(track.stream));
                assert!(engine.subtitles().iter().all(|t| t.on == (t.stream == track.stream)));
                engine.seek(0.0);
                for at in [2.0, 4.0] {
                    let mut found = String::new();
                    let begun = Instant::now();
                    wait_for(&format!("{} of {path} at {at}", track.name()), 10, || {
                        engine.picture();
                        found = engine.words(at).unwrap_or_default();
                        if let Some(plate) = engine.plate(at) {
                            let parts: Vec<_> = plate.parts.iter().map(|(place, i)| (place, i.resolution())).collect();
                            found = format!("{:?} fits {} {parts:?} {:.1}-{:.1}", plate.whole, plate.fits, plate.start, plate.end);
                        }
                        !found.is_empty()
                    });
                    println!("{} | {} | {at} | {:?} | {found:?}", file.file_name().to_string_lossy(), track.name(), begun.elapsed());
                }
            }
            engine.choose_subtitles(None);
            assert!(engine.words(4.0).is_none() && engine.plate(4.0).is_none());
        }
    }

    /// `TOOLBOX_MEDIA=folder cargo test copes_with_missing_parts -- --ignored --nocapture`, with films
    /// of which the part from 40 to 90 % is zeros, or that are cut off at 60 %, by their names.
    #[test]
    #[ignore]
    fn copes_with_missing_parts() {
        let gpu = crate::media::screen::tests::gpu();
        let files = std::fs::read_dir(std::env::var("TOOLBOX_MEDIA").unwrap()).unwrap().flatten();
        let one = |file: std::fs::DirEntry| {
            let name = file.file_name().to_string_lossy().into_owned();
            let mut engine = Engine::new(&egui::Context::default(), Some(gpu.clone())).unwrap();
            engine.open(&file.path().to_string_lossy());
            engine.play();
            wait_for("loading", 10, || engine.heard().loaded);
            let length = engine.duration().unwrap();
            // Jumps, and waits until it goes on. Tells where, how long that took, and what was missing.
            let mut jump = |to: f64| {
                let start = Instant::now();
                engine.seek(length * to);
                engine.play();
                let (mut missing, mut from) = (None, None);
                loop {
                    engine.picture();
                    std::thread::sleep(Duration::from_millis(2));
                    missing = missing.or(engine.heard().missing);
                    let at = engine.time();
                    if engine.see(|s| s.shown && s.ready) == Some(true) {
                        let from = *from.get_or_insert(at);
                        if at > from + 0.05 || engine.paused() {
                            return (at / length, start.elapsed().as_millis(), missing);
                        }
                    }
                    if start.elapsed() > Duration::from_secs(8) {
                        return (f64::NAN, 8000, missing);
                    }
                }
            };
            let (there, hole, after) = (jump(0.2), jump(0.7), jump(0.95));
            jump(0.33);
            engine.set_rate(4.0);
            let start = Instant::now();
            let mut end = Heard::default();
            while end.missing.is_none() && !end.ended && start.elapsed() < Duration::from_secs(12) {
                engine.picture();
                std::thread::sleep(Duration::from_millis(5));
                end = engine.heard();
            }
            println!("{name}: {length:.1} s\n  there {there:.2?}\n  hole  {hole:.2?}\n  after {after:.2?}\n  runs into it at {:.2}: {end:?}, paused {}", engine.time() / length, engine.paused());
            let back = hole.2 == Some(Gap::There) && hole.0 < 0.3 && hole.1 < 1500;
            let fine = there.2.is_none() && back && after.0 > 0.0 && end.missing == Some(Gap::Ahead) && engine.paused();
            (name, fine)
        };
        let one = &one;
        let bad: Vec<String> = std::thread::scope(|scope| {
            let all: Vec<_> = files.map(|f| scope.spawn(move || one(f))).collect();
            all.into_iter().map(|t| t.join().unwrap()).filter(|r| !r.1).map(|r| r.0).collect()
        });
        assert!(bad.is_empty(), "{bad:?}");
    }

    /// `TOOLBOX_FILM=film.mkv TOOLBOX_JUMPS=600,1800 cargo test how_long_jumps_take -- --ignored --nocapture`:
    /// jumps to these seconds while it plays, and tells how long that takes.
    #[test]
    #[ignore]
    fn how_long_jumps_take() {
        let mut engine = Engine::new(&egui::Context::default(), Some(crate::media::screen::tests::gpu())).unwrap();
        engine.open(&std::env::var("TOOLBOX_FILM").unwrap());
        wait_for("a picture", 20, || engine.picture().is_some());
        engine.play();
        wait_for("a second", 20, || {
            engine.picture();
            engine.time() > 1.0
        });
        for to in std::env::var("TOOLBOX_JUMPS").unwrap().split(',').map(|t| t.parse::<f64>().unwrap()) {
            let start = Instant::now();
            engine.seek(to);
            wait_for("the picture", 30, || {
                engine.picture();
                std::thread::sleep(Duration::from_millis(2));
                engine.see(|s| s.shown) == Some(true)
            });
            let (seen, at) = (start.elapsed(), engine.time());
            wait_for("going on", 30, || {
                engine.picture();
                std::thread::sleep(Duration::from_millis(2));
                engine.time() > at + 0.05
            });
            let missing = engine.heard().missing;
            println!("--- to {to}: seen after {} ms, goes on after {} ms at {at:.1}, {missing:?}", seen.as_millis(), start.elapsed().as_millis());
        }
    }

    /// What went to the speakers, before the loudness, and when it is to be heard.
    pub static PLAYED: Mutex<Vec<(Instant, Vec<f32>)>> = Mutex::new(Vec::new());

    /// `TOOLBOX_FILM=film.mkv cargo test sound_fits_the_picture -- --ignored --nocapture`. Goes through
    /// the real speakers, muted. The film beeps at 1000 Hz for a tenth of each second, from its start.
    #[test]
    #[ignore]
    fn sound_fits_the_picture() {
        SILENT.store(false, Relaxed);
        let (_, config) = speakers().expect("speakers");
        let (hz, channels) = (config.sample_rate as f64, config.channels as usize);
        let mut engine = Engine::new(&egui::Context::default(), Some(crate::media::screen::tests::gpu())).unwrap();
        engine.set_muted(true);
        for rate in [1.0, 1.5, 0.5] {
            engine.open(&std::env::var("TOOLBOX_FILM").unwrap());
            engine.set_rate(rate);
            wait_for("a picture", 10, || engine.picture().is_some());
            PLAYED.lock().unwrap().clear();
            let mut clock = Vec::new();
            engine.play();
            wait_for("four seconds", 15, || {
                engine.picture();
                clock.push((Instant::now(), engine.time()));
                std::thread::sleep(Duration::from_millis(2));
                engine.time() > 4.5 || engine.ended()
            });
            engine.pause();
            let mut quiet = f64::INFINITY;
            let mut beeps: Vec<(f64, u32, u32)> = Vec::new();
            let mut before = 0.0;
            for (at, sound) in PLAYED.lock().unwrap().iter() {
                for (i, frame) in sound.chunks_exact(channels).enumerate() {
                    if frame[0].abs() > 0.05 {
                        if quiet > 0.05 {
                            let heard = *at + Duration::from_secs_f64(i as f64 / hz);
                            let next = clock.partition_point(|(t, _)| *t < heard).min(clock.len() - 1);
                            let (t, time) = clock[next];
                            let time = if t > heard { time - (t - heard).as_secs_f64() * rate } else { time };
                            beeps.push((time, 0, 0));
                        }
                        quiet = 0.0;
                    } else {
                        quiet += 1.0 / hz;
                    }
                    if let Some(b) = beeps.last_mut().filter(|_| quiet < 0.02) {
                        b.1 += (before <= 0.0 && frame[0] > 0.0) as u32;
                        b.2 += 1;
                    }
                    before = frame[0];
                }
            }
            for (time, waves, samples) in &beeps {
                println!("speed {rate}: beep at {time:.3} s of the film, {:.0} Hz, {:.0} ms", *waves as f64 * hz / *samples as f64, *samples as f64 / hz * 1000.0);
            }
            // The first ones may still be settling.
            assert!(beeps.len() >= 4);
            assert!(beeps[1..].iter().all(|b| (b.0 - b.0.round()).abs() < 0.04), "{beeps:?}");
        }
    }

    /// `TOOLBOX_FILM=film.mkv cargo test keeps_up -- --ignored --nocapture`. Shows a film for four
    /// seconds as a window at 60 pictures a second would, and counts how many came in time.
    #[test]
    #[ignore]
    fn keeps_up() {
        let mut engine = Engine::new(&egui::Context::default(), Some(crate::media::screen::tests::gpu())).unwrap();
        engine.open(&std::env::var("TOOLBOX_FILM").unwrap());
        wait_for("a picture", 10, || engine.picture().is_some());
        engine.play();
        let (start, mut slowest) = (Instant::now(), Duration::ZERO);
        while start.elapsed() < Duration::from_secs(4) && !engine.ended() {
            let begun = Instant::now();
            engine.picture();
            slowest = slowest.max(begun.elapsed());
            std::thread::sleep(Duration::from_millis(16).saturating_sub(begun.elapsed()));
        }
        println!("{:.2} s of the film, {} pictures shown, the slowest took {slowest:?}", engine.time(), engine.drawn);
        assert!(engine.time() > 3.5, "it stood still: {}", engine.time());
    }

    fn try_file(engine: &mut Engine, path: &str, video: bool) -> Result<String, String> {
        let until = |what: &str, engine: &mut Engine, done: &mut dyn FnMut(&mut Engine) -> bool| {
            let start = Instant::now();
            while !done(engine) {
                if start.elapsed() > Duration::from_secs(8) {
                    return Err(format!("FAILED: waited for {what} at {:.2}", engine.time()));
                }
                std::thread::sleep(Duration::from_millis(4));
            }
            Ok(start.elapsed().as_millis())
        };
        engine.open(path);
        let mut trouble = None;
        let loaded = until("loading", engine, &mut |e| {
            let heard = e.heard();
            trouble = heard.error;
            heard.loaded || trouble.is_some()
        })?;
        if let Some(t) = trouble {
            return Err(format!("FAILED: {}", t.text()));
        }
        let length = engine.duration();
        let video = video && engine.has_video();
        let first = if video { until("a picture", engine, &mut |e| e.picture().is_some())? } else { 0 };
        engine.play();
        until("playing", engine, &mut |e| {
            e.picture();
            e.time() > 0.3 || e.ended()
        })?;
        let mut jumps = Vec::new();
        for to in [0.5, 0.85, 0.1].map(|p| p * length.unwrap_or(0.0)) {
            engine.seek(to);
            jumps.push(until("a jump", engine, &mut |e| {
                e.picture();
                e.time() > to + 0.1 || e.ended()
            })?);
            if !near(engine.time(), to + 0.1, 0.3) && !engine.ended() {
                return Err(format!("FAILED: jumped to {to:.2} and was at {:.2}", engine.time()));
            }
        }
        if let Some(folder) = std::env::var_os("TOOLBOX_STILLS").filter(|_| video) {
            engine.pause();
            engine.seek(length.unwrap_or(0.0) / 2.0);
            until("a still", engine, &mut |e| {
                e.picture();
                e.see(|s| s.shown) == Some(true)
            })?;
            let (size, pixels) = engine.still().ok_or("FAILED: no still")?;
            let name = std::path::Path::new(path).file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let image = ColorImage::from_rgba_unmultiplied(size, &pixels);
            crate::tour::write_png(&std::path::Path::new(&folder).join(name + ".png"), &image).map_err(|e| e.to_string())?;
            engine.play();
        }
        engine.set_rate(2.0);
        engine.seek((length.unwrap_or(0.0) - 0.4).max(0.0));
        until("the end", engine, &mut |e| {
            e.picture();
            e.ended()
        })?;
        let size = engine.picture().map(|(_, [w, h])| format!("{w}x{h}")).unwrap_or_default();
        let (how, subs) = (engine.now.as_ref().map(|s| s.lock().spare.len()).unwrap_or(0) > 0, engine.subtitles().len());
        Ok(format!(
            "{:>6.2} s {size:>9} {} loaded {loaded} ms, first picture {first} ms, jumps {jumps:?} ms, tracks {} subtitles {subs}",
            length.unwrap_or(0.0),
            if how { "card " } else { "cores" },
            engine.tracks().len(),
        ))
    }
}
