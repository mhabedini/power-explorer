//! What the programs of this computer play, as Windows knows it for the media keys.

use super::spotify::Spotify;
use super::state::{Song, tint_of};
use eframe::egui::ColorImage;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Media::MediaPlaybackType;
use windows::Storage::Streams::{DataReader, IRandomAccessStreamReference};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPRGBA, IWICImagingFactory, WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant,
    WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
use windows::core::{IUnknown, Interface};
use windows_future::{AsyncStatus, IAsyncOperation};

/// What the Island asks of the program that plays.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Press {
    Back,
    Play,
    Next,
    /// To this second.
    To(f64),
    /// Shows the next one of those that play at the same time.
    Other,
}

/// Which of several is shown: the one that was started last, or the one that the user went to, until something new
/// begins. Those that are paused stay, to go on with them.
#[derive(Default)]
struct Choice {
    /// All of them, those that were started last at the end.
    order: Vec<String>,
    playing: Vec<String>,
    wanted: Option<String>,
    shown: Option<String>,
}

impl Choice {
    /// `all` are the programs, and whether each plays. `current` is the one that Windows would show.
    fn pick(&mut self, all: &[(String, bool)], current: Option<&str>) -> Option<usize> {
        self.order.retain(|s| all.iter().any(|(k, _)| k == s));
        for (key, plays) in all {
            if *plays && !self.playing.contains(key) {
                self.order.retain(|k| k != key);
                self.order.push(key.clone());
                self.wanted = self.wanted.take().filter(|w| w == key);
            } else if !self.order.contains(key) {
                self.order.insert(0, key.clone());
            }
        }
        self.playing = all.iter().filter(|a| a.1).map(|a| a.0.clone()).collect();
        // When nothing plays, the last one stays.
        let there = |k: &&str| all.iter().any(|a| a.0 == *k);
        let key = self.wanted.as_deref().filter(there)
            .or(self.order.iter().rfind(|k| self.playing.contains(k)).map(String::as_str))
            .or(self.shown.as_deref().filter(there))
            .or(current.filter(there))
            .or(self.order.last().map(String::as_str))
            .map(str::to_owned);
        self.shown = key.clone();
        all.iter().position(|a| Some(&a.0) == key.as_ref())
    }

    fn next(&mut self) {
        let many = self.order.len().max(1);
        let at = self.order.iter().position(|s| Some(s) == self.shown.as_ref());
        self.wanted = self.order.get(at.map_or(0, |a| (a + many - 1) % many)).cloned();
    }

    /// What the user has pressed on stays in sight, also when it is paused while another plays.
    fn hold(&mut self) {
        self.wanted.clone_from(&self.shown);
    }

    /// How many there are beside the one that is shown.
    fn others(&self) -> usize {
        self.order.iter().filter(|s| Some(*s) != self.shown.as_ref()).count()
    }
}

/// Something that plays, or could go on.
#[derive(Clone)]
enum Player {
    Told(Session),
    /// Spotify, by its window.
    Window,
}

/// A program that told Windows what it plays. Each window of our own player is a program of the same name.
struct Known {
    session: Session,
    name: String,
    /// Stays, whatever place Windows gives it in its list.
    number: u32,
}

impl Known {
    fn key(&self) -> String {
        format!("{} {}", self.name, self.number)
    }
}

/// What can tell two programs of the same name apart: where Windows keeps it, and what it plays.
struct Marks {
    name: String,
    place: usize,
    words: Option<(String, String)>,
}

fn marks_of(session: &Session, name: &str) -> Marks {
    let words = session.TryGetMediaPropertiesAsync().and_then(|w| answer(&w)).and_then(|w| Ok((w.Title()?.to_string(), w.Artist()?.to_string()))).ok();
    Marks { name: name.to_owned(), place: session.cast::<IUnknown>().map_or(0, |s| s.as_raw() as usize), words: words.filter(|w| !w.0.is_empty()) }
}

