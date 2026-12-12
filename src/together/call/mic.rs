//! The microphone. Windows takes out of it what the speakers play, as the others would hear the film and themselves
//! otherwise. Where it cannot do that, the microphone is taken as it is.

use super::sound::RATE;
use crate::media::ffmpeg::{Frame, Mixer};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, mpsc};
use std::time::Duration;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::{WAVE_FORMAT_PCM, WAVEFORMATEX};
use windows::Win32::Media::DxMediaObjects::{DMO_MEDIA_TYPE, DMO_OUTPUT_DATA_BUFFER, IMediaBuffer, IMediaBuffer_Impl, IMediaObject};
use windows::Win32::Media::MediaFoundation::{FORMAT_WaveFormatEx, MEDIASUBTYPE_PCM};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::core::{GUID, Interface, implement};

/// Samples that are packed together.
pub const FRAME: usize = 1024;

/// Which microphone.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Real,
    /// A soft tone that comes and goes, for tests.
    MadeUp,
}

/// Runs until `stop`, and gives stretches of [`FRAME`] samples at [`RATE`]. `Err` says why there is no sound.
pub fn run(kind: Kind, stop: &AtomicBool, mut give: impl FnMut(&[f32])) -> Result<(), String> {
    let mut whole = Whole { rest: Vec::new(), give: &mut give };
    if kind == Kind::MadeUp {
        made_up(stop, &mut whole);
        return Ok(());
    }
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let cleaned = cleaned(stop, &mut whole);
        CoUninitialize();
        if cleaned.is_ok() {
            return Ok(());
        }
    }
    plain(stop, &mut whole)
}

/// Collects samples until a frame is full.
struct Whole<'a> {
    rest: Vec<f32>,
    give: &'a mut dyn FnMut(&[f32]),
}

impl Whole<'_> {
    fn add(&mut self, samples: &[f32]) {
        self.rest.extend_from_slice(samples);
        let mut from = 0;
        while self.rest.len() - from >= FRAME {
            (self.give)(&self.rest[from..from + FRAME]);
            from += FRAME;
        }
        self.rest.drain(..from);
    }
}

