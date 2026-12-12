//! The talk of a room: everybody can turn on their microphone and camera. Both are off at first, and nobody is asked to
//! pick up. Sounds and pictures go straight to each of the others, sealed like everything else of the room.

mod mic;
mod sound;
mod wire;

use super::lock;
use super::room::{Room, Talk};
use crate::device::camera;
use crate::media::ffmpeg::{self, AV_CODEC_ID_AAC, AV_CODEC_ID_H264, Decoder, Encoder, Frame, Got, Mixer, Packet, Scaler};
use eframe::egui::{Color32, ColorImage};
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex, Weak, mpsc};
use std::time::{Duration, Instant};
use wire::{AAC, ASK, Bit, H264, Joiner, KEY, Out, PICTURE, SOUND, split};

/// Pictures of a camera in a second, and the largest that are sent.
const PICTURES: u32 = 15;
const LARGEST: (usize, usize) = (640, 360);
/// Bits of the voice in a second.
const VOICE: i64 = 48_000;
/// Louder than this somebody speaks.
const SPEAKS: f32 = 0.012;
/// A camera that sends nothing for so long is shown no more.
const STILL: Duration = Duration::from_secs(5);

/// What is known of somebody's voice and camera.
#[derive(Clone, Default)]
pub struct Face {
    /// The last picture, and its number.
    pub picture: Option<(u64, Arc<ColorImage>)>,
    seen: Option<Instant>,
    spoke: Option<Instant>,
    pub muted: bool,
}

impl Face {
    pub fn speaks(&self) -> bool {
        !self.muted && self.spoke.is_some_and(|s| s.elapsed() < Duration::from_millis(400))
    }

    fn hear(&mut self, sound: &[f32]) {
        let power = sound.iter().map(|s| s * s).sum::<f32>() / sound.len().max(1) as f32;
        if power.sqrt() > SPEAKS {
            self.spoke = Some(Instant::now());
        }
    }

    fn see(&mut self, picture: ColorImage) {
        let number = self.picture.as_ref().map_or(0, |p| p.0 + 1);
        (self.picture, self.seen) = (Some((number, Arc::new(picture))), Some(Instant::now()));
    }
}

struct Shared {
    /// `None` as soon as the room is left.
    room: Weak<Mutex<Room>>,
    faces: Mutex<BTreeMap<String, Face>>,
    /// Somebody lost a picture and needs one that stands alone.
    key: AtomicBool,
    /// Counters of what is sent.
    sounds: AtomicU32,
    pictures: AtomicU32,
    /// Why the microphone or the camera does not work.
    trouble: Mutex<Option<String>>,
    begin: Instant,
    wake: Box<dyn Fn() + Send + Sync>,
}

impl Shared {
    fn send(&self, what: u8, codec: u8, bytes: Vec<u8>) {
        let counter = if what == SOUND { &self.sounds } else { &self.pictures };
        let bit = Bit { what, codec, turn: 0, number: counter.fetch_add(1, Relaxed), time: self.begin.elapsed().as_millis() as u32, bytes };
        if let Some(room) = self.room.upgrade() {
            lock(&room).send_media(&split(&bit), what != SOUND);
        }
    }

    fn face(&self, id: &str, change: impl FnOnce(&mut Face)) {
        change(lock(&self.faces).entry(id.to_owned()).or_default());
    }

    fn trouble(&self, why: String) {
        *lock(&self.trouble) = Some(why);
        (self.wake)();
    }
}

/// A microphone or camera that is on. Dropping it turns it off.
struct On(Arc<AtomicBool>);

impl Drop for On {
    fn drop(&mut self) {
        self.0.store(true, Relaxed);
    }
}

impl On {
    fn start(shared: &Arc<Shared>, run: impl FnOnce(&Arc<Shared>, &AtomicBool) -> Result<(), String> + Send + 'static) -> Self {
        let (stop, shared) = (Arc::new(AtomicBool::new(false)), shared.clone());
        let halt = stop.clone();
        std::thread::spawn(move || {
            let ended = run(&shared, &halt);
            if let Err(why) = ended && !halt.swap(true, Relaxed) {
                shared.trouble(why);
            }
        });
        Self(stop)
    }

