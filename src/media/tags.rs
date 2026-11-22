//! Title, artist and album of a file, and its picture: the cover of a song or a frame of a film.
//! Windows is asked first, for what it knows already, which keeps the pictures it shows in Explorer.
//! The rest is read from the file through FFmpeg. All on a thread of its own, since this can be slow.

use super::{links, sites};
use super::ffmpeg::{self, Decoder, Frame, Got, How, Input, Scaler};
use eframe::egui::{Color32, ColorImage};
use std::collections::HashSet;
use std::ffi::c_void;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, Sender, channel};
use windows::Win32::Foundation::{PROPERTYKEY, SIZE};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits, GetObjectW, HBITMAP, HGDIOBJ,
    ReleaseDC,
};
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToStringAlloc};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree};
use windows::Win32::UI::Shell::PropertiesSystem::{GPS_DEFAULT, IPropertyStore, SHGetPropertyStoreFromParsingName};
use windows::Win32::UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK, SIIGBF_INCACHEONLY, SIIGBF_THUMBNAILONLY};
use windows::core::{GUID, HSTRING};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tags {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
}

const SUMMARY: GUID = GUID::from_u128(0xf29f85e0_4ff9_1068_ab91_08002b27b3d9);
const MUSIC: GUID = GUID::from_u128(0x56a3372e_ce9c_11d2_9f0e_006097c686f6);
const TITLE: PROPERTYKEY = PROPERTYKEY { fmtid: SUMMARY, pid: 2 };
const ARTIST: PROPERTYKEY = PROPERTYKEY { fmtid: MUSIC, pid: 2 };
const ALBUM: PROPERTYKEY = PROPERTYKEY { fmtid: MUSIC, pid: 4 };

/// The shell reads only back slashes.
fn windows_path(path: &str) -> String {
    path.replace('/', "\\")
}

pub fn tags(path: &str) -> Tags {
    let Ok(store) = (unsafe { SHGetPropertyStoreFromParsingName::<_, _, IPropertyStore>(&HSTRING::from(windows_path(path)), None, GPS_DEFAULT) })
    else {
        return Tags::default();
    };
    let get = |key: &PROPERTYKEY| unsafe {
        let mut value = store.GetValue(key).ok()?;
        let text = PropVariantToStringAlloc(&value).ok();
        let _ = PropVariantClear(&mut value);
        let text = text?;
        let s = text.to_string().ok();
        CoTaskMemFree(Some(text.0 as *const c_void));
        s.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
    };
    Tags { title: get(&TITLE), artist: get(&ARTIST), album: get(&ALBUM) }
}

/// The picture Explorer would show for the file, if it has one of its own, at least `side` wide.
/// With `stored` only when it was made before: making one can take Windows seconds.
fn picture(path: &str, side: i32, stored: bool) -> Option<ColorImage> {
    unsafe {
        let factory: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(windows_path(path)), None).ok()?;
        let bitmap = factory
            .GetImage(SIZE { cx: side, cy: side }, SIIGBF_THUMBNAILONLY | if stored { SIIGBF_INCACHEONLY } else { SIIGBF_BIGGERSIZEOK })
            .ok()?;
        let image = pixels(bitmap);
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
        image
    }
}

/// What is in a bitmap of Windows. It still belongs to the caller.
pub fn pixels(bitmap: HBITMAP) -> Option<ColorImage> {
    unsafe {
        let mut info = BITMAP::default();
        let got = GetObjectW(HGDIOBJ(bitmap.0), size_of::<BITMAP>() as i32, Some((&raw mut info).cast()));
        let (w, h) = (info.bmWidth, info.bmHeight.abs());
        if got == 0 || w <= 0 || h <= 0 {
            return None;
        }
        let mut header = BITMAPINFO::default();
        header.bmiHeader = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        };
        let mut bgra = vec![0u8; (w * h * 4) as usize];
        let dc = GetDC(None);
        let lines = GetDIBits(dc, bitmap, 0, h as u32, Some(bgra.as_mut_ptr().cast()), &mut header, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        (lines == h).then(|| {
            // Thumbnails often leave alpha at zero for an opaque picture.
            let opaque = bgra.chunks_exact(4).all(|p| p[3] == 0);
            let rgba: Vec<u8> = bgra.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], if opaque { 255 } else { p[3] }]).collect();
            ColorImage::from_rgba_premultiplied([w as usize, h as usize], &rgba)
        })
    }
}

// --- From the file itself ---

