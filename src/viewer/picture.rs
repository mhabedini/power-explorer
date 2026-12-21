//! Reads pictures of all kinds. What Windows has always known goes through its codecs, as they also know the
//! colours and the pages of a file, and what it lacks through FFmpeg. If one of the two fails, the other is
//! tried. Only the process of `worker` calls this.

use super::kind::Kind;
use super::shot::{self, Shot};
use super::{Result, Trouble};
use crate::media::ffmpeg::{self, AVMEDIA_TYPE_VIDEO, Body, Decoder, Frame, Got, How, Input, Scaler};
use serde::{Deserialize, Serialize};
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::sync::Arc;
use windows::Win32::Foundation::{WINCODEC_ERR_COMPONENTINITIALIZEFAILURE, WINCODEC_ERR_COMPONENTNOTFOUND};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::{GUID, Interface};

/// A file larger than this is not read.
pub const MOST_BYTES: u64 = 1 << 30;
/// Nor is a picture of more points, whatever its file says.
const MOST_POINTS: u64 = 600_000_000;
/// Of a larger one a smaller copy is shown.
pub const MOST_SHOWN: u64 = 64 << 20;
/// The longest side of a drawing, which can be drawn in any size.
const MOST_SIDE: u32 = 8192;

/// What is known of a picture beside its points.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Head {
    pub kind: Kind,
    /// Of what comes with it, upright.
    pub size: [u32; 2],
    /// Of the picture in the file, upright.
    pub full: [u32; 2],
    pub page: u32,
    pub pages: u32,
    /// There are more pictures, one after the other.
    pub moves: bool,
    /// Nothing shines through.
    pub opaque: bool,
    /// The end of it is missing.
    pub cut: bool,
    /// It is the JPG that the camera made, and not what its sensor saw.
    pub of_camera: bool,
    pub shot: Shot,
}

pub struct Picture {
    pub head: Head,
    /// Red, green, blue and alpha of each point, the first three already lessened by the last.
    pub pixels: Vec<u8>,
}

/// Before colours, size and direction are put right.
struct Rough {
    pixels: Vec<u8>,
    size: [u32; 2],
    full: [u32; 2],
    page: u32,
    pages: u32,
    moves: bool,
    opaque: bool,
    cut: bool,
    /// The way the camera was held, when whoever read it did not turn it.
    held: Option<u16>,
}

/// Reads a picture so that its longest side has about `most` points, or all of them when that is 0. Without a
/// `page` it is the best one: the largest of an icon, and the first of all others.
pub fn read(bytes: &Arc<Vec<u8>>, name: &str, page: Option<u32>, most: u32) -> Result<Picture> {
    if bytes.is_empty() {
        return Err(Trouble::Empty);
    }
    let kind = Kind::of(bytes, name).ok_or(if super::is_picture(name) { Trouble::Damaged } else { Trouble::Unknown })?;
    let shot = Shot::read(bytes, kind);
    let mut of_camera = false;
    let rough = match kind {
        Kind::Svg => drawing(bytes, most),
        Kind::Pdf => {
            let (pixels, size, full, page, pages) = super::pdf::picture(bytes, page, most)?;
            Ok(Rough { pixels, size, full, page, pages, moves: false, opaque: true, cut: false, held: Some(1) })
        }
        Kind::Targa => targa(bytes).and_then(|r| shrink(r, most)),
        Kind::Raw => {
            let inside = shot::jpg_inside(bytes);
            // The full one is as good as what the codec makes, and there at once.
            const GOOD: u32 = 1600;
            let from_jpg = |jpg: &[u8]| {
                let held = Shot::read(jpg, Kind::Jpeg).held;
                through_windows(jpg, Kind::Jpeg, None, most).map(|r| Rough { held: (held > 0).then_some(held), ..r })
            };
            match inside {
                Some((jpg, size)) if size[0].max(size[1]) >= GOOD => {
                    of_camera = true;
                    from_jpg(jpg)
                }
                _ => through_windows(bytes, kind, None, most).or_else(|why| {
                    of_camera = true;
                    inside.map_or(Err(why.clone()), |i| from_jpg(i.0).map_err(|_| why))
                }),
            }
        }
        Kind::Heif | Kind::JpegXr => through_windows(bytes, kind, page, most),
        Kind::Jpeg | Kind::Png | Kind::Bmp | Kind::Tiff | Kind::Icon => through_windows(bytes, kind, page, most).or_else(|why| match through_ffmpeg(bytes, kind, most) {
            // Windows reads all whole ones of these, but not every way to pack a TIFF.
            Ok(r) => Ok(Rough { cut: matches!(kind, Kind::Jpeg | Kind::Png | Kind::Bmp), ..r }),
            Err(_) => Err(why),
        }),
        _ => through_ffmpeg(bytes, kind, most).or_else(|why| through_windows(bytes, kind, page, most).map_err(|_| why)),
    }?;
    // These are turned by whoever reads them, as their files say it in another way too.
    let turned = matches!(kind, Kind::Heif | Kind::Avif | Kind::JpegXl | Kind::Jpeg2000 | Kind::JpegXr | Kind::Svg);
    let held = rough.held.unwrap_or(if turned { 1 } else { shot.held });
    let moves = rough.moves || kind == Kind::Png && is_moving_png(bytes);
    let (pixels, size) = upright(rough.pixels, rough.size, held);
    let full = if held >= 5 { [rough.full[1], rough.full[0]] } else { rough.full };
    let head = Head { kind, size, full, page: rough.page, pages: rough.pages, moves, opaque: rough.opaque, cut: rough.cut, of_camera, shot };
    Ok(Picture { head, pixels })
}

