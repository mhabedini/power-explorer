//! Small pictures of a film for its time bar. A thread of its own has the file open a second time and
//! makes them ahead: a few from all over the film soon after it was opened, and all once the pointer
//! was on the bar. The place under the pointer goes first. Each round goes from the front of the file to
//! its end, so that a hard disk moves one way.

use super::ffmpeg::{self, Decoder, Frame, Got, How, Input};
use super::links;
use super::tags::small;
use eframe::egui::{self, ColorImage, TextureHandle};
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// The longer side of a picture. One takes about 220 KB.
const SIDE: u32 = 320;
/// The bar has about as many places as this.
const PLACES: f64 = 240.0;
/// Every so many places in the first round.
const FIRST: u32 = 8;
/// The film itself starts first.
const DELAY: Duration = Duration::from_secs(2);
/// When a place that has not arrived is looked at again.
const AGAIN: Duration = Duration::from_secs(4);
/// With nothing to do for so long, it lets go of the film. In 4K the graphics card keeps half a gigabyte for one decoder.
const REST: Duration = Duration::from_millis(if cfg!(test) { 300 } else { 2000 });
/// The farthest that a picture may be from the pointer, as a part of the places.
const NEAR: u32 = PLACES as u32 / 10;

#[derive(Default)]
struct Wish {
    /// Under the pointer.
    place: Option<u32>,
    /// The pointer was on the bar.
    all: bool,
}

#[derive(Default)]
struct Asked {
    wish: Mutex<Wish>,
    changed: Condvar,
    stop: Arc<AtomicBool>,
    /// The film is open here, and takes memory.
    open: AtomicBool,
}

pub struct Previews {
    pub path: String,
    /// Seconds from one place to the next.
    step: f64,
    asked: Arc<Asked>,
    answers: Receiver<(u32, ColorImage)>,
    made: BTreeMap<u32, ColorImage>,
    shown: Option<(u32, TextureHandle)>,
}

impl Previews {
    /// `None` for a link of which nothing can be read so far.
    pub fn new(ctx: &egui::Context, path: &str, duration: f64) -> Option<Self> {
        if links::local(path).is_none() && links::peek(path).is_none() {
            return None;
        }
        let step = (duration / PLACES).max(1.0);
        let places = (duration / step).ceil() as u32;
        let asked = Arc::new(Asked::default());
        let (tell, answers) = channel();
        let (of, wake, name) = (asked.clone(), ctx.clone(), path.to_owned());
        std::thread::spawn(move || run(&of, &name, step, places, &tell, &wake));
        Some(Self { path: path.to_owned(), step, asked, answers, made: BTreeMap::new(), shown: None })
    }

    /// The picture at a time, or the nearest there is until that one is made.
    pub fn at(&mut self, ctx: &egui::Context, time: f64) -> Option<TextureHandle> {
        self.made.extend(self.answers.try_iter());
        let place = (time.max(0.0) / self.step) as u32;
        {
            let mut wish = self.asked.wish.lock().unwrap_or_else(|e| e.into_inner());
            let new = Some(place).filter(|p| !self.made.contains_key(p));
            if wish.place != new || !wish.all {
                *wish = Wish { place: new, all: true };
                self.asked.changed.notify_all();
            }
        }
        let near = nearest(&self.made, place)?;
        if self.shown.as_ref().is_none_or(|s| s.0 != near) {
            let texture = ctx.load_texture("preview", self.made[&near].clone(), egui::TextureOptions::LINEAR);
            self.shown = Some((near, texture));
        }
        self.shown.as_ref().map(|s| s.1.clone())
    }
}

/// The place with a picture that is closest, unless that is far away.
fn nearest<T>(made: &BTreeMap<u32, T>, place: u32) -> Option<u32> {
    let before = made.range(..=place).next_back().map(|m| *m.0);
    let after = made.range(place..).next().map(|m| *m.0);
    before.into_iter().chain(after).min_by_key(|p| p.abs_diff(place)).filter(|p| p.abs_diff(place) <= NEAR)
}