/// For each of the new list its place in the old one.
fn found_again(old: &[Marks], new: &[Marks]) -> Vec<Option<usize>> {
    let mut found = vec![None; new.len()];
    let ways: [fn(&Marks, &Marks) -> bool; 3] = [|a, b| a.place == b.place, |a, b| a.words.is_some() && a.words == b.words, |a, b| a.words.is_none() || b.words.is_none()];
    for same in ways {
        for (i, n) in new.iter().enumerate() {
            if found[i].is_none() {
                found[i] = (0..old.len()).find(|j| !found.contains(&Some(*j)) && old[*j].name == n.name && same(&old[*j], n));
            }
        }
    }
    found
}

/// Takes in the new list of Windows. Who was there before keeps its number.
fn renew(all: &mut Vec<Known>, new: Vec<Session>, last: &mut u32) {
    let names: Vec<String> = new.iter().map(|s| s.SourceAppUserModelId().map(|n| n.to_string()).unwrap_or_default()).collect();
    // Only where a name is there twice more has to be asked.
    let many = |name: &String| names.iter().filter(|n| *n == name).count() > 1 || all.iter().filter(|k| k.name == *name).count() > 1;
    let marks = |session: &Session, name: &String| if many(name) { marks_of(session, name) } else { Marks { name: name.clone(), place: 0, words: None } };
    let before: Vec<Marks> = all.iter().map(|k| marks(&k.session, &k.name)).collect();
    let after: Vec<Marks> = new.iter().zip(&names).map(|(s, n)| marks(s, n)).collect();
    let numbers: Vec<Option<u32>> = found_again(&before, &after).into_iter().map(|f| f.map(|j| all[j].number)).collect();
    *all = new.into_iter().zip(names).zip(numbers).map(|((session, name), number)| {
        let number = number.unwrap_or_else(|| {
            *last += 1;
            *last
        });
        Known { session, name, number }
    }).collect();
}

/// Those that play or are paused, each with what tells it apart.
fn players(all: &[Known], spotify: &Spotify) -> (Vec<Player>, Vec<(String, bool)>) {
    let state = |s: &Session| s.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()).unwrap_or(Status::Closed);
    let (mut players, mut keys) = (Vec::new(), Vec::new());
    for known in all {
        let state = state(&known.session);
        if matches!(state, Status::Playing | Status::Paused | Status::Changing) {
            players.push(Player::Told(known.session.clone()));
            keys.push((known.key(), state == Status::Playing));
        }
    }
    if spotify.song.is_some() && !all.iter().any(|k| k.name.to_lowercase().contains("spotify")) {
        players.push(Player::Window);
        keys.push(("window of Spotify".into(), spotify.playing));
    }
    (players, keys)
}

enum Order {
    /// Something changed in one of the programs.
    Look,
    /// Its title or cover, too.
    Words,
    /// Programs came or went.
    Count,
    Press(Press),
}

/// The way to the thread that watches.
pub struct Watch(Sender<Order>);

impl Watch {
    pub fn press(&self, what: Press) {
        let _ = self.0.send(Order::Press(what));
    }
}

/// Watches on a thread of its own, which sleeps until Windows tells it something.
pub fn watch(tell: impl Fn(Option<Song>) + Send + 'static) -> Watch {
    let (send, orders) = channel();
    let own = send.clone();
    std::thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        // Without it, as in a Windows that has no media features, there are no songs here.
        let _ = follow(&own, &orders, &tell);
    });
    Watch(send)
}

/// The words of the last song, so that its cover is read only once.
type Words = (String, String, String, Option<Arc<ColorImage>>);