/// The size of the copy that is shown.
fn fit(full: [u32; 2], most: u32) -> [u32; 2] {
    let [w, h] = full.map(|n| f64::from(n.max(1)));
    let side = if most == 0 { 1.0 } else { f64::from(most) / w.max(h) };
    let scale = side.min((MOST_SHOWN as f64 / (w * h)).sqrt()).min(1.0);
    [w, h].map(|n| ((n * scale).round() as u32).max(1))
}

fn check(size: [u32; 2]) -> Result<()> {
    match u64::from(size[0]) * u64::from(size[1]) {
        0 => Err(Trouble::Damaged),
        n if n > MOST_POINTS => Err(Trouble::TooLarge),
        _ => Ok(()),
    }
}

/// Turns it by what the camera said, 1 to 8.
fn upright(pixels: Vec<u8>, [w, h]: [u32; 2], held: u16) -> (Vec<u8>, [u32; 2]) {
    let (w, h) = (w as usize, h as usize);
    let size = if held >= 5 { [h, w] } else { [w, h] };
    // Where the first point comes from, and how far apart those of a row and of a column are.
    let (first, along, down): (usize, isize, isize) = match held {
        2 => (w - 1, -1, w as isize),
        3 => (w * h - 1, -1, -(w as isize)),
        4 => (w * (h - 1), 1, -(w as isize)),
        5 => (0, w as isize, 1),
        6 => (w * (h - 1), -(w as isize), 1),
        7 => (w * h - 1, -(w as isize), -1),
        8 => (w - 1, w as isize, -1),
        _ => return (pixels, [w as u32, h as u32]),
    };
    let from: &[[u8; 4]] = bytemuck::cast_slice(&pixels);
    let mut to = vec![[0u8; 4]; from.len()];
    // In strips, or a large picture would be fetched from memory point by point.
    const STRIP: usize = 64;
    for top in (0..size[1]).step_by(STRIP) {
        for left in (0..size[0]).step_by(STRIP) {
            for y in top..(top + STRIP).min(size[1]) {
                let row = first as isize + y as isize * down;
                for x in left..(left + STRIP).min(size[0]) {
                    to[y * size[0] + x] = from[(row + x as isize * along) as usize];
                }
            }
        }
    }
    (bytemuck::cast_slice(&to).to_vec(), size.map(|n| n as u32))
}

// --- Through Windows ---

fn factory() -> windows::core::Result<IWICImagingFactory> {
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
}

fn through_windows(bytes: &[u8], kind: Kind, page: Option<u32>, most: u32) -> Result<Rough> {
    with_windows(bytes, page, most).map_err(|e| match e {
        Failed::Ours(t) => t,
        Failed::Windows(e) if e.code() == WINCODEC_ERR_COMPONENTNOTFOUND || e.code() == WINCODEC_ERR_COMPONENTINITIALIZEFAILURE || is_no_decoder(e.code().0) => Trouble::NoCodec(kind),
        Failed::Windows(_) => Trouble::Damaged,
    })
}