fn made_up(stop: &AtomicBool, whole: &mut Whole) {
    let begin = std::time::Instant::now();
    let mut n = 0u64;
    while !stop.load(Relaxed) {
        while n < (begin.elapsed().as_secs_f64() * RATE as f64) as u64 {
            let part: Vec<f32> = (n..n + 480).map(|i| i as f32 / RATE as f32).map(|t| (t * 330.0 * std::f32::consts::TAU).sin() * 0.05 * (t * 0.7).sin().max(0.0)).collect();
            whole.add(&part);
            n += 480;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Turns samples of one channel into the rate that is sent.
struct Resampler {
    rate: u32,
    mixer: Option<Mixer>,
}

impl Resampler {
    fn turn(&mut self, samples: &[f32]) -> Vec<f32> {
        if self.rate == RATE || samples.is_empty() {
            return samples.to_vec();
        }
        let Some(frame) = Frame::of_sound(samples, self.rate as i32) else { return Vec::new() };
        if self.mixer.is_none() {
            self.mixer = Mixer::new(&frame, 1, RATE);
        }
        self.mixer.as_mut().map(|m| m.mix(Some(&frame))).unwrap_or_default()
    }
}

// --- With the echo taken out ---

const VOICE_CAPTURE: GUID = GUID::from_u128(0x745057c7_f353_4f2d_a7ee_58434477730e);
const PROPERTIES: GUID = GUID::from_u128(0x6f52c567_0360_4bd2_9617_ccbf1421c939);
const AUDIO: GUID = GUID::from_u128(0x73647561_0000_0010_8000_00aa00389b71);
/// What it gives, a second.
const CLEANED: u32 = 16_000;

#[implement(IMediaBuffer)]
struct Buffer {
    data: Box<[u8]>,
    length: Arc<AtomicU32>,
}

impl IMediaBuffer_Impl for Buffer_Impl {
    fn SetLength(&self, length: u32) -> windows::core::Result<()> {
        self.length.store(length.min(self.data.len() as u32), Relaxed);
        Ok(())
    }

    fn GetMaxLength(&self) -> windows::core::Result<u32> {
        Ok(self.data.len() as u32)
    }

    fn GetBufferAndLength(&self, data: *mut *mut u8, length: *mut u32) -> windows::core::Result<()> {
        unsafe {
            if !data.is_null() {
                *data = self.data.as_ptr().cast_mut();
            }
            if !length.is_null() {
                *length = self.length.load(Relaxed);
            }
        }
        Ok(())
    }
}

/// The part of Windows that takes the echo out. It opens the microphone only when it is started.
unsafe fn cleaner() -> windows::core::Result<IMediaObject> {
    unsafe {
        let cleaner: IMediaObject = CoCreateInstance(&VOICE_CAPTURE, None, CLSCTX_INPROC_SERVER)?;
        let store: IPropertyStore = cleaner.cast()?;
        let key = |pid: u32| PROPERTYKEY { fmtid: PROPERTIES, pid };
        // One microphone, with the echo taken out.
        store.SetValue(&key(2), &PROPVARIANT::from(0i32))?;
        // Changes to the rest are allowed: noise is taken out too, and quiet voices are made louder.
        store.SetValue(&key(5), &PROPVARIANT::from(true))?;
        store.SetValue(&key(8), &PROPVARIANT::from(1i32))?;
        store.SetValue(&key(9), &PROPVARIANT::from(true))?;
        let mut wave = WAVEFORMATEX { wFormatTag: WAVE_FORMAT_PCM as u16, nChannels: 1, nSamplesPerSec: CLEANED, nAvgBytesPerSec: CLEANED * 2, nBlockAlign: 2, wBitsPerSample: 16, cbSize: 0 };
        let kind = DMO_MEDIA_TYPE {
            majortype: AUDIO,
            subtype: MEDIASUBTYPE_PCM,
            bFixedSizeSamples: true.into(),
            lSampleSize: 2,
            formattype: FORMAT_WaveFormatEx,
            cbFormat: size_of::<WAVEFORMATEX>() as u32,
            pbFormat: (&raw mut wave).cast(),
            ..Default::default()
        };
        cleaner.SetOutputType(0, Some(&kind), 0)?;
        Ok(cleaner)
    }
}

unsafe fn cleaned(stop: &AtomicBool, whole: &mut Whole) -> windows::core::Result<()> {
    unsafe {
        let cleaner = cleaner()?;
        cleaner.AllocateStreamingResources()?;
        let length = Arc::new(AtomicU32::new(0));
        let data = vec![0u8; CLEANED as usize * 2 / 5].into_boxed_slice();
        let bytes = (data.as_ptr(), data.len());
        let buffer: IMediaBuffer = Buffer { data, length: length.clone() }.into();
        let mut resampler = Resampler { rate: CLEANED, mixer: None };
        let (mut silent, mut heard) = (0, false);
        let mut result = Ok(());
        while !stop.load(Relaxed) {
            loop {
                length.store(0, Relaxed);
                let mut out = [DMO_OUTPUT_DATA_BUFFER { pBuffer: ManuallyDrop::new(Some(buffer.clone())), dwStatus: 0, rtTimestamp: 0, rtTimelength: 0 }];
                let mut status = 0;
                let done = cleaner.ProcessOutput(0, &mut out, &mut status);
                ManuallyDrop::drop(&mut out[0].pBuffer);
                if done.is_err() {
                    result = done;
                    break;
                }
                let got = (length.load(Relaxed) as usize).min(bytes.1);
                let samples: Vec<f32> = std::slice::from_raw_parts(bytes.0, got).chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect();
                whole.add(&resampler.turn(&samples));
                (silent, heard) = if got == 0 { (silent + 1, heard) } else { (0, true) };
                // There is more at once.
                if out[0].dwStatus & 0x0100_0000 == 0 {
                    break;
                }
            }
            // It gives nothing at all on some computers, and stops when the devices change.
            if result.is_err() || silent > if heard { 200 } else { 300 } {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = cleaner.FreeStreamingResources();
        // Not stopped by the user, so the plain way is tried.
        if stop.load(Relaxed) { Ok(()) } else { result.and(Err(windows::core::Error::empty())) }
    }
}

// --- As it is ---

fn plain(stop: &AtomicBool, whole: &mut Whole) -> Result<(), String> {
    while !stop.load(Relaxed) {
        let device = cpal::default_host().default_input_device().ok_or("No microphone found.")?;
        let config = device.default_input_config().map_err(|_| "The microphone did not start.")?.config();
        let (channels, mut resampler) = (config.channels.max(1) as usize, Resampler { rate: config.sample_rate, mixer: None });
        let (tell, sound) = mpsc::channel::<Vec<f32>>();
        // Of several microphones the first one, as they can cancel each other out.
        let take = move |data: &[f32], _: &cpal::InputCallbackInfo| drop(tell.send(data.iter().step_by(channels).copied().collect()));
        let stream = device.build_input_stream(config, take, |_| (), None).map_err(|_| "Windows is blocking the microphone, or another program uses it alone.")?;
        stream.play().map_err(|_| "The microphone did not start.")?;
        let mut quiet = 0;
        // After a while without any sound the device has changed, and is opened anew.
        while !stop.load(Relaxed) && quiet < 20 {
            match sound.recv_timeout(Duration::from_millis(100)) {
                Ok(samples) => {
                    quiet = 0;
                    whole.add(&resampler.turn(&samples));
                }
                Err(_) => quiet += 1,
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only asks Windows for the part. The microphone stays off.
    #[test]
    fn windows_can_take_the_echo_out() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            println!("{:?}", cleaner().map(|_| "it can"));
            CoUninitialize();
        }
    }

    #[test]
    fn other_rates_become_ours() {
        let mut r = Resampler { rate: 16_000, mixer: None };
        let got: usize = (0..100).map(|i| r.turn(&(0..160).map(|n| ((i * 160 + n) as f32 * 0.1).sin()).collect::<Vec<_>>()).len()).sum();
        assert!((47_000..=48_000).contains(&got), "{got}");
        let mut frames = Vec::new();
        let mut give = |s: &[f32]| frames.push(s.len());
        let mut whole = Whole { rest: Vec::new(), give: &mut give };
        [700, 700, 700, 5].iter().for_each(|n| whole.add(&vec![0.0; *n]));
        assert_eq!(whole.rest.len(), 57);
        assert_eq!(frames, [1024, 1024]);
    }
}
