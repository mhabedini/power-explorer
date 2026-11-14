//! Test sounds and a short microphone recording.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{DeviceType, InterfaceType};
use std::f32::consts::TAU;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Sound {
    Left,
    Right,
    /// 80 Hz to 12 kHz. Rattles and dead drivers show up as gaps or buzz.
    Sweep,
}

impl Sound {
    fn seconds(self) -> f32 {
        match self {
            Sound::Left | Sound::Right => 1.8,
            Sound::Sweep => 8.0,
        }
    }
}

/// Playback that stops when dropped.
pub struct Player {
    _stream: cpal::Stream,
    pub device: String,
    started: Instant,
    seconds: f32,
}

impl Player {
    pub fn sound(sound: Sound) -> Result<Self, String> {
        Self::start(sound.seconds(), move |rate| {
            let mut phase = 0.0f32;
            let mut frame = 0u64;
            move || {
                let t = frame as f32 / rate;
                frame += 1;
                let (frequency, volume) = tone(sound, t);
                // Stepping the phase keeps the sweep smooth while its pitch changes.
                phase = (phase + frequency / rate).fract();
                let v = (phase * TAU).sin() * volume;
                match sound {
                    Sound::Left => [v, 0.0],
                    Sound::Right => [0.0, v],
                    Sound::Sweep => [v, v],
                }
            }
        })
    }

    pub fn recording(samples: Vec<f32>, recorded_at: u32) -> Result<Self, String> {
        let seconds = samples.len() as f32 / recorded_at as f32;
        // Quiet laptops microphones are hard to judge, so lift the level to a steady peak.
        let peak = samples.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        let gain = (0.6 / peak.max(0.02)).min(12.0);
        Self::start(seconds, move |rate| {
            let step = recorded_at as f32 / rate;
            let mut frame = 0u64;
            move || {
                let at = frame as f32 * step;
                frame += 1;
                let i = at as usize;
                let a = samples.get(i).copied().unwrap_or(0.0);
                let b = samples.get(i + 1).copied().unwrap_or(a);
                let v = (a + (b - a) * at.fract()) * gain;
                [v, v]
            }
        })
    }

    pub fn start<F>(seconds: f32, source: impl FnOnce(f32) -> F) -> Result<Self, String>
    where
        F: FnMut() -> [f32; 2] + Send + 'static,
    {
        let device = cpal::default_host()
            .default_output_device()
            .ok_or("Windows found no speakers. The sound driver may be missing.")?;
        let config = device.default_output_config().map_err(|e| e.to_string())?.config();
        let channels = config.channels as usize;
        let mut next = source(config.sample_rate as f32);
        let stream = device
            .build_output_stream(
                config,
                move |data: &mut [f32], _| {
                    for frame in data.chunks_mut(channels) {
                        let [left, right] = next();
                        frame.fill(0.0);
                        if channels == 1 {
                            frame[0] = (left + right) / 2.0;
                        } else {
                            frame[0] = left;
                            frame[1] = right;
                        }
                    }
                },
                |_| (),
                None,
            )
            .map_err(|e| format!("The speakers did not start: {e}"))?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(Self { _stream: stream, device: name(&device), started: Instant::now(), seconds })
    }

    pub fn finished(&self) -> bool {
        self.started.elapsed() > Duration::from_secs_f32(self.seconds + 0.2)
    }

    pub fn progress(&self) -> f32 {
        (self.started.elapsed().as_secs_f32() / self.seconds).min(1.0)
    }
}

/// Frequency and volume at a moment in the sound.
fn tone(sound: Sound, t: f32) -> (f32, f32) {
    let length = sound.seconds();
    if t >= length {
        return (0.0, 0.0);
    }
    match sound {
        Sound::Sweep => {
            let fade = (t * 8.0).min((length - t) * 8.0).clamp(0.0, 1.0);
            (80.0 * 150.0f32.powf(t / length), 0.35 * fade)
        }
        // Three short beeps with soft edges, so there are no clicks to mistake for a fault.
        _ => {
            let beat = t % 0.6;
            let fade = (beat * 50.0).min((0.4 - beat) * 50.0).clamp(0.0, 1.0);
            (660.0, 0.4 * fade)
        }
    }
}

fn name(device: &cpal::Device) -> String {
    device.description().map(|d| d.name().to_owned()).unwrap_or_else(|_| "Default device".into())
}

/// The name of the device that plays sound, if it is not part of the laptop.
/// The outer `None` means that there is no such device at all.
pub fn external_output() -> Option<Option<String>> {
    cpal::default_host().default_output_device().map(|d| external(&d))
}

pub fn external_input() -> Option<Option<String>> {
    cpal::default_host().default_input_device().map(|d| external(&d))
}

fn external(device: &cpal::Device) -> Option<String> {
    let d = device.description().ok()?;
    let worn = matches!(d.device_type(), DeviceType::Headphones | DeviceType::Headset | DeviceType::Handset);
    let cabled = matches!(
        d.interface_type(),
        InterfaceType::Usb
            | InterfaceType::Bluetooth
            | InterfaceType::Hdmi
            | InterfaceType::DisplayPort
            | InterfaceType::Spdif
            | InterfaceType::Network
    );
    (worn || cabled).then(|| d.name().to_owned())
}