    fn runs(&self) -> bool {
        !self.0.load(Relaxed)
    }
}

pub struct Call {
    me: String,
    room: Arc<Mutex<Room>>,
    shared: Arc<Shared>,
    mic: Option<On>,
    cam: Option<On>,
    sees: bool,
}

impl Call {
    pub(super) fn new(room: Arc<Mutex<Room>>, wake: impl Fn() + Send + Sync + 'static) -> Self {
        let (tell, came) = mpsc::channel();
        let me = {
            let mut room = lock(&room);
            room.media = Some(tell);
            room.me.clone()
        };
        let shared = Arc::new(Shared {
            room: Arc::downgrade(&room), faces: Mutex::default(), key: AtomicBool::new(false), sounds: AtomicU32::new(0), pictures: AtomicU32::new(0), //
            trouble: Mutex::default(), begin: Instant::now(), wake: Box::new(wake),
        });
        let listener = shared.clone();
        // It ends with the room, which has the other end.
        std::thread::spawn(move || listen(&listener, &came));
        let call = Self { me, room, shared, mic: None, cam: None, sees: true };
        call.tell();
        call
    }

    /// The others hear how it stands.
    fn tell(&self) {
        let talk = Talk { mic: self.hears_me(), cam: self.sees_me(), see: self.sees };
        lock(&self.room).here.call = Some(talk);
    }

    pub fn hears_me(&self) -> bool {
        self.mic.as_ref().is_some_and(On::runs)
    }

    pub fn sees_me(&self) -> bool {
        self.cam.as_ref().is_some_and(On::runs)
    }

    /// The cameras of the others are shown.
    pub fn sees(&self) -> bool {
        self.sees
    }

    pub fn set_mic(&mut self, on: bool, made_up: bool) {
        let kind = if made_up { mic::Kind::MadeUp } else { mic::Kind::Real };
        self.mic = (on && !self.hears_me()).then(|| On::start(&self.shared, move |s, stop| speak(s, stop, kind)));
        self.tell();
    }

    pub fn set_cam(&mut self, on: bool, made_up: bool) {
        self.cam = (on && !self.sees_me()).then(|| On::start(&self.shared, move |s, stop| show(s, stop, made_up)));
        if !on {
            self.shared.face(&self.me, |f| f.picture = None);
        }
        self.tell();
    }

    pub fn set_sees(&mut self, on: bool) {
        self.sees = on;
        self.tell();
    }

    pub fn mute(&self, id: &str, on: bool) {
        self.shared.face(id, |f| f.muted = on);
    }

    pub fn face(&self, id: &str) -> Face {
        let mut face = lock(&self.shared.faces).get(id).cloned().unwrap_or_default();
        if face.seen.is_none_or(|s| s.elapsed() > STILL) {
            face.picture = None;
        }
        face
    }

    /// Why the microphone or the camera does not work, once.
    pub fn trouble(&self) -> Option<String> {
        let why = lock(&self.shared.trouble).take();
        if why.is_some() {
            self.tell();
        }
        why
    }

    /// Made-up faces, for the pictures of the tour.
    pub fn make_up(&self) {
        let ids = ["00000000000000a1", "00000000000000b2", self.me.as_str()];
        for (i, id) in ids.into_iter().enumerate() {
            self.shared.face(id, |f| {
                f.see(drawn(i as u32 * 7, i));
                f.seen = Some(Instant::now() + Duration::from_secs(600));
                f.spoke = (i == 0).then(|| Instant::now() + Duration::from_secs(600));
            });
        }
    }
}

impl Drop for Call {
    fn drop(&mut self) {
        let mut room = lock(&self.room);
        (room.media, room.here.call) = (None, None);
    }
}

// --- To the others ---

