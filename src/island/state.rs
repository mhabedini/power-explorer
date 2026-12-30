//! What the Island knows, and what it shows of it.

use crate::downloads::{State, View};
use crate::places;
use eframe::egui::{Color32, ColorImage};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// What some program plays.
#[derive(Clone, Debug)]
pub struct Song {
    /// How many others play, or are paused.
    pub others: usize,
    /// The page of our own player that plays it.
    pub own: Option<&'static str>,
    pub title: String,
    pub artist: String,
    pub playing: bool,
    /// Seconds, when this was read.
    pub at: f64,
    pub length: f64,
    pub read: Instant,
    pub cover: Option<Arc<ColorImage>>,
    /// The colour of the cover, light enough to be read on black.
    pub tint: Option<Color32>,
    pub next: bool,
    pub back: bool,
    pub seek: bool,
}

impl Song {
    pub fn now(&self) -> f64 {
        let on = if self.playing { self.read.elapsed().as_secs_f64() } else { 0.0 };
        if self.length > 0.0 { (self.at + on).clamp(0.0, self.length) } else { self.at + on }
    }

    pub fn share(&self) -> Option<f32> {
        (self.length > 0.0).then(|| (self.now() / self.length) as f32)
    }

    fn is_same(&self, other: &Song) -> bool {
        self.title == other.title && self.artist == other.artist
    }
}

/// One download that runs.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Load {
    pub name: String,
    pub down: u64,
    pub share: Option<f32>,
    /// Of a group: how many of its files are here, and how many there are.
    pub files: Option<(usize, usize)>,
    /// Nobody gives it at the moment.
    pub looking: bool,
}

/// So many are told one by one. More would not fit in the Island.
const EACH: usize = 20;

/// The downloads in short.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Loads {
    pub running: usize,
    pub paused: usize,
    /// Bytes a second.
    pub down: u64,
    /// Of all that run, when their sizes are known.
    pub share: Option<f32>,
    /// Seconds.
    pub left: Option<u64>,
    /// Of the one that runs, or that rests.
    pub name: String,
    /// Nobody gives any of those that run.
    pub looking: bool,
    /// Those that run, the first of them.
    pub each: Vec<Load>,
}

impl Loads {
    pub fn is_empty(&self) -> bool {
        self.running + self.paused == 0
    }

    pub fn of(view: &View) -> Self {
        let mine = || view.rows.iter().filter(|r| !r.from_player && !r.done);
        // A torrent that waits for someone who has it may do so for days.
        let running: Vec<_> = mine().filter(|r| r.state.runs() && (r.state != State::Looking || r.have > 0)).collect();
        // A tenth of a percent, so that it is told anew only when it can be seen.
        let share = |have: u64, whole: Option<u64>| whole.filter(|w| *w > 0).map(|w| (have as f64 / w as f64 * 1000.0).floor().min(1000.0) as f32 / 1000.0);
        let paused: Vec<_> = mine().filter(|r| r.state == State::Paused).collect();
        // A group is one thing, however many files it has.
        let mut each: Vec<Load> = Vec::new();
        let mut seen: Vec<&str> = Vec::new();
        for r in &running {
            if r.group.is_empty() {
                each.push(Load { name: r.name.chars().take(200).collect(), down: r.down, share: share(r.have, r.size), files: None, looking: r.state == State::Looking });
            } else if !seen.contains(&r.group.as_str()) {
                seen.push(&r.group);
                let all: Vec<_> = view.rows.iter().filter(|o| o.group == r.group && !o.from_player).collect();
                let here = all.iter().filter(|o| o.done).count();
                let parts: f32 = all.iter().map(|o| if o.done { 1.0 } else { share(o.have, o.size).unwrap_or(0.0) }).sum();
                let share = (parts / all.len() as f32 * 1000.0).floor() / 1000.0;
                let looking = running.iter().filter(|o| o.group == r.group).all(|o| o.state == State::Looking);
                each.push(Load { name: r.group.chars().take(200).collect(), down: all.iter().filter(|o| !o.done).map(|o| o.down).sum(), share: Some(share), files: Some((here, all.len())), looking });
            }
        }
        let grouped = !seen.is_empty();
        let whole: Option<u64> = running.iter().map(|r| r.size).sum();
        let have: u64 = running.iter().map(|r| r.have).sum();
        let mean = each.iter().map(|l| l.share).sum::<Option<f32>>().map(|s| s / each.len().max(1) as f32);
        let many = each.len();
        let name = each.first().map(|l| l.name.clone()).or(paused.first().map(|r| if r.group.is_empty() { r.name.clone() } else { r.group.clone() }));
        each.truncate(EACH);
        Self {
            running: many,
            paused: paused.len(),
            down: running.iter().map(|r| r.down).sum(),
            share: if grouped { mean } else { share(have, whole) },
            // Of a group nobody knows how large those are that wait.
            left: if grouped { None } else { running.iter().filter_map(|r| r.left).max() },
            name: name.unwrap_or_default(),
            looking: many > 0 && running.iter().all(|r| r.state == State::Looking),
            each,
        }
    }
}