impl Drop for Previews {
    fn drop(&mut self) {
        self.asked.stop.store(true, Relaxed);
        self.asked.changed.notify_all();
    }
}

/// All places, a few from everywhere first and then those between them.
fn rounds(places: u32) -> Vec<u32> {
    let mut list: Vec<u32> = (FIRST / 2..places).step_by(FIRST as usize).collect();
    let mut every = FIRST;
    while every > 1 {
        every /= 2;
        let had: std::collections::HashSet<u32> = list.iter().copied().collect();
        list.extend((every / 2..places).step_by(every as usize).filter(|p| !had.contains(p)));
    }
    list
}

fn run(asked: &Asked, path: &str, step: f64, places: u32, tell: &Sender<(u32, ColorImage)>, wake: &egui::Context) {
    crate::files::lower_priority();
    let order = rounds(places);
    let first = places.div_ceil(FIRST) as usize;
    let whole = links::local(path).is_some();
    let begun = Instant::now();
    let mut maker: Option<Maker> = None;
    // `None` when it is done with, or else when to look again.
    let mut done: HashMap<u32, Option<Instant>> = HashMap::new();
    let mut rest = Instant::now();
    loop {
        let (place, pointed) = {
            let mut wish = asked.wish.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if asked.stop.load(Relaxed) {
                    return;
                }
                let now = Instant::now();
                let open = |p: &u32| done.get(p).is_none_or(|again| again.is_some_and(|a| a <= now));
                if let Some(place) = wish.place.filter(open) {
                    break (place, true);
                }
                let ahead = match wish.all {
                    true => &order[..],
                    // A download that comes in has better things to do until someone looks.
                    false if whole && begun.elapsed() >= DELAY => &order[..first.min(order.len())],
                    false => &[],
                };
                let next = ahead.iter().copied().find(|p| open(p));
                match next {
                    Some(place) if rest <= now => break (place, false),
                    None if maker.is_some() && now >= rest + REST => {
                        // It takes a moment, and the window should not wait for it.
                        drop(wish);
                        maker = None;
                        asked.open.store(false, Relaxed);
                        wish = asked.wish.lock().unwrap_or_else(|e| e.into_inner());
                    }
                    _ => {
                        let wait = if next.is_some() { rest - now } else { Duration::from_millis(500) };
                        wish = asked.changed.wait_timeout(wish, wait).unwrap_or_else(|e| e.into_inner()).0;
                    }
                }
            }
        };
        let start = Instant::now();
        if maker.is_none() {
            maker = Maker::open(path, &asked.stop);
            asked.open.store(maker.is_some(), Relaxed);
        }
        if maker.is_none() && whole {
            return;
        }
        // In a film without an index the picture may be from a place beside it. That one counts too,
        // and the next guess is closer.
        for _ in 0..if pointed { 3 } else { 1 } {
            let made = maker.as_mut().and_then(|m| m.picture((place as f64 + 0.5) * step));
            if asked.stop.load(Relaxed) {
                return;
            }
            let Some((image, time)) = made else { break };
            let at = (time.max(0.0) / step) as u32;
            done.insert(at, None);
            if tell.send((at, image)).is_err() {
                return;
            }
            wake.request_repaint();
            if at.abs_diff(place) <= 1 {
                break;
            }
        }
        let again = !whole && !matches!(done.get(&place), Some(None));
        done.insert(place, again.then(|| Instant::now() + AGAIN));
        // The film needs the drive too.
        rest = Instant::now() + start.elapsed();
    }
}

struct Maker {
    input: Input,
    decoder: Decoder,
    parameters: ffmpeg::Parameters,
    /// The graphics card decodes, which takes a third of the time.
    card: bool,
    stream: usize,
    pixel: f64,
    angle: u32,
}

