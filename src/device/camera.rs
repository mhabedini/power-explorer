//! Camera preview through Media Foundation.
//!
//! Its DLLs are looked up at run time, because Windows "N" editions may not have them and
//! linking to them would stop the whole program from starting there.

use crate::job::{Job, Progress};
use crate::model::{Outcome, Status};
use crate::win::system_fn;
use eframe::egui::{Color32, ColorImage};
use std::ffi::c_void;
use std::sync::Arc;
use windows::Win32::Media::MediaFoundation::{
    IMFActivate, IMFAttributes, IMFMediaSource, IMFMediaType, IMFSample, IMFSourceReader,
    MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME, MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
    MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_SIZE,
    MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING,
    MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_VERSION, MFMediaType_Video, MFSTARTUP_LITE,
    MFVideoFormat_RGB32,
};
use windows::Win32::System::Com::{
    COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::core::{HRESULT, Interface, PWSTR};

#[derive(Clone, Default)]
pub struct Live {
    pub name: String,
    pub frame: Option<Arc<ColorImage>>,
    pub frames: u64,
    /// How many pictures differed from the one before. A working sensor always has some noise.
    pub changed: u64,
    /// Average brightness of the picture, 0 to 1.
    pub brightness: f32,
}

pub const NOT_FOUND: &str = "No camera found.";

/// What a few seconds of pictures say without anyone looking. `Err` is why it stays open.
pub fn judge(live: &Live, seconds: f32) -> Result<Outcome, String> {
    let Live { name, frames, changed, brightness, .. } = live;
    if *brightness < 0.02 {
        return Err("The camera sends a black picture. Open the shutter or press the camera key, then look again.".into());
    }
    if *frames >= 10 && *changed == 0 {
        let text = format!("{name} sends the same picture again and again. It may be switched off or broken.");
        return Ok(Outcome::new(Status::Warn, text));
    }
    Ok(Outcome::new(Status::Pass, format!("{name} sends a moving picture."))
        .detail("Pictures a second", format!("{:.0}", *frames as f32 / seconds.max(0.1)))
        .detail("Sharpness and scratches", "only an eye can judge these"))
}

/// Which camera to open, counted from zero.
pub fn start(index: usize) -> Job<Live, Result<(), String>> {
    Job::start(move |progress| unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let result = run(index, progress);
        CoUninitialize();
        result
    })
}

type CreateAttributes = unsafe extern "system" fn(*mut *mut c_void, u32) -> HRESULT;
type EnumSources = unsafe extern "system" fn(*mut c_void, *mut *mut *mut c_void, *mut u32) -> HRESULT;
type CreateReader =
    unsafe extern "system" fn(*mut c_void, *mut c_void, *mut *mut c_void) -> HRESULT;
type CreateType = unsafe extern "system" fn(*mut *mut c_void) -> HRESULT;

struct Foundation {
    startup: unsafe extern "system" fn(u32, u32) -> HRESULT,
    shutdown: unsafe extern "system" fn() -> HRESULT,
    create_attributes: CreateAttributes,
    enum_sources: EnumSources,
    create_reader: CreateReader,
    create_type: CreateType,
}

impl Foundation {
    fn load() -> Option<Self> {
        unsafe {
            Some(Self {
                startup: system_fn("mfplat.dll", "MFStartup")?,
                shutdown: system_fn("mfplat.dll", "MFShutdown")?,
                create_attributes: system_fn("mfplat.dll", "MFCreateAttributes")?,
                enum_sources: system_fn("mf.dll", "MFEnumDeviceSources")?,
                create_reader: system_fn("mfreadwrite.dll", "MFCreateSourceReaderFromMediaSource")?,
                create_type: system_fn("mfplat.dll", "MFCreateMediaType")?,
            })
        }
    }

    unsafe fn attributes(&self) -> windows::core::Result<IMFAttributes> {
        let mut raw = std::ptr::null_mut();
        unsafe {
            (self.create_attributes)(&mut raw, 2).ok()?;
            Ok(IMFAttributes::from_raw(raw))
        }
    }
}