fn follow(own: &Sender<Order>, orders: &Receiver<Order>, tell: &impl Fn(Option<Song>)) -> windows::core::Result<()> {
    let manager = Manager::RequestAsync()?.join()?;
    let to = own.clone();
    manager.SessionsChanged(&TypedEventHandler::new(move |_, _| {
        let _ = to.send(Order::Count);
        Ok(())
    }))?;
    let to = own.clone();
    manager.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
        let _ = to.send(Order::Look);
        Ok(())
    }))?;
    let _ = own.send(Order::Count);
    // Those that are listened to. They go when they are dropped.
    let mut all: Vec<Known> = Vec::new();
    let mut last = 0;
    let mut known: Option<Words> = None;
    // A cover may come a little after its title, so one that is missing is asked for once more.
    let mut again: Option<Instant> = None;
    let mut asked = String::new();
    let mut choice = Choice::default();
    let mut spotify = Spotify::default();
    loop {
        // The window of Spotify tells nothing by itself.
        let wait = again.map_or(GLANCE, |at| at.saturating_duration_since(Instant::now()).min(GLANCE));
        let (mut count, mut words) = (false, false);
        let mut pressed = Vec::new();
        match orders.recv_timeout(wait) {
            Ok(Order::Press(Press::Other)) => choice.next(),
            Ok(Order::Press(what)) => pressed.push(what),
            Ok(Order::Count) => count = true,
            Ok(Order::Words) => words = true,
            Ok(Order::Look) => {}
            Err(RecvTimeoutError::Timeout) => {
                let new = spotify.look();
                words = again.is_some_and(|at| at <= Instant::now());
                if !new && !words {
                    continue;
                }
            }
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        }
        // Changes come in swarms.
        if pressed.is_empty() {
            std::thread::sleep(Duration::from_millis(40));
        }
        for order in orders.try_iter() {
            match order {
                Order::Count => count = true,
                Order::Words => words = true,
                Order::Press(Press::Other) => choice.next(),
                Order::Press(p) => pressed.push(p),
                Order::Look => {}
            }
        }
        if count {
            renew(&mut all, manager.GetSessions()?.into_iter().collect(), &mut last);
            for known in &all {
                listen(&known.session, own);
            }
        }
        let (player, others) = choose(&manager, &all, &spotify, &mut choice);
        if let Some(player) = player.as_ref().filter(|_| !pressed.is_empty()) {
            choice.hold();
            for what in pressed {
                press(player, &spotify, what);
            }
        }
        if words {
            known = None;
        }
        let song = match player {
            Some(Player::Told(session)) => read(&session, &mut known).ok(),
            Some(Player::Window) => spotify.song.clone().map(|(artist, title)| by_window(artist, title, spotify.playing)),
            None => None,
        };
        let song = song.filter(|s| !s.title.is_empty()).map(|s| Song { others, ..s });
        again = None;
        if let Some(song) = &song
            && song.cover.is_none()
            && asked != song.title
        {
            asked.clone_from(&song.title);
            again = Some(Instant::now() + Duration::from_millis(900));
        }
        tell(song);
    }
}

fn listen(session: &Session, own: &Sender<Order>) {
    let to = own.clone();
    let _ = session.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
        let _ = to.send(Order::Words);
        Ok(())
    }));
    let to = own.clone();
    let _ = session.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
        let _ = to.send(Order::Look);
        Ok(())
    }));
    let to = own.clone();
    let _ = session.TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| {
        let _ = to.send(Order::Look);
        Ok(())
    }));
}

/// How often the window of Spotify is looked at.
const GLANCE: Duration = Duration::from_secs(1);

fn choose(manager: &Manager, all: &[Known], spotify: &Spotify, choice: &mut Choice) -> (Option<Player>, usize) {
    let current = manager.GetCurrentSession().and_then(|c| c.SourceAppUserModelId()).ok().and_then(|n| all.iter().find(|k| n == k.name.as_str()).map(Known::key));
    let (players, keys) = players(all, spotify);
    (choice.pick(&keys, current.as_deref()).map(|i| players[i].clone()), choice.others())
}

/// Waits for an answer of another program, but not for ever, as one that hangs would take the Island along.
fn answer<T: windows::core::RuntimeType + 'static>(asked: &IAsyncOperation<T>) -> windows::core::Result<T> {
    let since = Instant::now();
    while asked.Status()? == AsyncStatus::Started {
        if since.elapsed() > Duration::from_millis(1500) {
            let _ = asked.Cancel();
            return Err(windows::Win32::Foundation::ERROR_TIMEOUT.into());
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    asked.join()
}

fn press(player: &Player, spotify: &Spotify, what: Press) {
    let Player::Told(session) = player else { return spotify.press(what) };
    let done = |asked: windows::core::Result<IAsyncOperation<bool>>| asked.and_then(|a| answer(&a)).unwrap_or(false);
    let _ = match what {
        Press::Back => done(session.TrySkipPreviousAsync()),
        Press::Next => done(session.TrySkipNextAsync()),
        // Some do not know the button that is both.
        Press::Play => {
            let plays = session.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()).is_ok_and(|s| s == Status::Playing);
            done(session.TryTogglePlayPauseAsync()) || done(if plays { session.TryPauseAsync() } else { session.TryPlayAsync() })
        }
        // It is for the choice, not for a program.
        Press::Other => false,
        Press::To(second) => done(session.TryChangePlaybackPositionAsync((second * 1e7) as i64)),
    };
}