fn tags_inside(input: &Input) -> Tags {
    // Some kinds keep them with the sound and not with the file.
    let sound = input.best(ffmpeg::AVMEDIA_TYPE_AUDIO);
    let get = |key| input.note(None, key).or_else(|| input.note(Some(sound?), key));
    Tags { title: get(c"title"), artist: get(c"artist"), album: get(c"album") }
}

/// The cover, or a picture from a little into the film.
fn picture_inside(input: &mut Input, side: u32) -> Option<ColorImage> {
    if let Some((parameters, packet)) = input.cover() {
        let mut decoder = Decoder::open(&parameters, How::One).ok()?;
        let mut frame = Frame::new();
        decoder.send(Some(&packet)).ok()?;
        let _ = decoder.send(None);
        return matches!(decoder.receive(&mut frame), Got::Frame).then(|| small(&frame, side, 1.0, 0))?;
    }
    let stream = input.best(ffmpeg::AVMEDIA_TYPE_VIDEO)?;
    let parameters = input.parameters(stream)?;
    let mut decoder = Decoder::open(&parameters, How::Cores).ok()?;
    input.only(|i| i == stream);
    // Not the very start, which is often black.
    let at = input.duration().map_or(0.0, |d| (d * 0.1).min(120.0));
    let start = input.start();
    if at > 1.0 && !input.seek(at + start) {
        input.seek(start);
    }
    let shape = input.streams()[stream].sample_aspect_ratio;
    let pixel = if shape.num > 0 && shape.den > 0 { ffmpeg::seconds(shape) } else { 1.0 };
    let mut frame = Frame::new();
    for _ in 0..2000 {
        let packet = input.read().ok();
        if packet.as_ref().is_some_and(|p| p.get().stream_index as usize != stream) {
            continue;
        }
        let _ = decoder.send(packet.as_ref());
        match decoder.receive(&mut frame) {
            Got::Frame => return small(&frame, side, pixel, parameters.angle()),
            _ if packet.is_none() => return None,
            _ => {}
        }
    }
    None
}

/// A picture no larger than `side`, upright.
pub fn small(frame: &Frame, side: u32, pixel: f64, angle: u32) -> Option<ColorImage> {
    let (w, h) = (frame.get().width as f64 * pixel, frame.get().height as f64);
    let scale = (side as f64 / w.max(h).max(1.0)).min(1.0);
    let [w, h] = [w, h].map(|n| ((n * scale).round() as u32).max(1));
    let frame = Scaler::new().rgba(frame, w, h)?;
    let mut room = Vec::new();
    let (bytes, pitch) = frame.plane(0, w as usize * 4, h as usize, &mut room)?;
    let (w, h) = (w as usize, h as usize);
    let pixel = |x: usize, y: usize| {
        let at = y * pitch + x * 4;
        Color32::from_rgba_unmultiplied(bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3])
    };
    let (size, from): ([usize; 2], &dyn Fn(usize, usize) -> Color32) = match angle {
        90 => ([h, w], &|x, y| pixel(y, h - 1 - x)),
        180 => ([w, h], &|x, y| pixel(w - 1 - x, h - 1 - y)),
        270 => ([h, w], &|x, y| pixel(w - 1 - y, x)),
        _ => ([w, h], &pixel),
    };
    Some(ColorImage::new(size, (0..size[1]).flat_map(|y| (0..size[0]).map(move |x| (x, y))).map(|(x, y)| from(x, y)).collect()))
}

/// What the reading thread found for one file.
pub struct Looked {
    pub path: String,
    /// A second look, for the large picture. It has no tags.
    pub large: bool,
    pub tags: Tags,
    pub picture: Option<ColorImage>,
}

/// The picture of a file that is played, read again for those outside the window.
pub fn cover(path: &str) -> Option<ColorImage> {
    let file = links::local(path)?.to_string_lossy().into_owned();
    picture(&file, SMALL, true)
        .or_else(|| picture_inside(&mut Input::open(&file, &Arc::new(AtomicBool::new(false))).ok()?, SMALL as u32))
        .or_else(|| picture(&file, SMALL, false))
}

/// The picture in the bytes of an image file.
pub fn picture_in(bytes: Vec<u8>, side: u32) -> Option<ColorImage> {
    picture_inside(&mut Input::arriving(Box::new(std::io::Cursor::new(bytes)), "picture", &Arc::new(AtomicBool::new(false))).ok()?, side)
}

/// How large the pictures are: in lists, and of the one file that is shown large.
const SMALL: i32 = 320;
const LARGE: i32 = 800;

