//! The voices of the others, on their way to the speakers. What comes over the network comes unevenly, so a little is
//! kept back, and each voice is played a trace faster or slower to keep it so.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const RATE: u32 = 48_000;
/// How much is kept back, in samples: 85 milliseconds, and at most half a second.
const KEPT: usize = 4096;
const MOST: usize = 24_000;

#[derive(Default)]
struct Voice {
    waiting: VecDeque<f32>,
    /// Between two samples.
    at: f64,
    /// Enough has come to begin.
    runs: bool,
    /// It fades in and out, so that there are no clicks.
    gain: f32,
}

impl Voice {
    fn put(&mut self, sound: &[f32]) {
        self.waiting.extend(sound);
        if self.waiting.len() > MOST {
            let old = self.waiting.len() - KEPT;
            self.waiting.drain(..old);
        }
        self.runs |= self.waiting.len() >= KEPT;
    }

    fn next(&mut self, step: f64) -> f32 {
        if !self.runs {
            return 0.0;
        }
        let (Some(a), Some(b)) = (self.waiting.front().copied(), self.waiting.get(1).copied()) else {
            // It ran dry, and begins again when enough is there.
            (self.runs, self.gain) = (false, 0.0);
            return 0.0;
        };
        // The last 5 milliseconds go out softly.
        let wanted = if self.waiting.len() < 240 { 0.0 } else { 1.0 };
        self.gain += (wanted - self.gain) * 0.02;
        let out = (a + (b - a) * self.at as f32) * self.gain;
        let far = (self.waiting.len() as f64 - KEPT as f64) / KEPT as f64;
        self.at += step * (1.0 + (far * 0.01).clamp(-0.01, 0.03));
        while self.at >= 1.0 {
            self.at -= 1.0;
            self.waiting.pop_front();
        }
        out
    }
}

type Voices = Arc<Mutex<BTreeMap<String, Voice>>>;

/// The speakers run only while somebody talks.
#[derive(Default)]
pub struct Speakers {
    voices: Voices,
    stream: Option<cpal::Stream>,
    used: Option<Instant>,
    tried: Option<Instant>,
}

impl Speakers {
    pub fn put(&mut self, id: &str, sound: &[f32]) {
        let mut voices = super::lock(&self.voices);
        match voices.get_mut(id) {
            Some(voice) => voice.put(sound),
            None => voices.entry(id.to_owned()).or_default().put(sound),
        }
        drop(voices);
        self.used = Some(Instant::now());
        // The device may be gone, as when headphones are taken off, and there may be another one.
        if self.stream.is_none() && self.tried.is_none_or(|t| t.elapsed() > Duration::from_secs(2)) {
            self.tried = Some(Instant::now());
            self.stream = open(self.voices.clone());
        }
    }

    pub fn forget(&mut self, id: &str) {
        super::lock(&self.voices).remove(id);
    }

    /// Now and then: lets the speakers go when nobody talks, or when they do not take anything any more.
    pub fn rest(&mut self) {
        let stuck = super::lock(&self.voices).values().any(|v| v.waiting.len() >= MOST - 2048);
        if stuck || self.used.is_none_or(|u| u.elapsed() > Duration::from_secs(20)) {
            self.stream = None;
        }
    }
}

/// All voices together, softly limited, as several may be loud at once.
fn mixed(voices: &mut BTreeMap<String, Voice>, step: f64) -> f32 {
    let sum: f32 = voices.values_mut().map(|v| v.next(step)).sum();
    if sum.abs() <= 0.8 { sum } else { sum.signum() * (0.8 + 0.2 * ((sum.abs() - 0.8) / 0.2).tanh()) }
}

fn open(voices: Voices) -> Option<cpal::Stream> {
    let device = cpal::default_host().default_output_device()?;
    let config = device.default_output_config().ok()?.config();
    let (channels, step) = (config.channels as usize, RATE as f64 / config.sample_rate as f64);
    let fill = move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
        let mut voices = super::lock(&voices);
        for frame in data.chunks_mut(channels) {
            let v = mixed(&mut voices, step);
            frame.fill(0.0);
            frame.iter_mut().take(2).for_each(|s| *s = v);
        }
    };
    let stream = device.build_output_stream(config, fill, |_| (), None).ok()?;
    stream.play().ok()?;
    Some(stream)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_voice_waits_a_little_and_keeps_its_distance() {
        let mut v = Voice::default();
        v.put(&[0.5; 2048]);
        assert_eq!(v.next(1.0), 0.0);
        v.put(&[0.5; 2048]);
        let heard: Vec<f32> = (0..2000).map(|_| v.next(1.0)).collect();
        assert!(heard[0] < 0.05 && (heard[1999] - 0.5).abs() < 0.01);
        // The sender's clock is a little fast. What waits does not grow without end.
        for _ in 0..600 {
            v.put(&[0.5; 1034]);
            (0..1024).for_each(|_| { v.next(1.0); });
        }
        assert!((KEPT / 2..KEPT * 3).contains(&v.waiting.len()), "{}", v.waiting.len());
        // Nothing comes any more: it ends softly.
        let end: Vec<f32> = (0..40_000).map(|_| v.next(1.0)).collect();
        assert!(end.windows(2).all(|w| (w[0] - w[1]).abs() < 0.03) && end[39_999] == 0.0 && !v.runs);
    }

    #[test]
    fn many_loud_voices_stay_within_bounds() {
        let mut all = BTreeMap::new();
        for id in ["a", "b", "c"] {
            let mut v = Voice::default();
            v.put(&[0.9; 8000]);
            all.insert(id.to_owned(), v);
        }
        assert!((0..4000).map(|_| mixed(&mut all, 1.0)).all(|v| v.abs() <= 1.0));
    }
}