/// All that a window tells.
fn by_window(artist: String, title: String, playing: bool) -> Song {
    Song { others: 0, own: None, title, artist, playing, at: 0.0, length: 0.0, read: Instant::now(), tint: None, cover: None, next: true, back: true, seek: false }
}

fn read(session: &Session, known: &mut Option<Words>) -> windows::core::Result<Song> {
    let info = session.GetPlaybackInfo()?;
    let playing = info.PlaybackStatus()? == Status::Playing;
    let controls = info.Controls()?;
    let words = answer(&session.TryGetMediaPropertiesAsync()?)?;
    let (title, artist) = (words.Title()?.to_string(), words.Artist()?.to_string());
    let app = session.SourceAppUserModelId()?.to_string();
    let exe = std::env::current_exe().ok().and_then(|e| Some(e.file_name()?.to_string_lossy().into_owned()));
    let own = exe.is_some_and(|e| app.eq_ignore_ascii_case(&e) || app.to_lowercase().ends_with(&format!("\\{}", e.to_lowercase())));
    let film = info.PlaybackType().and_then(|t| t.Value()).is_ok_and(|t| t == MediaPlaybackType::Video);
    let cover = match known {
        Some((a, t, r, Some(cover))) if *a == app && *t == title && *r == artist => Some(cover.clone()),
        _ => {
            let cover = words.Thumbnail().ok().and_then(|t| picture(&t).ok().flatten()).map(Arc::new);
            *known = Some((app, title.clone(), artist.clone(), cover.clone()));
            cover
        }
    };
    let line = session.GetTimelineProperties()?;
    let seconds = |t: windows::core::Result<windows::Foundation::TimeSpan>| t.map_or(0.0, |t| t.Duration as f64 / 1e7);
    let start = seconds(line.StartTime());
    let length = (seconds(line.EndTime()) - start).max(0.0);
    let mut at = seconds(line.Position()) - start;
    if playing {
        // Programs tell their place only now and then, and Windows notes when. From 1601.
        const TO_1970: f64 = 11_644_473_600.0;
        let told = line.LastUpdatedTime().map_or(0.0, |t| t.UniversalTime as f64 / 1e7 - TO_1970);
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
        if told > 0.0 && now > told {
            at += now - told;
        }
    }
    Ok(Song {
        others: 0,
        own: own.then_some(if film { "video" } else { "music" }),
        title,
        artist,
        playing,
        at: if length > 0.0 { at.clamp(0.0, length) } else { 0.0 },
        length,
        read: Instant::now(),
        tint: cover.as_ref().and_then(|c| tint_of(c)),
        cover,
        next: controls.IsNextEnabled().unwrap_or(true),
        back: controls.IsPreviousEnabled().unwrap_or(true),
        seek: controls.IsPlaybackPositionEnabled().unwrap_or(false) && length > 0.0,
    })
}

/// Covers are not larger than this. A program that gives more is not believed.
const MOST: u64 = 24 << 20;

fn picture(of: &IRandomAccessStreamReference) -> windows::core::Result<Option<ColorImage>> {
    let stream = answer(&of.OpenReadAsync()?)?;
    let size = stream.Size()?;
    if size == 0 || size > MOST {
        return Ok(None);
    }
    let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
    let got = reader.LoadAsync(size as u32)?.join()?;
    let mut bytes = vec![0; got as usize];
    reader.ReadBytes(&mut bytes)?;
    decode(&bytes)
}

/// The side of the pictures that are kept.
const SIDE: u32 = 224;

/// Reads a picture of any kind that Windows knows, and makes it small.
fn decode(bytes: &[u8]) -> windows::core::Result<Option<ColorImage>> {
    decode_to(bytes, SIDE)
}