impl Maker {
    fn open(path: &str, stop: &Arc<AtomicBool>) -> Option<Self> {
        let mut input = match links::local(path) {
            Some(file) => Input::open(&file.to_string_lossy(), stop).ok()?,
            None => Input::arriving(links::peek(path)?, &links::file_name(path), stop).ok()?,
        };
        let stream = input.best(ffmpeg::AVMEDIA_TYPE_VIDEO)?;
        let parameters = input.parameters(stream)?;
        let shape = input.streams()[stream].sample_aspect_ratio;
        let pixel = if shape.num > 0 && shape.den > 0 { ffmpeg::seconds(shape) } else { 1.0 };
        input.only(|i| i == stream);
        let card = Decoder::open(&parameters, How::Card).ok();
        let angle = parameters.angle();
        let (card, decoder) = (card.is_some(), card.or_else(|| Decoder::open(&parameters, How::Cores).ok())?);
        Some(Self { decoder, input, parameters, card, stream, pixel, angle })
    }

    /// A picture about at a time from which the film can be decoded, so that only that one is read,
    /// and the time that it counts for.
    fn picture(&mut self, time: f64) -> Option<(ColorImage, f64)> {
        let (image, read) = self.try_picture(time);
        // The card may know the format and still not this film.
        if image.is_none() && read && self.card {
            (self.decoder, self.card) = (Decoder::open(&self.parameters, How::Cores).ok()?, false);
            return self.try_picture(time).0;
        }
        image
    }