/// The work on archives, as one entry.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Packs {
    /// Those that are not done yet.
    pub count: usize,
    pub paused: bool,
    /// What is done with the first of them, such as "Unpacking".
    pub what: String,
    pub name: String,
    pub share: f32,
    /// Bytes a second.
    pub speed: Option<u64>,
    /// Seconds.
    pub left: Option<u64>,
}

impl Packs {
    pub fn of(rows: &[crate::archives::queue::Row]) -> Self {
        use crate::archives::queue::State;
        let open: Vec<_> = rows.iter().filter(|r| !r.state.is_over()).collect();
        let Some(first) = open.iter().find(|r| r.state == State::Works).or(open.first()) else { return Self::default() };
        Self {
            count: open.len(),
            paused: open.iter().all(|r| r.state == State::Paused),
            what: first.what.name().into(),
            name: first.name.chars().take(200).collect(),
            // A tenth of a percent, so that it is told anew only when it can be seen.
            share: (first.share() * 1000.0).floor() / 1000.0,
            speed: first.speed.map(|s| s as u64),
            left: first.left,
        }
    }
}

/// What the windows work on, as one entry. The first of them that is not paused is told of.
pub fn all_packs(windows: &[(u32, Packs)]) -> Packs {
    let Some((_, first)) = windows.iter().find(|(_, p)| !p.paused).or(windows.first()) else { return Packs::default() };
    Packs { count: windows.iter().map(|(_, p)| p.count).sum(), ..first.clone() }
}

/// Seconds since 1970.
fn today() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

/// Counts by the clock, so that it is right after a sleep and a restart.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Timer {
    /// Seconds.
    pub length: f64,
    /// When it is up. While it is paused, how much is left.
    until: Result<f64, f64>,
}

impl Timer {
    pub fn new(seconds: f64) -> Self {
        Self { length: seconds, until: Ok(today() + seconds) }
    }

    pub fn left(&self) -> f64 {
        match self.until {
            Ok(end) => (end - today()).clamp(0.0, self.length),
            Err(left) => left,
        }
    }

    pub fn runs(&self) -> bool {
        self.until.is_ok()
    }

    pub fn toggle(&mut self) {
        self.until = match self.until {
            Ok(_) => Err(self.left()),
            Err(left) => Ok(today() + left),
        };
    }

    pub fn more(&mut self, seconds: f64) {
        self.length += seconds;
        self.until = match self.until {
            Ok(end) => Ok(end.max(today()) + seconds),
            Err(left) => Err(left + seconds),
        };
    }