fn endpoint() -> windows::core::Result<IAudioEndpointVolume> {
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        devices.GetDefaultAudioEndpoint(eRender, eConsole)?.Activate(CLSCTX_ALL, None)
    }
}

/// Level from 0 to 1, and whether it is muted. The thread must have started COM.
#[cfg(test)]
pub fn volume() -> Option<(f32, bool)> {
    let v = endpoint().ok()?;
    unsafe { Some((v.GetMasterVolumeLevelScalar().ok()?, v.GetMute().ok()?.as_bool())) }
}

/// Turns the volume of the computer up or down by a share, and returns where it is then. The thread
/// must have started COM.
pub fn nudge(by: f32) -> Option<(f32, bool)> {
    let volume = endpoint().ok()?;
    unsafe {
        let level = (volume.GetMasterVolumeLevelScalar().ok()? + by).clamp(0.0, 1.0);
        volume.SetMasterVolumeLevelScalar(level, std::ptr::null()).ok()?;
        if by > 0.0 {
            let _ = volume.SetMute(false, std::ptr::null());
        }
        Some((level, volume.GetMute().ok()?.as_bool()))
    }
}

/// Turns a low or muted volume up, and puts it back when dropped.
pub struct Loud {
    volume: IAudioEndpointVolume,
    level: f32,
    muted: bool,
}

impl Loud {
    /// The thread must have started COM.
    pub fn at_least(wanted: f32) -> Option<Self> {
        let volume = endpoint().ok()?;
        unsafe {
            let level = volume.GetMasterVolumeLevelScalar().ok()?;
            let muted = volume.GetMute().ok()?.as_bool();
            let before = Self { volume, level, muted };
            if level < wanted {
                let _ = before.volume.SetMasterVolumeLevelScalar(wanted, std::ptr::null());
            }
            if muted {
                let _ = before.volume.SetMute(false, std::ptr::null());
            }
            Some(before)
        }
    }
}

impl Drop for Loud {
    fn drop(&mut self) {
        unsafe {
            let _ = self.volume.SetMute(self.muted, std::ptr::null());
            let _ = self.volume.SetMasterVolumeLevelScalar(self.level, std::ptr::null());
        }
    }
}

/// Recording that keeps going until dropped.
pub struct Recorder {
    _stream: cpal::Stream,
    /// The channels take turns, as they come from Windows.
    samples: Arc<Mutex<Vec<f32>>>,
    channels: usize,
    pub device: String,
    pub rate: u32,
}

impl Recorder {
    pub fn start() -> Result<Self, String> {
        let device = cpal::default_host()
            .default_input_device()
            .ok_or("Windows found no microphone. Its driver may be missing.")?;
        let config = device.default_input_config().map_err(|e| e.to_string())?.config();
        let (channels, rate) = (config.channels as usize, config.sample_rate);
        let samples = Arc::new(Mutex::new(Vec::new()));
        let sink = samples.clone();
        let stream = device
            .build_input_stream(
                config,
                move |data: &[f32], _: &cpal::InputCallbackInfo| {
                    lock(&sink).extend_from_slice(data);
                },
                |_| (),
                None,
            )
            .map_err(|e| format!("The microphone did not start: {e}"))?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(Self { _stream: stream, samples, channels, device: name(&device), rate })
    }

    pub fn seconds(&self) -> f32 {
        (lock(&self.samples).len() / self.channels) as f32 / self.rate as f32
    }

    /// Loudness of the last tenth of a second, 0 to 1.
    pub fn level(&self) -> f32 {
        let samples = lock(&self.samples);
        let recent = &samples[samples.len().saturating_sub(self.rate as usize / 10 * self.channels)..];
        recent.iter().fold(0.0, |m, s| m.max(s.abs()))
    }

    /// One track. Array microphones can be out of phase, so averaging could cancel them:
    /// the loudest channel of each moment is kept instead.
    pub fn finish(self) -> Vec<f32> {
        lock(&self.samples)
            .chunks(self.channels)
            .map(|f| f.iter().copied().max_by(|a, b| a.abs().total_cmp(&b.abs())).unwrap_or(0.0))
            .collect()
    }

    /// One track for each microphone.
    pub fn finish_channels(self) -> Vec<Vec<f32>> {
        let samples = lock(&self.samples);
        (0..self.channels).map(|c| samples.iter().skip(c).step_by(self.channels).copied().collect()).collect()
    }
}

fn lock(samples: &Mutex<Vec<f32>>) -> MutexGuard<'_, Vec<f32>> {
    samples.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sweep_covers_its_range_and_ends_silent() {
        assert_eq!(tone(Sound::Sweep, 0.0).0, 80.0);
        assert!(tone(Sound::Sweep, 7.99).0 > 11_000.0);
        assert_eq!(tone(Sound::Sweep, 8.0).1, 0.0);
    }

    #[test]
    fn beeps_have_gaps() {
        assert!(tone(Sound::Left, 0.2).1 > 0.3);
        assert_eq!(tone(Sound::Left, 0.5).1, 0.0);
    }
}