    /// Also whether anything was read.
    fn try_picture(&mut self, time: f64) -> (Option<(ColorImage, f64)>, bool) {
        let start = self.input.start();
        self.decoder.flush();
        let Some(time) = self.input.seek_about(time + start).map(|t| t - start) else { return (None, false) };
        let mut frame = Frame::new();
        let mut begun = false;
        for _ in 0..2000 {
            let packet = self.input.read().ok();
            if let Some(p) = &packet {
                let key = p.get().flags & ffmpeg::AV_PKT_FLAG_KEY != 0;
                if p.get().stream_index as usize != self.stream || p.is_blank() || !begun && !key {
                    continue;
                }
            }
            // One is enough for most, and the decoder gives it out once told that no more come.
            let first = !begun && packet.is_some();
            begun |= first;
            let _ = self.decoder.send(packet.as_ref());
            if first {
                let _ = self.decoder.send(None);
            }
            match self.decoder.receive(&mut frame) {
                Got::Frame => {
                    let copy = if frame.get().format == ffmpeg::AV_PIX_FMT_D3D11 { ffmpeg::from_card(&frame, None) } else { Some(frame) };
                    return (copy.and_then(|f| small(&f, SIDE, self.pixel, self.angle)).map(|i| (i, time)), true);
                }
                // Some need more than the one: from here on they get it as usual.
                Got::End if first => self.decoder.flush(),
                _ if packet.is_none() => break,
                _ => {}
            }
        }
        (None, begun)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    #[test]
    fn begins_everywhere() {
        let order = rounds(240);
        assert!(order[..30].windows(2).all(|w| w[1] - w[0] == FIRST));
        let mut all = order.clone();
        all.sort();
        assert_eq!(all, (0..240).collect::<Vec<_>>());
        assert_eq!(rounds(1), [0]);
        let made = BTreeMap::from([(4, ()), (12, ())]);
        assert_eq!([0, 7, 9, 12, 30, 200].map(|p| nearest(&made, p)), [Some(4), Some(4), Some(12), Some(12), Some(12), None]);
    }

    /// `TOOLBOX_FILM=film.mkv cargo test fills_the_bar -- --ignored --nocapture`: how soon there are
    /// pictures all over the bar.
    #[test]
    #[ignore]
    fn fills_the_bar() {
        let path = std::env::var("TOOLBOX_FILM").unwrap();
        let length = Input::open(&path, &Arc::default()).unwrap().duration().unwrap();
        let ctx = egui::Context::default();
        let mut previews = Previews::new(&ctx, &path, length).unwrap();
        let start = Instant::now();
        let mut said = 0;
        while start.elapsed() < Duration::from_secs(25) {
            std::thread::sleep(Duration::from_millis(100));
            // The pointer comes after a while, and moves along.
            let seconds = start.elapsed().as_secs_f64();
            if seconds > 10.0 {
                previews.at(&ctx, length * ((seconds - 10.0) / 15.0));
            } else {
                previews.made.extend(previews.answers.try_iter());
            }
            if seconds as u32 / 2 > said {
                said = seconds as u32 / 2;
                println!("{seconds:.0} s: {} pictures", previews.made.len());
            }
        }
        assert!(previews.made.len() > 30);
    }

    /// It would otherwise keep a second decoder for as long as the film is open.
    #[test]
    fn it_lets_go_of_the_film_when_all_is_made() {
        use crate::media::ffmpeg::samples::{Rgba, moving};
        let folder = crate::scratch::Scratch::new("small film");
        let path = folder.join("a.mkv").to_string_lossy().into_owned();
        let (w, h) = (320, 180);
        let pictures: Vec<Vec<u8>> = (0..40).map(|n| (0..w * h).flat_map(|i| [(i % w / 2 + n) as u8, (i / w) as u8, 90, 255]).collect()).collect();
        let all: Vec<Rgba> = pictures.iter().map(|p| (&p[..], w, h)).collect();
        assert!(moving(&path, c"matroska", c"mjpeg", "yuvj420p", &all));
        let ctx = egui::Context::default();
        let mut previews = Previews::new(&ctx, &path, 4.0).unwrap();
        let wait = |what: &str, done: &mut dyn FnMut() -> bool| {
            let begun = Instant::now();
            while !done() {
                assert!(begun.elapsed() < Duration::from_secs(20), "waited too long: {what}");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let asked = previews.asked.clone();
        wait("a picture", &mut || previews.at(&ctx, 1.0).is_some());
        wait("all of them", &mut || { previews.at(&ctx, 1.0); previews.made.len() == 4 });
        wait("letting go", &mut || !asked.open.load(Relaxed));
        // One that is missed again brings it back.
        previews.made.clear();
        *asked.wish.lock().unwrap() = Wish { place: Some(9), all: true };
        asked.changed.notify_all();
        wait("coming back", &mut || asked.open.load(Relaxed));
        wait("letting go again", &mut || !asked.open.load(Relaxed));
    }

    /// What this process holds, in MB: in the memory of the graphics card, and in its own.
    pub fn held() -> [u64; 2] {
        use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO, IDXGIAdapter3, IDXGIFactory1};
        use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
        use windows::Win32::System::Threading::GetCurrentProcess;
        use windows::core::Interface;
        unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1().unwrap();
            let adapters = (0..).map_while(|n| factory.EnumAdapters1(n).ok()).filter_map(|a| a.cast::<IDXGIAdapter3>().ok());
            let of_card = adapters.map(|a| {
                [DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL].into_iter().map(|group| {
                    let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
                    a.QueryVideoMemoryInfo(0, group, &mut info).map_or(0, |()| info.CurrentUsage)
                }).sum::<u64>()
            });
            let mut own = PROCESS_MEMORY_COUNTERS_EX { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32, ..Default::default() };
            GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut own).cast::<PROCESS_MEMORY_COUNTERS>(), own.cb).unwrap();
            [of_card.sum::<u64>() >> 20, own.PrivateUsage as u64 >> 20]
        }
    }

    /// `cargo test what_a_large_film_holds -- --ignored --nocapture`: where the memory goes while a film in 4K plays.
    #[test]
    #[ignore]
    fn what_a_large_film_holds() {
        use crate::media::engine::Engine;
        use crate::media::ffmpeg::samples::{Rgba, moving};
        let folder = crate::scratch::Scratch::new("large film");
        let path = folder.join("a.mkv").to_string_lossy().into_owned();
        let (w, h) = (3840, 2160);
        let pictures: Vec<Vec<u8>> = (0..6).map(|n| (0..w * h).flat_map(|i| [((i % w + n * 90) / 16) as u8, (i / w / 9) as u8, 90, 255]).collect()).collect();
        let all: Vec<Rgba> = (0..60).map(|n| (&pictures[n % 6][..], w, h)).collect();
        let kinds = [(c"hevc_qsv", "p010le"), (c"hevc_mf", "nv12"), (c"libkvazaar", "yuv420p"), (c"h264_qsv", "nv12"), (c"h264_mf", "nv12")];
        let only = std::env::var("TOOLBOX_KIND").unwrap_or_default();
        let made = kinds.into_iter().filter(|k| k.0.to_string_lossy().contains(&only)).find(|(name, format)| moving(&path, c"matroska", name, format, &all));
        println!("made with {:?}", made.expect("no encoder").0);
        drop(all);
        drop(pictures);
        let settle = || std::thread::sleep(Duration::from_millis(400));
        let say = |what: &str| { settle(); let [card, own] = held(); println!("{what:<44} graphics {card:>5} MB, all of the process {own:>5} MB"); };
        say("nothing");
        let lean = std::env::var_os("TOOLBOX_LEAN").is_some();
        let gpu = crate::media::screen::tests::gpu_with(if lean { eframe::wgpu::MemoryHints::MemoryUsage } else { Default::default() });
        say(if lean { "the window's side of the card, small blocks" } else { "the window's side of the card" });
        let mut maker = Maker::open(&path, &Arc::default()).unwrap();
        assert!(maker.picture(2.0).is_some());
        println!("on the card: {}", maker.card);
        say("one small picture for the bar was made");
        drop(maker);
        say("its decoder is gone");
        let ctx = egui::Context::default();
        let mut engine = Engine::new(&ctx, Some(gpu)).unwrap();
        engine.open(&path);
        engine.play();
        let play = |engine: &mut Engine, seconds: f32| {
            let begun = Instant::now();
            while begun.elapsed().as_secs_f32() < seconds {
                engine.picture();
                std::thread::sleep(Duration::from_millis(16));
            }
        };
        play(&mut engine, 1.5);
        let [card, own] = held();
        println!("{:<44} graphics {card:>5} MB, all of the process {own:>5} MB", "the film plays");
        let mut previews = Previews::new(&ctx, &path, 6.0).unwrap();
        play(&mut engine, 0.5);
        previews.at(&ctx, 3.0);
        play(&mut engine, 2.0);
        let [card, own] = held();
        previews.at(&ctx, 3.0);
        println!("{:<44} graphics {card:>5} MB, all of the process {own:>5} MB", format!("and {} small pictures are made", previews.made.len()));
        std::thread::sleep(Duration::from_secs(6));
        say("a while after the last of them");
        drop((engine, previews));
        settle();
        say("all is closed");
    }

    /// `TOOLBOX_FILM=film.mkv TOOLBOX_JUMPS=60,600 cargo test makes_previews -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn makes_previews() {
        let path = std::env::var("TOOLBOX_FILM").unwrap();
        let start = std::time::Instant::now();
        let mut maker = Maker::open(&path, &Arc::default()).expect("no picture");
        println!("opened after {} ms", start.elapsed().as_millis());
        for to in std::env::var("TOOLBOX_JUMPS").unwrap().split(',') {
            let start = std::time::Instant::now();
            let image = maker.picture(to.parse().unwrap()).map(|m| m.0);
            println!("{to}: {:?} after {} ms", image.as_ref().map(|i| i.resolution()), start.elapsed().as_millis());
            if let (Some(image), Ok(folder)) = (image, std::env::var("TOOLBOX_OUT")) {
                let bytes: Vec<u8> = image.pixels().iter().flat_map(|p| p.to_array()).collect();
                let file = std::fs::File::create(format!("{folder}/preview-{to}.png")).unwrap();
                let mut png = png::Encoder::new(file, image.resolution()[0] as u32, image.resolution()[1] as u32);
                png.set_color(png::ColorType::Rgba);
                png.write_header().unwrap().write_image_data(&bytes).unwrap();
            }
        }
    }
}