fn speak(shared: &Arc<Shared>, stop: &AtomicBool, kind: mic::Kind) -> Result<(), String> {
    let mut encoder = Encoder::sound(sound::RATE as i32, VOICE).map_err(|_| "The microphone cannot be used, as a part of the program is missing.")?;
    let me = shared.room.upgrade().map(|r| lock(&r).me.clone()).unwrap_or_default();
    let mut at = 0;
    mic::run(kind, stop, |samples| {
        shared.face(&me, |f| f.hear(samples));
        let Some(frame) = Frame::of_sound(samples, sound::RATE as i32) else { return };
        for packed in encoder.pack(&frame, at, false).unwrap_or_default() {
            shared.send(SOUND, AAC, packed.bytes);
        }
        at += samples.len() as i64;
    })
}

/// How many bits a second a camera may use, so that all of them together fit through a home connection.
fn bits_for(watchers: usize) -> i64 {
    match watchers {
        0..=2 => 420_000,
        3..=4 => 260_000,
        _ => 160_000,
    }
}

/// The size in which a picture is sent. Both sides are even, as packed pictures have to be.
fn size_for(width: usize, height: usize) -> (usize, usize) {
    let share = (LARGEST.0 as f64 / width as f64).min(LARGEST.1 as f64 / height as f64).min(1.0);
    let even = |n: usize| ((n as f64 * share / 2.0).round() as usize * 2).max(16);
    (even(width), even(height))
}

fn show(shared: &Arc<Shared>, stop: &AtomicBool, made_up: bool) -> Result<(), String> {
    let me = shared.room.upgrade().map(|r| lock(&r).me.clone()).unwrap_or_default();
    let job = (!made_up).then(|| camera::start(0));
    let (mut last, mut scaler) = (0, Scaler::new());
    let mut encoder: Option<(Encoder, (usize, usize), i64)> = None;
    let (mut watched, mut count, mut key, mut keyed) = (Vec::new(), 0i64, true, Instant::now());
    let every = Duration::from_micros(1_000_000 / PICTURES as u64);
    let mut due = Instant::now();
    while !stop.load(Relaxed) {
        if let Some(wait) = due.checked_duration_since(Instant::now()) {
            std::thread::sleep(wait);
        }
        due = (due + every).max(Instant::now());
        let picture = match &job {
            None => Arc::new(drawn(count as u32, 2)),
            Some(job) => {
                match job.poll() {
                    Some(Ok(Err(why))) => return Err(why),
                    Some(Err(_)) => return Err("The camera stopped sending pictures.".into()),
                    _ => {}
                }
                let live = job.live();
                match live.frame.filter(|_| live.frames != last) {
                    Some(frame) => {
                        last = live.frames;
                        frame
                    }
                    None => continue,
                }
            }
        };
        count += 1;
        shared.face(&me, |f| {
            let number = f.picture.as_ref().map_or(0, |p| p.0 + 1);
            (f.picture, f.seen) = (Some((number, picture.clone())), Some(Instant::now()));
        });
        (shared.wake)();
        let Some(room) = shared.room.upgrade() else { return Ok(()) };
        let watchers = lock(&room).watchers();
        drop(room);
        if watchers.is_empty() {
            watched.clear();
            continue;
        }
        // Who begins to look needs a picture that stands alone. So does who lost one, but not more than twice a second.
        key |= watchers.iter().any(|w| !watched.contains(w));
        if keyed.elapsed() > Duration::from_millis(500) {
            key |= shared.key.swap(false, Relaxed);
        }
        let [w, h] = picture.resolution();
        let (size, bits) = (size_for(w, h), bits_for(watchers.len()));
        watched = watchers;
        if encoder.as_ref().is_none_or(|e| (e.1, e.2) != (size, bits)) {
            let made = Encoder::pictures(size.0 as i32, size.1 as i32, PICTURES as i32, bits).map_err(|_| "The camera cannot be used, as a part of the program is missing.")?;
            (encoder, key) = (Some((made, size, bits)), true);
        }
        let Some((encoder, ..)) = &mut encoder else { continue };
        let bytes: &[u8] = picture.as_raw();
        let Some(yuv) = Frame::of_picture(bytes, w, h).and_then(|f| scaler.yuv(&f, size.0 as u32, size.1 as u32)) else { continue };
        for packed in encoder.pack(&yuv, count, key).unwrap_or_default() {
            if packed.key {
                (key, keyed) = (false, Instant::now());
            }
            shared.send(if packed.key { KEY } else { PICTURE }, H264, packed.bytes);
        }
    }
    Ok(())
}