    /// The share that is left.
    pub fn share(&self) -> f32 {
        (self.left() / self.length.max(1.0)) as f32
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Charge {
    /// `None` without a battery.
    pub percent: Option<u8>,
    pub plugged: bool,
}

/// Something that just happened.
#[derive(Clone, Debug, PartialEq)]
pub enum News {
    Song,
    /// The name, what it opens, and how many files it was.
    Finished(String, PathBuf, usize),
    Failed(String, usize),
    /// An archive: what was done, its name, and what it opens.
    Packed(String, String, PathBuf),
    Plugged(u8),
    Unplugged(u8),
    Low(u8),
    /// From 0 to 1, and whether it is muted.
    Volume(f32, bool),
    TimeUp,
    Kept(usize),
}

impl News {
    /// How long it is shown. What must not be missed stays.
    pub fn lasts(&self) -> Option<Duration> {
        match self {
            News::Failed(..) | News::TimeUp => None,
            News::Volume(..) => Some(Duration::from_millis(1400)),
            News::Low(_) | News::Finished(..) | News::Packed(..) => Some(Duration::from_secs(6)),
            _ => Some(Duration::from_millis(3500)),
        }
    }

    /// The next one of its kind takes its place.
    fn is_passing(&self) -> bool {
        matches!(self, News::Song | News::Plugged(_) | News::Unplugged(_) | News::Volume(..) | News::Kept(_))
    }
}

/// What goes on for a while.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Song,
    Loads,
    Packs,
    Timer,
    Kept,
}

/// Something is dragged over the Island.
#[derive(Clone, Debug, PartialEq)]
pub struct Dragged {
    pub what: Vec<Target>,
    pub over: Option<Target>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Play,
    Download,
    Keep,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Gone,
    Line,
    Rest,
    Peek,
    Open,
    Drop,
}

/// Where the Island stands among the windows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Around {
    /// A window fills the whole screen: a film, a game, slides.
    pub full: bool,
    /// A game has the screen for itself, or Windows was told that something is being presented.
    pub taken: bool,
    /// A window lies where the pill would be.
    pub covered: bool,
    /// An ordinary window lies before the Island, though it is to be always on top.
    pub buried: bool,
}

/// What outlives the program: the timer and the files that are kept.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    timer: Option<Timer>,
    kept: Vec<PathBuf>,
}

#[derive(Default)]
pub struct Facts {
    pub song: Option<Song>,
    /// When the song stopped. After a while it is no longer news.
    pub rested: Option<Instant>,
    pub loads: Loads,
    pub packs: Packs,
    pub timer: Option<Timer>,
    pub charge: Charge,
    pub kept: Vec<PathBuf>,
    pub news: Option<(News, Instant)>,
    pub waiting: VecDeque<News>,
    pub dragged: Option<Dragged>,
    pub open: bool,
    pub around: Around,
    pub above: bool,
    pub warned: bool,
}

/// A paused song stays in the pill for so long. In the open Island it stays for as long as its program does.
const RESTS: Duration = Duration::from_secs(20 * 60);

impl Facts {
    fn file() -> PathBuf {
        places::data().join("island.json")
    }