/// "No suitable transform was found to encode or decode the content": the codec of the film inside is missing.
fn is_no_decoder(code: i32) -> bool {
    code as u32 == 0xC00D_5212
}

enum Failed {
    Ours(Trouble),
    Windows(windows::core::Error),
}

impl From<windows::core::Error> for Failed {
    fn from(e: windows::core::Error) -> Self {
        Self::Windows(e)
    }
}

impl From<Trouble> for Failed {
    fn from(t: Trouble) -> Self {
        Self::Ours(t)
    }
}

fn with_windows(bytes: &[u8], page: Option<u32>, most: u32) -> std::result::Result<Rough, Failed> {
    unsafe {
        let factory = factory()?;
        let stream = factory.CreateStream()?;
        stream.InitializeFromMemory(bytes)?;
        let decoder = factory.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
        let pages = decoder.GetFrameCount()?.max(1);
        let is_icon = decoder.GetContainerFormat()? == GUID_ContainerFormatIco;
        let size_of = |frame: &IWICBitmapFrameDecode| {
            let mut size = [0; 2];
            let [w, h] = &mut size;
            frame.GetSize(w, h).map(|()| size)
        };
        let best = || {
            let area = |n: &u32| decoder.GetFrame(*n).and_then(|f| size_of(&f)).map_or(0, |s| u64::from(s[0]) * u64::from(s[1]));
            // Of those of one size the first has the most colours.
            if is_icon { (0..pages.min(64)).rev().max_by_key(area).unwrap_or(0) } else { 0 }
        };
        let page = page.unwrap_or_else(best).min(pages - 1);
        let frame = decoder.GetFrame(page)?;
        let full = size_of(&frame)?;
        check(full)?;
        let size = fit(full, most);
        let (pixels, opaque) = finished(&factory, &frame.cast()?, colours(&factory, &frame), size)?;
        Ok(Rough { pixels, size, full, page, pages, moves: false, opaque, cut: false, held: None })
    }
}

/// What the numbers in it mean, unless that is what every screen takes them for.
unsafe fn colours(factory: &IWICImagingFactory, frame: &IWICBitmapFrameDecode) -> Option<IWICColorContext> {
    unsafe {
        let mut count = 0;
        frame.GetColorContexts(&mut [], &mut count).ok()?;
        let mut all: Vec<Option<IWICColorContext>> = (0..count.min(8)).map(|_| factory.CreateColorContext().ok()).collect();
        if all.is_empty() || all.iter().any(Option::is_none) {
            return None;
        }
        frame.GetColorContexts(&mut all, &mut count).ok()?;
        all.into_iter().flatten().find(|c| {
            // Adobe RGB, as cameras say it.
            const ADOBE: u32 = 2;
            let Ok(kind) = c.GetType() else { return false };
            kind == WICColorContextProfile && profile_of(c).is_some_and(|p| matters(&p)) || kind == WICColorContextExifColorSpace && c.GetExifColorSpace() == Ok(ADOBE)
        })
    }
}

unsafe fn profile_of(context: &IWICColorContext) -> Option<Vec<u8>> {
    unsafe {
        let mut long = 0;
        let _ = context.GetProfileBytes(&mut [], &mut long);
        let mut profile = vec![0; long.min(16 << 20) as usize];
        context.GetProfileBytes(&mut profile, &mut long).ok()?;
        Some(profile)
    }
}

/// Whether a colour profile is of colours, and of others than the usual ones.
fn matters(profile: &[u8]) -> bool {
    let has = |what: &[u8]| memchr::memmem::find(profile, what).is_some();
    matches!(profile.get(16..20), Some(b"RGB " | b"CMYK")) && !has(b"sRGB") && !has(b"s\0R\0G\0B")
}