/// A picture as from a camera, for tests and for the tour.
fn drawn(n: u32, kind: usize) -> ColorImage {
    let (w, h) = (480usize, 270usize);
    let ground = [Color32::from_rgb(0x8A, 0x5A, 0x44), Color32::from_rgb(0x3E, 0x5C, 0x76), Color32::from_rgb(0x4C, 0x6B, 0x4A)][kind % 3];
    let skin = [Color32::from_rgb(0xF1, 0xC2, 0x9B), Color32::from_rgb(0xD9, 0xA0, 0x74), Color32::from_rgb(0xEA, 0xB6, 0x8C)][kind % 3];
    let sway = (n as f32 / 9.0).sin() * 14.0;
    let pixel = |i: usize| {
        let (x, y) = ((i % w) as f32 - w as f32 / 2.0 - sway, (i / w) as f32);
        let oval = |cx: f32, cy: f32, rx: f32, ry: f32| ((x - cx) / rx).powi(2) + ((y - cy) / ry).powi(2) < 1.0;
        if oval(-20.0, 118.0, 6.0, 7.0) || oval(20.0, 118.0, 6.0, 7.0) {
            Color32::from_rgb(0x2B, 0x20, 0x1C)
        } else if oval(0.0, 128.0, 52.0, 66.0) && y > 84.0 {
            skin
        } else if oval(0.0, 112.0, 62.0, 70.0) {
            Color32::from_rgb(0x33, 0x25, 0x1E)
        } else if oval(0.0, 290.0, 118.0, 92.0) {
            ground.gamma_multiply(1.5)
        } else {
            Color32::from_rgb((ground.r() as f32 * (0.5 + y / 540.0)) as u8, (ground.g() as f32 * (0.5 + y / 540.0)) as u8, (ground.b() as f32 * (0.5 + y / 540.0)) as u8)
        }
    };
    ColorImage::new([w, h], (0..w * h).map(pixel).collect())
}

// --- From the others ---

/// What it takes to hear and see one person.
#[derive(Default)]
struct Ear {
    sounds: Joiner,
    pictures: Joiner,
    voice: Option<(Decoder, Option<Mixer>)>,
    eye: Option<(Decoder, Scaler)>,
    asked: Option<Instant>,
    last: Option<Instant>,
}

impl Ear {
    fn hear(&mut self, bytes: &[u8]) -> Vec<f32> {
        if self.voice.is_none() {
            self.voice = Decoder::plain(AV_CODEC_ID_AAC, sound::RATE as i32).ok().map(|d| (d, None));
        }
        let (Some((decoder, mixer)), Some(packet)) = (&mut self.voice, Packet::holding(bytes)) else { return Vec::new() };
        let (mut out, mut frame) = (Vec::new(), Frame::new());
        if decoder.send(Some(&packet)).is_ok() {
            while matches!(decoder.receive(&mut frame), Got::Frame) {
                if mixer.as_ref().is_none_or(|m| !m.fits(&frame, 1, sound::RATE)) {
                    *mixer = Mixer::new(&frame, 1, sound::RATE);
                }
                out.extend(mixer.as_mut().map(|m| m.mix(Some(&frame))).unwrap_or_default());
            }
        }
        out
    }

    /// `Err` when the pictures cannot be unpacked before the next key.
    fn see(&mut self, bit: &Bit) -> Result<Option<ColorImage>, ()> {
        if self.eye.is_none() {
            self.eye = Decoder::plain(AV_CODEC_ID_H264, 0).ok().map(|d| (d, Scaler::new()));
        }
        let (Some((decoder, scaler)), Some(packet)) = (&mut self.eye, Packet::holding(&bit.bytes)) else { return Ok(None) };
        let (mut last, mut frame) = (None, Frame::new());
        decoder.send(Some(&packet)).map_err(drop)?;
        while matches!(decoder.receive(&mut frame), Got::Frame) {
            last = Some(frame.take());
        }
        Ok(last.and_then(|f| picture_of(&f, scaler, bit.turn)))
    }
}