/// Reads tags and pictures on its own thread, each file once.
pub struct Looker {
    ask: Sender<(String, bool)>,
    answers: Receiver<Looked>,
    asked: HashSet<(String, bool)>,
}

impl Looker {
    pub fn new(wake: eframe::egui::Context) -> Self {
        let (ask, questions) = channel::<(String, bool)>();
        let (tell, answers) = channel();
        std::thread::spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            }
            crate::files::lower_priority();
            while let Ok((path, large)) = questions.recv() {
                // Links have a picture once all of them is here, and some sites show one before.
                let Some(file) = links::local(&path).map(|f| f.to_string_lossy().into_owned()) else {
                    if let Some(address) = sites::poster(&path) {
                        let (tell, wake) = (tell.clone(), wake.clone());
                        std::thread::spawn(move || {
                            let picture = sites::picture(&address).and_then(|b| picture_in(b, SMALL as u32));
                            let _ = tell.send(Looked { path, tags: Tags::default(), picture, large });
                            wake.request_repaint();
                        });
                    }
                    continue;
                };
                let side = if large { LARGE } else { SMALL };
                let mut looked = Looked { tags: Tags::default(), picture: picture(&file, side, true), large, path };
                if !large {
                    looked.tags = tags(&file);
                }
                let no_tags = !large && looked.tags == Tags::default();
                if (no_tags || looked.picture.is_none())
                    && let Ok(mut input) = Input::open(&file, &Arc::new(AtomicBool::new(false)))
                {
                    if no_tags {
                        looked.tags = tags_inside(&input);
                    }
                    if looked.picture.is_none() {
                        looked.picture = picture_inside(&mut input, side as u32);
                    }
                }
                if looked.picture.is_none() {
                    // Such as the cover that lies beside a song.
                    looked.picture = picture(&file, side, false);
                }
                if tell.send(looked).is_err() {
                    break;
                }
                wake.request_repaint();
            }
        });
        Self { ask, answers, asked: HashSet::new() }
    }

    pub fn ask(&mut self, path: &str, large: bool) {
        if self.asked.insert((path.to_owned(), large)) {
            let _ = self.ask.send((path.to_owned(), large));
        }
    }

    /// Lets a picture be asked for again, once it is no longer kept.
    pub fn forget(&mut self, path: &str, large: bool) {
        self.asked.remove(&(path.to_owned(), large));
    }

    pub fn answers(&self) -> Vec<Looked> {
        self.answers.try_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The same as the player asks for it, with Windows first: what it finds and how long it takes.
    #[test]
    #[ignore]
    fn looks_as_the_player_does() {
        let mut looker = Looker::new(Default::default());
        for file in std::fs::read_dir(std::env::var("TOOLBOX_MEDIA").unwrap()).unwrap().flatten() {
            let path = file.path().to_string_lossy().into_owned();
            if super::super::library::is_media(&path) {
                let begun = std::time::Instant::now();
                looker.ask(&path, false);
                let looked = looker.answers.recv().unwrap();
                let size = looked.picture.as_ref().map(ColorImage::resolution);
                println!("{:<26} {size:?} {:?} {:?}", file.file_name().to_string_lossy(), looked.tags.title, begun.elapsed());
            }
        }
    }

    /// `TOOLBOX_MEDIA=folder cargo test pictures_from_inside -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn pictures_from_inside() {
        let mut none = Vec::new();
        for file in std::fs::read_dir(std::env::var("TOOLBOX_MEDIA").unwrap()).unwrap().flatten() {
            let path = file.path().to_string_lossy().into_owned();
            if super::super::library::is_media(&path) && !path.contains("sound_only") {
                let mut input = Input::open(&path, &Arc::new(AtomicBool::new(false))).unwrap();
                let (tags, picture) = (tags_inside(&input), picture_inside(&mut input, 320));
                println!("{:<34} {:?} {tags:?}", file.file_name().to_string_lossy(), picture.as_ref().map(ColorImage::resolution));
                if picture.is_none() && !super::super::library::is_audio(&path) {
                    none.push(path);
                }
            }
        }
        assert!(none.is_empty(), "{none:?}");
    }

    /// `TOOLBOX_SONG=file.mp3 cargo test reads_tags -- --ignored`, for a song with tags.
    #[test]
    #[ignore]
    fn reads_tags_and_pictures() {
        let song = std::env::var("TOOLBOX_SONG").unwrap();
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let found = tags(&song);
        println!("{found:?}");
        assert!(found.title.is_some());
        if let Ok(video) = std::env::var("TOOLBOX_VIDEO") {
            assert!(picture(&video, 320, false).is_some());
        }
    }
}