/// Puts the colours and the size right. The points, and whether nothing shines through.
unsafe fn finished(factory: &IWICImagingFactory, from: &IWICBitmapSource, colours: Option<IWICColorContext>, [w, h]: [u32; 2]) -> windows::core::Result<(Vec<u8>, bool)> {
    unsafe {
        let converted = |from: &IWICBitmapSource, to: &GUID| {
            let plain = factory.CreateFormatConverter()?;
            plain.Initialize(from, to, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
            plain.cast::<IWICBitmapSource>()
        };
        let scaled = |from: &IWICBitmapSource| {
            let (mut fw, mut fh) = (0, 0);
            from.GetSize(&mut fw, &mut fh)?;
            if (fw, fh) == (w, h) {
                return Ok(from.clone());
            }
            let small = factory.CreateBitmapScaler()?;
            small.Initialize(from, w, h, WICBitmapInterpolationModeFant)?;
            small.cast::<IWICBitmapSource>()
        };
        let recoloured = |from: &IWICBitmapSource| -> windows::core::Result<IWICBitmapSource> {
            let Some(colours) = &colours else { return converted(from, &GUID_WICPixelFormat32bppBGRA) };
            let usual = factory.CreateColorContext()?;
            const SRGB: u32 = 1;
            usual.InitializeFromExifColorSpace(SRGB)?;
            let ink = profile_of(colours).is_some_and(|p| p.get(16..20) == Some(b"CMYK"));
            let from = if ink { from.clone() } else { converted(from, &GUID_WICPixelFormat32bppBGRA)? };
            let way = factory.CreateColorTransformer()?;
            way.Initialize(&from, colours, &usual, &GUID_WICPixelFormat32bppBGRA)?;
            way.cast()
        };
        let format = from.GetPixelFormat()?;
        let opaque = [GUID_WICPixelFormat24bppBGR, GUID_WICPixelFormat24bppRGB, GUID_WICPixelFormat32bppBGR, GUID_WICPixelFormat8bppGray, GUID_WICPixelFormat32bppCMYK].contains(&format);
        let mut pixels = vec![0; w as usize * h as usize * 4];
        let whole = |source: &IWICBitmapSource, pixels: &mut [u8]| source.CopyPixels(std::ptr::null(), w * 4, pixels);
        if opaque {
            // The codec makes it smaller while it reads, which is much faster.
            let small = scaled(from)?;
            let done = recoloured(&small).and_then(|s| whole(&s, &mut pixels));
            if done.is_err() {
                // A profile that Windows cannot use.
                whole(&converted(&small, &GUID_WICPixelFormat32bppBGRA)?, &mut pixels)?;
            }
        } else {
            // Points that shine through count less where several become one.
            let done = recoloured(from).and_then(|s| whole(&scaled(&converted(&s, &GUID_WICPixelFormat32bppPBGRA)?)?, &mut pixels));
            if done.is_err() {
                whole(&scaled(&converted(from, &GUID_WICPixelFormat32bppPBGRA)?)?, &mut pixels)?;
            }
        }
        let mut solid = true;
        for p in pixels.chunks_exact_mut(4) {
            p.swap(0, 2);
            solid &= p[3] == 255;
        }
        // Some programs leave the last of the four empty and mean nothing by it.
        if !solid && !opaque && pixels.chunks_exact(4).all(|p| p[3] == 0) && format == GUID_WICPixelFormat32bppBGRA {
            whole(&scaled(&converted(from, &GUID_WICPixelFormat32bppBGR)?)?, &mut pixels)?;
            pixels.chunks_exact_mut(4).for_each(|p| (p[0], p[2], p[3]) = (p[2], p[0], 255));
            solid = true;
        }
        Ok((pixels, solid || opaque))
    }
}

/// The same for points that come from elsewhere, four bytes each.
fn finished_from(rgba: &[u8], size: [u32; 2], profile: Option<&[u8]>, to: [u32; 2]) -> Result<(Vec<u8>, bool)> {
    let work = || unsafe {
        let factory = factory()?;
        let bitmap = factory.CreateBitmapFromMemory(size[0], size[1], &GUID_WICPixelFormat32bppRGBA, size[0] * 4, rgba)?;
        let colours = profile.filter(|p| matters(p)).and_then(|p| {
            let context = factory.CreateColorContext().ok()?;
            context.InitializeFromMemory(p).ok().map(|()| context)
        });
        finished(&factory, &bitmap.cast()?, colours, to)
    };
    work().map_err(|_: windows::core::Error| Trouble::Damaged)
}

fn shrink(from: Rough, most: u32) -> Result<Rough> {
    let size = fit(from.full, most);
    let (pixels, opaque) = finished_from(&from.pixels, from.size, None, size)?;
    Ok(Rough { pixels, size, opaque, ..from })
}

// --- Through FFmpeg ---

/// The file in memory, for FFmpeg to read more than once.
struct Shared(Arc<Vec<u8>>);

impl AsRef<[u8]> for Shared {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

impl Body for Cursor<Shared> {
    fn read(&mut self, to: &mut [u8]) -> std::io::Result<usize> {
        Read::read(self, to)
    }

    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        Seek::seek(self, to)
    }

    fn size(&self) -> Option<u64> {
        Some(self.get_ref().0.len() as u64)
    }
}

/// FFmpeg guesses what a file is, sometimes wrongly. Where that is known, it is told.
fn open(bytes: &Arc<Vec<u8>>, kind: Kind) -> Result<Input> {
    let known = match kind {
        Kind::Photoshop => Some(c"psd_pipe"),
        Kind::Dds => Some(c"dds_pipe"),
        Kind::Exr => Some(c"exr_pipe"),
        Kind::Hdr => Some(c"hdr_pipe"),
        Kind::Qoi => Some(c"qoi_pipe"),
        Kind::Pcx => Some(c"pcx_pipe"),
        Kind::Pfm => Some(c"pfm_pipe"),
        Kind::Gif => Some(c"gif"),
        Kind::Pnm => match bytes.get(1) {
            Some(b'1' | b'4') => Some(c"pbm_pipe"),
            Some(b'2' | b'5') => Some(c"pgm_pipe"),
            Some(b'3' | b'6') => Some(c"ppm_pipe"),
            _ => Some(c"pam_pipe"),
        },
        _ => None,
    };
    Input::known(Box::new(Cursor::new(Shared(bytes.clone()))), known).map_err(|_| Trouble::Damaged)
}

/// One picture after the other.
struct Frames {
    input: Input,
    decoder: Decoder,
    stream: usize,
    angle: u32,
    /// Seconds of one count.
    base: f64,
    ended: bool,
}

impl Frames {
    fn open(bytes: &Arc<Vec<u8>>, kind: Kind) -> Result<Self> {
        let input = open(bytes, kind)?;
        let stream = input.best(AVMEDIA_TYPE_VIDEO).ok_or(Trouble::Damaged)?;
        Self::with(input, stream)
    }

    fn with(mut input: Input, stream: usize) -> Result<Self> {
        let parameters = input.parameters(stream).ok_or(Trouble::Damaged)?;
        check([parameters.get().width, parameters.get().height].map(|n| n.max(1) as u32))?;
        let decoder = Decoder::open(&parameters, How::Cores).map_err(|_| Trouble::Damaged)?;
        input.only(|i| i == stream);
        Ok(Self { input, decoder, stream, angle: parameters.angle(), base: ffmpeg::seconds(parameters.base), ended: false })
    }

    fn next(&mut self) -> Option<Frame> {
        const WRONG: usize = 50;
        let mut frame = Frame::new();
        let mut wrong = 0;
        loop {
            match self.decoder.receive(&mut frame) {
                Got::Frame => return Some(frame),
                Got::End => return None,
                Got::Failed if wrong > WRONG => return None,
                Got::Failed => wrong += 1,
                Got::More => {}
            }
            if self.ended {
                return None;
            }
            let sent = match self.input.read() {
                Ok(packet) if packet.get().stream_index as usize != self.stream => continue,
                Ok(packet) => self.decoder.send(Some(&packet)),
                Err(_) => {
                    self.ended = true;
                    self.decoder.send(None)
                }
            };
            if sent.is_err() {
                wrong += 1;
                if wrong > WRONG {
                    return None;
                }
            }
        }
    }

    /// How long a picture stays, in seconds.
    fn wait(&self, frame: &Frame) -> f32 {
        let wait = (frame.get().duration as f64 * self.base) as f32;
        // Many files ask for no time at all, and mean a tenth of a second, as browsers have it.
        if wait.is_finite() && wait > 0.011 { wait.min(60.0) } else { 0.1 }
    }
}

fn size_of(frame: &Frame) -> [u32; 2] {
    [frame.get().width, frame.get().height].map(|n| n.max(0) as u32)
}

fn bytes_of(frame: &Frame, [w, h]: [u32; 2]) -> Option<Vec<u8>> {
    let mut room = Vec::new();
    let (bytes, pitch) = frame.plane(0, w as usize * 4, h as usize, &mut room)?;
    Some(bytes.chunks(pitch).flat_map(|row| &row[..w as usize * 4]).copied().collect())
}

fn through_ffmpeg(bytes: &Arc<Vec<u8>>, kind: Kind, most: u32) -> Result<Rough> {
    let mut frames = Frames::open(bytes, kind)?;
    let frame = frames.next().ok_or(Trouble::Damaged)?;
    let full = size_of(&frame);
    check(full)?;
    let size = fit(full, most);
    let veil = if kind == Kind::Avif { veil(bytes, frames.stream, full) } else { None };
    let (pixels, opaque) = pixels(&frame, kind, size, veil)?;
    let held = match frames.angle {
        90 => Some(6),
        180 => Some(3),
        270 => Some(8),
        _ => None,
    };
    let moves = matches!(kind, Kind::Gif | Kind::WebP | Kind::Avif | Kind::JpegXl | Kind::Png) && frames.next().is_some();
    Ok(Rough { pixels, size, full, page: 0, pages: 1, moves, opaque, cut: false, held })
}

/// What of an AVIF shines through is a second picture, in grey.
fn veil(bytes: &Arc<Vec<u8>>, first: usize, size: [u32; 2]) -> Option<Vec<u8>> {
    let input = open(bytes, Kind::Avif).ok()?;
    let is = |p: ffmpeg::Parameters| p.get().codec_type == AVMEDIA_TYPE_VIDEO && [p.get().width as u32, p.get().height as u32] == size;
    let stream = (0..input.streams().len()).find(|i| *i != first && input.parameters(*i).is_some_and(is))?;
    let frame = Frames::with(input, stream).ok()?.next()?;
    // Only grey is one, and not a second picture of its own.
    if ffmpeg::pixels(frame.get().format)?.nb_components != 1 {
        return None;
    }
    let plain = Scaler::new().rgba(&frame, size[0], size[1])?;
    Some(bytes_of(&plain, size)?.chunks_exact(4).map(|p| p[0]).collect())
}

/// Numbers that count light, where twice as much is twice the number, as others count what the eye sees.
fn is_linear(kind: Kind) -> bool {
    matches!(kind, Kind::Exr | Kind::Hdr | Kind::Pfm)
}

fn pixels(frame: &Frame, kind: Kind, to: [u32; 2], veil: Option<Vec<u8>>) -> Result<(Vec<u8>, bool)> {
    let full = size_of(frame);
    if is_linear(kind)
        && let Some(rgba) = lit(frame, full)
    {
        return finished_from(&rgba, full, None, to);
    }
    let about = ffmpeg::pixels(frame.get().format);
    // One of colours with numbers has them with alpha, too.
    let solid = about.is_some_and(|d| d.nb_components != 2 && d.nb_components != 4 && d.flags & ffmpeg::AV_PIX_FMT_FLAG_PAL as u64 == 0) && veil.is_none();
    let profile = frame.profile().filter(|p| matters(p));
    if solid && profile.is_none() {
        let small = Scaler::new().rgba(frame, to[0], to[1]).ok_or(Trouble::Damaged)?;
        return Ok((bytes_of(&small, to).ok_or(Trouble::Damaged)?, true));
    }
    let plain = Scaler::new().rgba(frame, full[0], full[1]).ok_or(Trouble::Damaged)?;
    let mut rgba = bytes_of(&plain, full).ok_or(Trouble::Damaged)?;
    if let Some(veil) = veil {
        rgba.chunks_exact_mut(4).zip(veil).for_each(|(p, a)| p[3] = a);
    }
    finished_from(&rgba, full, profile, to)
}

/// Light as a screen shows it. What is brighter than white stays white.
fn lit(frame: &Frame, [w, h]: [u32; 2]) -> Option<Vec<u8>> {
    let about = ffmpeg::pixels(frame.get().format)?;
    if about.flags & ffmpeg::AV_PIX_FMT_FLAG_FLOAT as u64 == 0 || about.flags & ffmpeg::AV_PIX_FMT_FLAG_BE as u64 != 0 {
        return None;
    }
    let (w, h) = (w as usize, h as usize);
    let count = usize::from(about.nb_components);
    let mut out = vec![255u8; w * h * 4];
    for (n, part) in about.comp.iter().take(count).enumerate() {
        // Half numbers are not read here.
        if part.depth != 32 || part.step <= 0 || part.offset < 0 {
            return None;
        }
        let (step, offset) = (part.step as usize, part.offset as usize);
        let mut room = Vec::new();
        let (bytes, pitch) = frame.plane(part.plane as usize, w * step, h, &mut room)?;
        let is_alpha = count == 2 && n == 1 || n == 3;
        for y in 0..h {
            for x in 0..w {
                let at = y * pitch + x * step + offset;
                let light = f32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?);
                let light = if light.is_nan() { 0.0 } else { light.clamp(0.0, 1.0) };
                let seen = match light {
                    l if is_alpha => l,
                    l if l <= 0.003_130_8 => l * 12.92,
                    l => 1.055 * l.powf(1.0 / 2.4) - 0.055,
                };
                let value = (seen * 255.0).round() as u8;
                let to = &mut out[(y * w + x) * 4..][..4];
                match () {
                    _ if is_alpha => to[3] = value,
                    _ if count < 3 => to[..3].fill(value),
                    _ => to[n] = value,
                }
            }
        }
    }
    Some(out)
}