/// The same with the length of its shorter side.
pub fn decode_to(bytes: &[u8], side: u32) -> windows::core::Result<Option<ColorImage>> {
    unsafe {
        let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = factory.CreateStream()?;
        stream.InitializeFromMemory(bytes)?;
        let frame = factory.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h)?;
        if w == 0 || h == 0 {
            return Ok(None);
        }
        let scale = (side as f32 / w.min(h) as f32).min(1.0);
        let (w, h) = (((w as f32 * scale) as u32).clamp(1, 4 * side), ((h as f32 * scale) as u32).clamp(1, 4 * side));
        let small = factory.CreateBitmapScaler()?;
        small.Initialize(&frame, w, h, WICBitmapInterpolationModeFant)?;
        let plain = factory.CreateFormatConverter()?;
        plain.Initialize(&small, &GUID_WICPixelFormat32bppPRGBA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let mut pixels = vec![0; (w * h * 4) as usize];
        plain.CopyPixels(std::ptr::null(), w * 4, &mut pixels)?;
        Ok(Some(ColorImage::from_rgba_premultiplied([w as usize, h as usize], &pixels)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_one_started_last_is_shown() {
        let mut c = Choice::default();
        let all = |plays: [bool; 3]| ["music", "film", "page"].iter().zip(plays).map(|(n, p)| (n.to_string(), p)).collect::<Vec<_>>();
        assert_eq!(c.pick(&all([false; 3]), Some("film")), Some(1), "as Windows says");
        assert_eq!((c.pick(&all([true, false, false]), Some("film")), c.others()), (Some(0), 2), "the paused ones can be reached");
        assert_eq!(c.pick(&all([true, false, true]), Some("music")), Some(2));
        // The user goes through all of them, and back to the first.
        let round: Vec<_> = (0..3).map(|_| { c.next(); c.pick(&all([true, false, true]), None).unwrap() }).collect();
        assert_eq!(round, [0, 1, 2]);
        // Something new goes first.
        c.next();
        assert_eq!(c.pick(&all([true, true, true]), None), Some(1));
        // It is paused elsewhere, and the one before it is shown again. When all are silent, the last one stays.
        assert_eq!(c.pick(&all([true, false, true]), None), Some(2));
        assert_eq!((c.pick(&all([false; 3]), Some("music")), c.others()), (Some(2), 2));
        // What is paused in the Island stays there while another plays, and can go on.
        assert_eq!(c.pick(&all([true, false, false]), None), Some(0));
        assert_eq!(c.pick(&all([true, true, false]), None), Some(1));
        c.hold();
        assert_eq!(c.pick(&all([true, false, false]), None), Some(1));
        assert_eq!(c.pick(&all([true, true, false]), None), Some(1));
        c.next();
        assert_eq!(c.pick(&[], None), None);
    }

    #[test]
    fn two_windows_of_one_program_are_not_mixed_up() {
        let mark = |name: &str, place: usize, title: &str| Marks { name: name.into(), place, words: (!title.is_empty()).then(|| (title.into(), String::new())) };
        // The second film begins, and Windows puts it first.
        let old = [mark("toolbox", 1, "One"), mark("page", 2, "")];
        assert_eq!(found_again(&old, &[mark("toolbox", 8, "Two"), mark("toolbox", 9, "One"), mark("page", 7, "")]), [None, Some(0), Some(1)]);
        // They change places, and one goes on to its next film.
        let old = [mark("toolbox", 1, "One"), mark("toolbox", 2, "Two")];
        assert_eq!(found_again(&old, &[mark("toolbox", 2, "Two"), mark("toolbox", 1, "Three")]), [Some(1), Some(0)]);
        assert_eq!(found_again(&old, &[mark("toolbox", 5, "Two")]), [Some(1)], "the first one was closed");
    }

    /// What Windows knows of now, without names of songs. Presses nothing.
    #[test]
    #[ignore]
    fn what_plays_here() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let manager = Manager::RequestAsync().unwrap().join().unwrap();
        println!("current: {:?}", manager.GetCurrentSession().and_then(|s| s.SourceAppUserModelId()));
        for s in manager.GetSessions().unwrap() {
            let c = s.GetPlaybackInfo().and_then(|i| i.Controls()).unwrap();
            println!("{:?} status {:?} toggle {:?} play {:?} pause {:?} next {:?}", s.SourceAppUserModelId(), s.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()), c.IsPlayPauseToggleEnabled(), c.IsPlayEnabled(), c.IsPauseEnabled(), c.IsNextEnabled());
            let since = Instant::now();
            let words = s.TryGetMediaPropertiesAsync().and_then(|w| w.join());
            println!("   words after {:?}, title of {:?} letters", since.elapsed(), words.and_then(|w| w.Title()).map(|t| t.len()));
        }
    }

    /// `TOOLBOX_TWO` is a folder with `Test_red.mp4` and `Test_blue.mp4`. Two windows play them, and only the one that is shown comes over.
    #[test]
    #[ignore = "opens two windows"]
    fn of_two_films_only_the_current_one_is_seen() {
        let folder = std::path::PathBuf::from(std::env::var("TOOLBOX_TWO").unwrap());
        let home = folder.join("home");
        crate::places::keep_apart(&home);
        let program = std::env::var("TOOLBOX_PROGRAM").unwrap();
        let open = |film: &str, new: bool| {
            let mut c = std::process::Command::new(&program);
            c.arg("--apart").arg(&home);
            if new {
                c.arg("--new");
            }
            c.arg(folder.join(film)).spawn().unwrap()
        };
        let (send, songs) = channel();
        let watch = watch(move |song| {
            let _ = send.send(song);
        });
        let mut eye = crate::media::tile::Watched::default();
        let mut song: Option<Song> = None;
        // Counts the red, the blue and the mixed pictures, and says what is shown.
        let mut see = |time: u64| {
            let (since, mut seen) = (Instant::now(), [0; 3]);
            while since.elapsed() < Duration::from_millis(time) {
                while let Ok(new) = songs.try_recv() {
                    song = new;
                }
                if let Some(picture) = song.as_ref().filter(|s| s.playing).and_then(|s| eye.look(&s.title, s.length)) {
                    let all = |of: fn(&eframe::egui::Color32) -> bool| picture.pixels().iter().all(of);
                    seen[if all(|p| p.r() > 150 && p.b() < 90) { 0 } else if all(|p| p.b() > 150 && p.r() < 90) { 1 } else { 2 }] += 1;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            let shown = song.as_ref().filter(|s| s.title.starts_with("Test")).map(|s| (s.title.clone(), s.playing, s.others));
            println!("{shown:?} red {} blue {} mixed {}", seen[0], seen[1], seen[2]);
            (shown.map(|s| s.0).unwrap_or_default(), seen)
        };
        let mut windows = vec![open("Test_red.mp4", false)];
        see(5000);
        let first = see(2500);
        windows.push(open("Test_blue.mp4", true));
        see(5000);
        let second = see(3000);
        // The user goes to the other one.
        watch.press(Press::Other);
        see(700);
        let third = see(2500);
        for w in &mut windows {
            let _ = w.kill();
            let _ = w.wait();
        }
        assert!(first.0.contains("red") && first.1[0] > 10 && first.1[1..] == [0, 0], "{first:?}");
        assert!(second.0.contains("blue") && second.1[1] > 10 && second.1[0] + second.1[2] == 0, "{second:?}");
        assert!(third.0.contains("red") && third.1[0] > 10 && third.1[1..] == [0, 0], "{third:?}");
    }

    #[test]
    fn covers_are_read_and_made_small() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let mut file = Vec::new();
        let mut encoder = png::Encoder::new(&mut file, 640, 480);
        encoder.set_color(png::ColorType::Rgb);
        encoder.write_header().unwrap().write_image_data(&[200, 40, 90].repeat(640 * 480)).unwrap();
        let image = decode(&file).unwrap().unwrap();
        assert_eq!(image.resolution(), [298, 224]);
        assert_eq!(image.pixels()[500], eframe::egui::Color32::from_rgb(200, 40, 90));
        assert!(decode(b"no picture at all").is_err());
    }
}