unsafe fn run(index: usize, progress: &Progress<Live>) -> Result<(), String> {
    let Some(mf) = Foundation::load() else {
        return Err("This Windows edition has no camera support built in. Use the Camera app \
                    after installing Microsoft's Media Feature Pack."
            .into());
    };
    unsafe {
        (mf.startup)(MF_VERSION, MFSTARTUP_LITE).ok().map_err(|e| e.message())?;
        let result = preview(&mf, index, progress);
        let _ = (mf.shutdown)();
        result
    }
}

unsafe fn preview(mf: &Foundation, index: usize, progress: &Progress<Live>) -> Result<(), String> {
    let failed = |what: &str, e: windows::core::Error| match e.code().0 as u32 {
        0x8007_0005 => "Windows is blocking the camera. Allow desktop apps to use it in \
                        Privacy settings."
            .to_owned(),
        0xC00D_3EA2 | 0xC00D_3704 => "Another program is using the camera.".to_owned(),
        _ => what.replace("{}", &e.message()),
    };
    unsafe {
        let mut cameras = list(mf).map_err(|e| failed("Cameras could not be listed: {}", e))?;
        if cameras.is_empty() {
            return Err(NOT_FOUND.into());
        }
        let count = cameras.len();
        let camera = cameras.swap_remove(index % count);
        let name = friendly_name(&camera);
        progress.update(|l| l.name = name);

        let reader = open(mf, &camera).map_err(|e| failed("The camera did not start: {}", e))?;
        let mut shape = shape(&reader).map_err(|e| failed("The camera did not start: {}", e))?;
        let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        while !progress.stopped() {
            let (mut flags, mut sample) = (0u32, None::<IMFSample>);
            reader
                .ReadSample(stream, 0, None, Some(&mut flags), None, Some(&mut sample))
                .map_err(|e| failed("The camera stopped: {}", e))?;
            const FORMAT_CHANGED: u32 = 0x20;
            const FAILED_OR_ENDED: u32 = 0x3;
            if flags & FAILED_OR_ENDED != 0 {
                return Err("The camera stopped sending pictures.".into());
            }
            if flags & FORMAT_CHANGED != 0 {
                shape = self::shape(&reader).map_err(|e| failed("The camera stopped: {}", e))?;
            }
            let Some(sample) = sample else { continue };
            let buffer = sample.ConvertToContiguousBuffer().map_err(|e| e.message())?;
            let (mut data, mut length) = (std::ptr::null_mut(), 0u32);
            buffer.Lock(&mut data, None, Some(&mut length)).map_err(|e| e.message())?;
            let picture = convert(std::slice::from_raw_parts(data, length as usize), shape);
            let _ = buffer.Unlock();
            if let Some((image, brightness)) = picture {
                progress.update(|l| {
                    l.changed += l.frame.as_ref().is_some_and(|f| f.pixels() != image.pixels()) as u64;
                    l.frame = Some(Arc::new(image));
                    l.frames += 1;
                    l.brightness = brightness;
                });
            }
        }
        let source: windows::core::Result<IMFMediaSource> = camera.ActivateObject();
        if let Ok(source) = source {
            let _ = source.Shutdown(); // Turns the camera light off.
        }
        Ok(())
    }
}

unsafe fn list(mf: &Foundation) -> windows::core::Result<Vec<IMFActivate>> {
    unsafe {
        let wanted = mf.attributes()?;
        wanted.SetGUID(
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
        )?;
        let (mut array, mut count) = (std::ptr::null_mut(), 0u32);
        (mf.enum_sources)(wanted.as_raw(), &mut array, &mut count).ok()?;
        // Each entry is one reference that is now ours; the array itself is freed separately.
        let found = (0..count as usize).map(|i| IMFActivate::from_raw(*array.add(i))).collect();
        CoTaskMemFree(Some(array.cast()));
        Ok(found)
    }
}

unsafe fn friendly_name(camera: &IMFActivate) -> String {
    let (mut text, mut length) = (PWSTR::null(), 0u32);
    unsafe {
        let read = camera.GetAllocatedString(
            &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME,
            &mut text,
            &mut length,
        );
        if read.is_err() {
            return "Camera".into();
        }
        let name = text.to_string().unwrap_or_else(|_| "Camera".into());
        CoTaskMemFree(Some(text.0.cast()));
        name
    }
}