/// A PNG that moves says so before its picture begins.
fn is_moving_png(bytes: &[u8]) -> bool {
    let mut at = 8;
    while let Some(head) = bytes.get(at..at + 8) {
        match &head[4..] {
            b"acTL" => return bytes.get(at + 8..at + 12).is_some_and(|n| n != [0, 0, 0, 0] && n != [0, 0, 0, 1]),
            b"IDAT" => return false,
            _ => at += 12 + u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize,
        }
    }
    false
}

/// Goes through all pictures of one that moves, again and again, until `show` has enough. It gets the size, the
/// points and how long it stays.
pub fn play(bytes: &Arc<Vec<u8>>, name: &str, most: u32, mut show: impl FnMut([u32; 2], &[u8], f32) -> bool) -> Result<()> {
    let kind = Kind::of(bytes, name).ok_or(Trouble::Unknown)?;
    let held = if matches!(kind, Kind::Avif | Kind::JpegXl) { 1 } else { Shot::read(bytes, kind).held };
    loop {
        let mut frames = Frames::open(bytes, kind)?;
        let mut any = false;
        while let Some(frame) = frames.next() {
            let full = size_of(&frame);
            check(full)?;
            let size = fit(full, most);
            let (made, _) = pixels(&frame, kind, size, None)?;
            let (made, size) = upright(made, size, held);
            any = true;
            if !show(size, &made, frames.wait(&frame)) {
                return Ok(());
            }
        }
        if !any {
            return Err(Trouble::Damaged);
        }
    }
}