/// Turned as the camera was held. No larger than anybody sends it.
fn picture_of(frame: &Frame, scaler: &mut Scaler, turn: u8) -> Option<ColorImage> {
    let (w, h) = (frame.get().width.max(0) as usize, frame.get().height.max(0) as usize);
    if !(16..=1920).contains(&w) || !(16..=1920).contains(&h) {
        return None;
    }
    let rgba = scaler.rgba(frame, w as u32, h as u32)?;
    let mut room = Vec::new();
    let (bytes, pitch) = rgba.plane(0, w * 4, h, &mut room)?;
    let at = |x: usize, y: usize| {
        let p = &bytes[y * pitch + x * 4..][..3];
        Color32::from_rgb(p[0], p[1], p[2])
    };
    let size = if turn % 2 == 1 { [h, w] } else { [w, h] };
    let pixel = |i: usize| {
        let (x, y) = (i % size[0], i / size[0]);
        match turn {
            1 => at(y, h - 1 - x),
            2 => at(w - 1 - x, h - 1 - y),
            3 => at(w - 1 - y, x),
            _ => at(x, y),
        }
    };
    Some(ColorImage::new(size, (0..w * h).map(pixel).collect()))
}

fn listen(shared: &Arc<Shared>, came: &mpsc::Receiver<(String, Vec<u8>)>) {
    if ffmpeg::find().is_none() {
        return;
    }
    let (mut ears, mut speakers): (HashMap<String, Ear>, _) = (HashMap::new(), sound::Speakers::default());
    loop {
        let (id, piece) = match came.recv_timeout(Duration::from_secs(2)) {
            Ok(got) => got,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                speakers.rest();
                ears.retain(|id, ear| {
                    let stays = ear.last.is_some_and(|l| l.elapsed() < Duration::from_secs(30));
                    if !stays {
                        speakers.forget(id);
                    }
                    stays
                });
                continue;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        };
        let ear = ears.entry(id.clone()).or_default();
        ear.last = Some(Instant::now());
        match piece.first() {
            Some(&ASK) => shared.key.store(true, Relaxed),
            Some(&SOUND) => {
                for out in ear.sounds.take(&piece) {
                    let sound = match out {
                        // A short silence keeps the time.
                        Out::Lost(n) => vec![0.0; n.min(8) as usize * mic::FRAME],
                        Out::Whole(bit) if bit.codec == AAC => ear.hear(&bit.bytes),
                        _ => continue,
                    };
                    let mut muted = false;
                    shared.face(&id, |f| {
                        let before = f.speaks();
                        f.hear(&sound);
                        muted = f.muted;
                        if !before && f.speaks() {
                            (shared.wake)();
                        }
                    });
                    if !muted {
                        speakers.put(&id, &sound);
                    }
                }
            }
            Some(&(PICTURE | KEY)) => {
                let mut ask = false;
                for out in ear.pictures.take(&piece) {
                    match out {
                        Out::Whole(bit) if bit.codec == H264 => match ear.see(&bit) {
                            Ok(Some(picture)) => {
                                shared.face(&id, |f| f.see(picture));
                                (shared.wake)();
                            }
                            Ok(None) => {}
                            Err(()) => ask = true,
                        },
                        Out::Ask => ask = true,
                        _ => {}
                    }
                }
                if ask && ear.asked.is_none_or(|a| a.elapsed() > Duration::from_millis(700)) {
                    ear.asked = Some(Instant::now());
                    if let Some(room) = shared.room.upgrade() {
                        lock(&room).send_media_to(&id, &[ASK]);
                    }
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::together::Together;

    #[test]
    fn pictures_keep_their_shape() {
        assert_eq!(size_for(960, 540), (640, 360));
        assert_eq!(size_for(640, 480), (480, 360));
        assert_eq!(size_for(320, 240), (320, 240));
        assert_eq!(size_for(361, 961), (136, 360));
    }

    #[test]
    fn a_phone_held_upright_is_seen_upright() {
        // Red on the left, and blue on the right.
        let bytes: Vec<u8> = (0..32 * 16).flat_map(|i| if i % 32 < 16 { [200, 0, 0, 255] } else { [0, 0, 200, 255] }).collect();
        let frame = Frame::of_picture(&bytes, 32, 16).unwrap();
        let of = |turn| picture_of(&frame, &mut Scaler::new(), turn).unwrap();
        let red = |c: Color32| c.r() > c.b();
        assert!(red(of(0)[(2, 2)]) && red(of(2)[(30, 2)]) && of(1).resolution() == [16, 32]);
        assert!(red(of(1)[(8, 2)]) && !red(of(1)[(8, 30)]), "a quarter clockwise, the left side is on top");
        assert!(!red(of(3)[(8, 2)]) && red(of(3)[(8, 30)]));
    }

    /// Two rooms on this computer, over real sockets, with a made-up camera and voice. The speakers stay silent.
    #[test]
    fn friends_see_and_hear_each_other() {
        let a = Together::with("Ann", None, Vec::new(), true, || {});
        let b = Together::with("Bob", Some(a.secret()), Vec::new(), true, || {});
        let (mut ann, mut bob) = (a.call(|| {}), b.call(|| {}));
        let (ann_id, bob_id) = (a.room().me.clone(), b.room().me.clone());
        bob.mute(&ann_id, true);
        ann.set_cam(true, true);
        ann.set_mic(true, true);
        let since = Instant::now();
        let wait = |what: &str, done: &dyn Fn() -> bool| {
            while !done() {
                assert!(since.elapsed() < Duration::from_secs(25), "{what}");
                std::thread::sleep(Duration::from_millis(10));
            }
            println!("{what}: {:.2} s", since.elapsed().as_secs_f32());
        };
        wait("met", &|| !a.room().is_alone() && !b.room().is_alone());
        wait("a picture came", &|| bob.face(&ann_id).picture.is_some());
        let picture = bob.face(&ann_id).picture.unwrap().1;
        assert_eq!(picture.resolution(), [480, 270]);
        let far = |a: Color32, b: Color32| a.r().abs_diff(b.r()).max(a.g().abs_diff(b.g())).max(a.b().abs_diff(b.b()));
        assert!(far(picture[(10, 10)], drawn(0, 2)[(10, 10)]) < 16, "{:?}", picture[(10, 10)]);
        wait("a voice came", &|| lock(&bob.shared.faces).get(&ann_id).is_some_and(|f| f.spoke.is_some()));
        assert!(!bob.face(&ann_id).speaks(), "it is muted here");
        let number = |bob: &Call| bob.face(&ann_id).picture.map_or(0, |p| p.0);
        let (from, at) = (number(&bob), Instant::now());
        std::thread::sleep(Duration::from_secs(2));
        println!("{:.1} pictures a second", (number(&bob) - from) as f32 / at.elapsed().as_secs_f32());
        assert!(number(&bob) - from >= 24);
        assert!(a.room().people()[1].here.call == Some(Talk { mic: false, cam: false, see: true }));

        // Who hides the cameras is sent none.
        bob.set_sees(false);
        wait("hidden", &|| a.room().watchers().is_empty());
        std::thread::sleep(Duration::from_millis(300));
        let from = number(&bob);
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(number(&bob), from);
        bob.set_sees(true);
        wait("seen again", &|| number(&bob) > from);
        ann.set_cam(false, true);
        wait("told", &|| b.room().people().iter().any(|p| p.id == ann_id && p.here.call.is_some_and(|c| !c.cam && c.mic)));
        assert!(ann.face(&bob_id).picture.is_none());
        drop(ann);
        wait("gone", &|| b.room().people().iter().any(|p| p.id == ann_id && p.here.call.is_none()));
    }
}