unsafe fn open(mf: &Foundation, camera: &IMFActivate) -> windows::core::Result<IMFSourceReader> {
    unsafe {
        let source: IMFMediaSource = camera.ActivateObject()?;
        let options = mf.attributes()?;
        // Lets the reader turn MJPG or YUV into plain RGB for us.
        options.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
        let mut raw = std::ptr::null_mut();
        (mf.create_reader)(source.as_raw(), options.as_raw(), &mut raw).ok()?;
        let reader = IMFSourceReader::from_raw(raw);

        let mut raw = std::ptr::null_mut();
        (mf.create_type)(&mut raw).ok()?;
        let rgb = IMFMediaType::from_raw(raw);
        rgb.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        rgb.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
        let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        reader.SetCurrentMediaType(stream, None, &rgb)?;
        Ok(reader)
    }
}

#[derive(Clone, Copy)]
struct Shape {
    width: usize,
    height: usize,
    /// Bytes per row. Negative when the bottom row comes first.
    stride: isize,
}

unsafe fn shape(reader: &IMFSourceReader) -> windows::core::Result<Shape> {
    unsafe {
        let kind = reader.GetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32)?;
        let size = kind.GetUINT64(&MF_MT_FRAME_SIZE)?;
        let (width, height) = ((size >> 32) as usize, (size & 0xFFFF_FFFF) as usize);
        let stride = kind
            .GetUINT32(&MF_MT_DEFAULT_STRIDE)
            .map_or(width as isize * 4, |s| s as i32 as isize);
        Ok(Shape { width, height, stride })
    }
}

/// Turns BGRX rows into a picture no larger than the preview needs.
fn convert(data: &[u8], s: Shape) -> Option<(ColorImage, f32)> {
    let row_bytes = s.stride.unsigned_abs();
    if s.width == 0 || row_bytes < s.width * 4 || data.len() < row_bytes * s.height {
        return None;
    }
    let skip = s.width.div_ceil(960).max(1);
    let (width, height) = (s.width / skip, s.height / skip);
    let mut pixels = Vec::with_capacity(width * height);
    let mut light = 0u64;
    for y in 0..height {
        let y = y * skip;
        let row = if s.stride < 0 { s.height - 1 - y } else { y } * row_bytes;
        for x in 0..width {
            let p = &data[row + x * skip * 4..][..3];
            light += p[0] as u64 + p[1] as u64 + p[2] as u64;
            pixels.push(Color32::from_rgb(p[2], p[1], p[0]));
        }
    }
    let brightness = light as f32 / (pixels.len() as f32 * 765.0);
    Some((ColorImage::new([width, height], pixels), brightness))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upside_down_rows_are_flipped() {
        // Two rows of one pixel: blue, then red, in BGRX.
        let data = [255, 0, 0, 0, 0, 0, 255, 0];
        let (top_down, _) = convert(&data, Shape { width: 1, height: 2, stride: 4 }).unwrap();
        let (flipped, _) = convert(&data, Shape { width: 1, height: 2, stride: -4 }).unwrap();
        assert_eq!(top_down[(0, 0)], Color32::from_rgb(0, 0, 255));
        assert_eq!(flipped[(0, 0)], Color32::from_rgb(255, 0, 0));
    }

    #[test]
    fn pictures_are_judged_only_when_clear() {
        let live = |changed, brightness| Live { name: "Cam".into(), frames: 60, changed, brightness, ..Default::default() };
        let pass = judge(&live(59, 0.4), 2.0).unwrap();
        assert_eq!((pass.status, pass.details[0].1.as_str()), (Status::Pass, "30"));
        assert_eq!(judge(&live(0, 0.4), 2.0).unwrap().status, Status::Warn);
        assert!(judge(&live(0, 0.0), 2.0).is_err(), "black may only be a closed shutter");
    }

    #[test]
    fn a_short_frame_is_ignored() {
        assert!(convert(&[0; 4], Shape { width: 4, height: 4, stride: 16 }).is_none());
    }
}