// --- Drawings ---

fn drawing(bytes: &[u8], most: u32) -> Result<Rough> {
    use resvg::{tiny_skia, usvg};
    let options = usvg::Options { font_family: "Segoe UI".into(), ..Default::default() };
    // Finding out which fonts there are takes a moment. This waits until something is written.
    let fonts = usvg::FontdbResolver::new(|| {
        let mut fonts = usvg::fontdb::Database::new();
        fonts.load_system_fonts();
        fonts.set_sans_serif_family("Segoe UI");
        fonts.set_serif_family("Times New Roman");
        fonts.set_monospace_family("Consolas");
        fonts
    });
    let mut resolvers = usvg::Resolvers { font: &fonts, ..Default::default() };
    // Only pictures that are in the drawing itself. Neither files beside it nor the internet are looked at.
    resolvers.image_href.resolve_string = Box::new(|_, _, _| None);
    let tree = usvg::Tree::from_data(bytes, &options, &resolvers).map_err(|_| Trouble::Damaged)?;
    let own = [tree.size().width(), tree.size().height()];
    if !own.iter().all(|n| n.is_finite() && *n > 0.0) {
        return Err(Trouble::Damaged);
    }
    let long = own[0].max(own[1]);
    // Icons are drawn as large as asked for, as nothing is lost.
    let wanted = if most == 0 { long } else { most as f32 };
    let scale = wanted.min(MOST_SIDE as f32) / long;
    let size = own.map(|n| ((n * scale).round() as u32).max(1));
    let mut pixels = tiny_skia::Pixmap::new(size[0], size[1]).ok_or(Trouble::TooLarge)?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(size[0] as f32 / own[0], size[1] as f32 / own[1]), &mut pixels.as_mut());
    let pixels = pixels.take();
    let opaque = pixels.chunks_exact(4).all(|p| p[3] == 255);
    let full = own.map(|n| (n.round() as u32).max(1));
    Ok(Rough { pixels, size, full, page: 0, pages: 1, moves: false, opaque, cut: false, held: Some(1) })
}