    pub fn load() -> Self {
        let saved: Saved = std::fs::read_to_string(Self::file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        Self { timer: saved.timer, kept: saved.kept, ..Self::default() }
    }

    pub fn save(&self) {
        let saved = Saved { timer: self.timer.clone(), kept: self.kept.clone() };
        if let Ok(text) = serde_json::to_string(&saved) {
            let _ = places::write_safely(&Self::file(), text.as_bytes());
        }
    }

    /// A film fills the screen, or whatever else plays there and has told Windows so.
    pub fn over_film(&self) -> bool {
        self.around.full && !self.around.taken && self.song.is_some()
    }

    pub fn form(&self) -> Form {
        let film = self.over_film();
        // The timer rings until it is answered, and the sound is what the wheel is just turning.
        let asked = matches!(self.news, Some((News::TimeUp | News::Volume(..), _)));
        match () {
            _ if (self.around.full || self.around.taken) && !film => Form::Gone,
            _ if self.dragged.is_some() => Form::Drop,
            _ if self.open => Form::Open,
            _ if film && !asked => Form::Line,
            _ if self.news.is_some() => Form::Peek,
            _ if self.around.covered && !self.above => Form::Line,
            _ => Form::Rest,
        }
    }

    /// What goes on, the most important first.
    pub fn acts(&self) -> Vec<Act> {
        let song = self.song.as_ref();
        let playing = song.is_some_and(|s| s.playing);
        let paused = song.is_some() && !playing && self.rested.is_some_and(|t| t.elapsed() < RESTS);
        let runs = self.timer.as_ref().is_some_and(Timer::runs);
        [
            (Act::Song, playing),
            (Act::Loads, self.loads.running > 0),
            (Act::Packs, self.packs.count > 0 && !self.packs.paused),
            (Act::Timer, runs),
            (Act::Song, paused),
            (Act::Timer, self.timer.is_some() && !runs),
            (Act::Kept, !self.kept.is_empty()),
        ]
        .into_iter()
        .filter_map(|(act, on)| on.then_some(act))
        .collect()
    }

    pub fn tell(&mut self, news: News) {
        // Many that fail are one message, or somebody would have to close each of them.
        if let News::Failed(name, more) = &news {
            let shown = self.news.as_mut().map(|n| &mut n.0);
            if let Some(News::Failed(first, files)) = shown.into_iter().chain(&mut self.waiting).find(|n| matches!(n, News::Failed(..))) {
                *files += more;
                if first != name {
                    first.clear();
                }
                return;
            }
        }
        match &self.news {
            // What must not be missed is not pushed aside, and what passes is not worth the wait.
            Some((now, _)) if !now.is_passing() => {
                if !news.is_passing() && *now != news {
                    self.waiting.push_back(news);
                }
            }
            _ => self.news = Some((news, Instant::now())),
        }
    }

    /// Goes on to what waits to be shown.
    pub fn next_news(&mut self) {
        self.news = self.waiting.pop_front().map(|n| (n, Instant::now()));
    }

    /// A new state of the song. A new title is shown for a moment.
    pub fn set_song(&mut self, song: Option<Song>) {
        let before = self.song.as_ref();
        let playing = song.as_ref().is_some_and(|s| s.playing);
        let started = match (&song, before) {
            (Some(new), Some(old)) => new.playing && !new.is_same(old),
            (Some(new), None) => new.playing,
            _ => false,
        };
        if !playing && before.is_some_and(|s| s.playing) {
            self.rested = Some(Instant::now());
        }
        self.song = song;
        if started && self.song.as_ref().is_some_and(|s| !s.title.is_empty()) {
            self.tell(News::Song);
        } else if self.song.is_none() && matches!(self.news, Some((News::Song, _))) {
            self.next_news();
        }
    }

    pub fn set_charge(&mut self, charge: Charge) {
        let before = std::mem::replace(&mut self.charge, charge);
        let (Some(percent), Some(_)) = (charge.percent, before.percent) else { return };
        if charge.plugged != before.plugged {
            self.warned = false;
            self.tell(if charge.plugged { News::Plugged(percent) } else { News::Unplugged(percent) });
        }
        if !charge.plugged && percent <= 15 && !self.warned {
            self.warned = true;
            self.tell(News::Low(percent));
        }
    }

    /// Ends what has been shown for long enough. Returns when the next change is due.
    pub fn pass(&mut self) -> Option<Duration> {
        if self.timer.as_ref().is_some_and(|t| t.runs() && t.left() <= 0.0) {
            self.timer = None;
            self.save();
            // It goes before everything else.
            if let Some((news, _)) = self.news.replace((News::TimeUp, Instant::now()))
                && !news.is_passing()
            {
                self.waiting.push_front(news);
            }
        }
        let (news, since) = self.news.as_ref()?;
        let left = news.lasts()?.checked_sub(since.elapsed());
        if left.is_none() {
            self.next_news();
            return Some(Duration::ZERO);
        }
        left
    }
}

/// The strongest colour of a cover, made light enough to be read on black.
pub fn tint_of(image: &ColorImage) -> Option<Color32> {
    // Twelve colours round the wheel. Grey counts for none of them.
    let mut sums = [[0f32; 4]; 12];
    let step = (image.pixels().len() / 4096).max(1);
    for c in image.pixels().iter().step_by(step) {
        let [r, g, b] = [c.r(), c.g(), c.b()].map(|v| v as f32 / 255.0);
        let (most, least) = (r.max(g).max(b), r.min(g).min(b));
        let range = most - least;
        if range < 0.12 || most < 0.2 {
            continue;
        }
        let hue = if most == r { ((g - b) / range).rem_euclid(6.0) } else if most == g { (b - r) / range + 2.0 } else { (r - g) / range + 4.0 };
        let weight = range / most * most.sqrt() * range;
        let sum = &mut sums[(hue * 2.0) as usize % 12];
        for (s, v) in sum.iter_mut().zip([r, g, b, 1.0]) {
            *s += v * weight;
        }
    }
    let all: f32 = sums.iter().map(|s| s[3]).sum();
    let [r, g, b, weight] = sums.into_iter().max_by(|a, b| a[3].total_cmp(&b[3]))?;
    if all < 4096f32.min(image.pixels().len() as f32) * 0.004 {
        return None;
    }
    let mut color = Color32::from_rgb((r / weight * 255.0) as u8, (g / weight * 255.0) as u8, (b / weight * 255.0) as u8);
    while crate::ui::contrast(color, Color32::BLACK) < 7.0 {
        color = crate::ui::mix(color, Color32::WHITE, 0.08);
    }
    Some(color)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(title: &str, playing: bool) -> Song {
        Song {
            own: None,
            title: title.into(),
            artist: String::new(),
            playing,
            at: 10.0,
            length: 100.0,
            read: Instant::now(),
            cover: None,
            others: 0,
            tint: None,
            next: true,
            back: true,
            seek: true,
        }
    }

    #[test]
    fn work_of_several_windows_is_one_entry() {
        let of = |count, paused, name: &str| Packs { count, paused, name: name.into(), ..Packs::default() };
        let all = all_packs(&[(0, of(2, true, "a")), (7, of(1, false, "b"))]);
        assert_eq!((all.count, all.paused, all.name.as_str()), (3, false, "b"));
        assert!(all_packs(&[(0, of(2, true, "a"))]).paused);
        assert_eq!(all_packs(&[]), Packs::default());
    }

    #[test]
    fn it_steps_aside_and_comes_back() {
        let mut f = Facts::default();
        assert_eq!(f.form(), Form::Rest);
        f.around.covered = true;
        assert_eq!(f.form(), Form::Line);
        f.above = true;
        assert_eq!(f.form(), Form::Rest);
        f.tell(News::Failed("a".into(), 1));
        assert_eq!(f.form(), Form::Peek);
        f.open = true;
        assert_eq!(f.form(), Form::Open);
        // Nothing comes before a game or slides.
        f.around.full = true;
        assert_eq!(f.form(), Form::Gone);
    }

    #[test]
    fn over_a_film_it_is_a_line_whatever_the_settings_say() {
        let mut f = Facts { above: true, ..Facts::default() };
        f.set_song(Some(song("A film", true)));
        f.next_news();
        assert_eq!(f.form(), Form::Rest);
        f.around.full = true;
        assert_eq!(f.form(), Form::Line);
        // Nobody who watches wants to know what was downloaded.
        f.tell(News::Failed("a".into(), 1));
        assert_eq!(f.form(), Form::Line);
        f.next_news();
        f.tell(News::TimeUp);
        assert_eq!(f.form(), Form::Peek);
        f.next_news();
        f.set_song(Some(song("A film", false)));
        assert_eq!(f.form(), Form::Line, "it stops for a moment");
        f.open = true;
        assert_eq!(f.form(), Form::Open);
        f.around.taken = true;
        assert_eq!(f.form(), Form::Gone, "a game, with music from elsewhere");
    }

    #[test]
    fn a_new_song_is_shown_once() {
        let mut f = Facts::default();
        f.set_song(Some(song("One", true)));
        assert!(matches!(f.news, Some((News::Song, _))));
        f.next_news();
        f.set_song(Some(song("One", false)));
        assert!(f.news.is_none());
        assert_eq!(f.acts(), [Act::Song]);
        f.set_song(Some(song("One", true)));
        assert!(f.news.is_none(), "going on is no news");
        f.set_song(Some(song("Two", true)));
        assert!(f.news.is_some());
        f.set_song(None);
        assert!(f.news.is_none() && f.acts().is_empty());
    }

    #[test]
    fn what_must_not_be_missed_stays() {
        let mut f = Facts::default();
        f.tell(News::Volume(0.5, false));
        f.tell(News::Failed("a".into(), 1));
        f.tell(News::Song);
        f.tell(News::Finished("b".into(), "b".into(), 1));
        assert!(f.pass().is_none());
        assert_eq!(f.news.as_ref().unwrap().0, News::Failed("a".into(), 1));
        f.next_news();
        assert!(matches!(f.news, Some((News::Finished(..), _))));
        f.next_news();
        assert!(f.news.is_none());
        f.tell(News::Failed("a".into(), 1));
        f.tell(News::Failed("a".into(), 2));
        assert_eq!(f.news.as_ref().unwrap().0, News::Failed("a".into(), 3));
        f.tell(News::Failed("b".into(), 1));
        assert_eq!((&f.news.as_ref().unwrap().0, f.waiting.len()), (&News::Failed(String::new(), 4), 0));
    }

    #[test]
    fn a_timer_counts_pauses_and_ends() {
        let mut t = Timer::new(60.0);
        assert!((t.left() - 60.0).abs() < 0.5 && t.runs());
        t.toggle();
        assert!(!t.runs());
        t.more(60.0);
        assert!((t.left() - 120.0).abs() < 0.5 && t.share() > 0.95);
        t.toggle();
        assert!(t.runs());

        let mut f = Facts { timer: Some(Timer { length: 5.0, until: Ok(today() - 1.0) }), ..Facts::default() };
        f.tell(News::Failed("a".into(), 1));
        places::keep_apart(&crate::scratch::home("island").unwrap());
        f.pass();
        assert_eq!(f.news.as_ref().unwrap().0, News::TimeUp);
        assert!(f.timer.is_none());
        f.next_news();
        assert!(matches!(f.news, Some((News::Failed(..), _))));
    }

    #[test]
    fn the_battery_warns_once() {
        let mut f = Facts::default();
        let at = |percent, plugged| Charge { percent: Some(percent), plugged };
        f.set_charge(at(20, false));
        assert!(f.news.is_none(), "the first look is no news");
        f.set_charge(at(15, false));
        assert_eq!(f.news.take().unwrap().0, News::Low(15));
        f.set_charge(at(14, false));
        assert!(f.news.is_none());
        f.set_charge(at(14, true));
        assert_eq!(f.news.take().unwrap().0, News::Plugged(14));
    }

    #[test]
    fn the_colour_of_a_cover_reads_on_black() {
        let half = |a: Color32, b: Color32| {
            let pixels = (0..4096).map(|i| if i % 4 == 0 { a } else { b }).collect();
            tint_of(&ColorImage::new([64, 64], pixels))
        };
        let blue = half(Color32::from_rgb(10, 20, 120), Color32::from_gray(30)).unwrap();
        assert!(blue.b() > blue.r() && crate::ui::contrast(blue, Color32::BLACK) >= 7.0, "{blue:?}");
        assert_eq!(half(Color32::from_gray(200), Color32::from_gray(40)), None);
    }
}