// --- TGA, which FFmpeg only reads by the name of a file ---

fn targa(bytes: &[u8]) -> Result<Rough> {
    let head: &[u8; 18] = bytes.get(..18).and_then(|h| h.try_into().ok()).ok_or(Trouble::Damaged)?;
    let u16_at = |n: usize| usize::from(u16::from_le_bytes([head[n], head[n + 1]]));
    let (has_colours, kind, depth, marks) = (head[1], head[2], usize::from(head[16]), head[17]);
    let (w, h) = (u16_at(12), u16_at(14));
    check([w as u32, h as u32])?;
    let packed = kind & 8 != 0;
    let kind = kind & !8;
    let (first, count, wide) = (u16_at(3), u16_at(5), usize::from(head[7]));
    let fits = match kind {
        1 => has_colours == 1 && depth == 8 && matches!(wide, 15 | 16 | 24 | 32),
        2 => matches!(depth, 15 | 16 | 24 | 32),
        3 => matches!(depth, 8 | 16),
        _ => false,
    };
    if !fits {
        return Err(Trouble::Damaged);
    }
    let colours_at = 18 + usize::from(head[0]);
    let colours = if has_colours == 1 { bytes.get(colours_at..colours_at + count * wide.div_ceil(8)).ok_or(Trouble::Damaged)? } else { &[] };
    let mut rest = bytes.get(colours_at + colours.len()..).ok_or(Trouble::Damaged)?;
    let has_alpha = marks & 15 != 0;
    let colour = |p: &[u8]| -> [u8; 4] {
        let five = |n: u16| ((n & 31) * 255 / 31) as u8;
        match *p {
            [a, b] => {
                let n = u16::from_le_bytes([a, b]);
                [five(n >> 10), five(n >> 5), five(n), if has_alpha && n >> 15 == 0 { 0 } else { 255 }]
            }
            [b, g, r] => [r, g, b, 255],
            [b, g, r, a] => [r, g, b, if has_alpha { a } else { 255 }],
            _ => [0; 4],
        }
    };
    let point = |p: &[u8]| match kind {
        1 => {
            let long = wide.div_ceil(8);
            let at = usize::from(p[0]).wrapping_sub(first).wrapping_mul(long);
            colours.get(at..at.wrapping_add(long)).map_or([0, 0, 0, 255], colour)
        }
        3 => [p[0], p[0], p[0], if p.len() == 2 && has_alpha { p[1] } else { 255 }],
        _ => colour(p),
    };
    let long = depth.div_ceil(8);
    let mut points: Vec<[u8; 4]> = Vec::with_capacity(w * h);
    while points.len() < w * h {
        let left = w * h - points.len();
        if !packed {
            let there = (rest.len() / long).min(left);
            points.extend(rest[..there * long].chunks_exact(long).map(point));
            break;
        }
        let Some((&many, after)) = rest.split_first() else { break };
        let many_points = usize::from(many & 127) + 1;
        let same = many & 128 != 0;
        let bytes = if same { long } else { long * many_points };
        let Some(part) = after.get(..bytes) else { break };
        if same {
            points.extend(std::iter::repeat_n(point(part), many_points.min(left)));
        } else {
            points.extend(part.chunks_exact(long).take(left).map(point));
        }
        rest = &after[bytes..];
    }
    if points.is_empty() {
        return Err(Trouble::Damaged);
    }
    let cut = points.len() < w * h;
    points.resize(w * h, [0, 0, 0, 0]);
    // Rows begin at the bottom unless it says otherwise.
    let (from_right, from_top) = (marks & 16 != 0, marks & 32 != 0);
    let held = match (from_right, from_top) {
        (false, true) => 1,
        (true, true) => 2,
        (true, false) => 3,
        (false, false) => 4,
    };
    let size = [w as u32, h as u32];
    Ok(Rough { pixels: bytemuck::cast_slice(&points).to_vec(), size, full: size, page: 0, pages: 1, moves: false, opaque: false, cut, held: Some(held) })
}

#[cfg(test)]
#[path = "tests.rs"]
pub mod tests;
