//! Plays sound faster or slower without changing its pitch: short pieces of it are laid over each
//! other closer together or further apart, each where it continues the one before best.

/// Seconds of one step, and how far around the right place a better one is looked for.
const STEP: f64 = 0.020;
const SEARCH: f64 = 0.012;
/// Places tried at first are this far apart, in samples. The best one is then made exact.
const COARSE: usize = 6;

pub struct Stretch {
    channels: usize,
    hz: f64,
    rate: f64,
    step: usize,
    search: usize,
    /// Rises smoothly from 0 to 1 over one step.
    fade: Vec<f32>,
    /// Sound that came in, and the same with its channels together, for comparing.
    input: Vec<f32>,
    mono: Vec<f32>,
    /// The time in the file of the first sample of `input`.
    start: f64,
    /// Where in `input` the sound given out last goes on.
    natural: usize,
    /// Where in `input` the next piece should come from.
    at: f64,
}

impl Stretch {
    pub fn new(channels: usize, hz: f64, rate: f64) -> Self {
        let step = (STEP * hz) as usize;
        let fade = (0..step).map(|i| 0.5 - 0.5 * ((i as f32 + 0.5) / step as f32 * std::f32::consts::PI).cos()).collect();
        let search = (SEARCH * hz) as usize;
        Self { channels, hz, rate, step, search, fade, input: Vec::new(), mono: Vec::new(), start: 0.0, natural: 0, at: 0.0 }
    }

    pub fn rate(&self) -> f64 {
        self.rate
    }

    /// Takes in sound that starts at `time` in the file, and gives out what is ready, with the time
    /// at which that starts.
    pub fn push(&mut self, time: f64, sound: &[f32]) -> Option<(f64, Vec<f32>)> {
        if self.mono.is_empty() {
            self.start = time;
        }
        self.input.extend_from_slice(sound);
        self.mono.extend(sound.chunks_exact(self.channels).map(|f| f.iter().sum::<f32>()));

        let first = self.start + self.at / self.hz;
        let mut out = Vec::new();
        while (self.at as usize + self.search).max(self.natural) + 2 * self.step <= self.mono.len() {
            let from = self.best();
            for i in 0..self.step {
                let w = self.fade[i];
                let (a, b) = ((self.natural + i) * self.channels, (from + i) * self.channels);
                out.extend((0..self.channels).map(|c| self.input[a + c] * (1.0 - w) + self.input[b + c] * w));
            }
            self.natural = from + self.step;
            self.at += self.step as f64 * self.rate;
        }
        // What lies before both places is not needed again.
        let used = self.natural.min((self.at as usize).saturating_sub(self.search)).min(self.mono.len());
        if used > 0 {
            self.mono.drain(..used);
            self.input.drain(..used * self.channels);
            self.natural -= used;
            self.at -= used as f64;
            self.start += used as f64 / self.hz;
        }
        (!out.is_empty()).then_some((first, out))
    }

    /// What is left, at its own speed.
    pub fn rest(&mut self) -> Option<(f64, Vec<f32>)> {
        let from = self.natural.min(self.mono.len());
        let time = self.start + from as f64 / self.hz;
        let left = self.input.split_off(from * self.channels);
        self.input.clear();
        self.mono.clear();
        (self.natural, self.at) = (0, 0.0);
        (!left.is_empty()).then_some((time, left))
    }

    /// The place near `at` that sounds most like what would have come next.
    fn best(&self) -> usize {
        let at = self.at as usize;
        let (low, high) = (at.saturating_sub(self.search), at + self.search);
        let next = &self.mono[self.natural..self.natural + self.step];
        let alike = |from: usize| {
            let here = &self.mono[from..from + self.step];
            let (mut both, mut own) = (0.0f32, 0.0f32);
            for (a, b) in next.iter().zip(here) {
                both += a * b;
                own += b * b;
            }
            both / (own + 1e-6).sqrt()
        };
        let most = |places: &mut dyn Iterator<Item = usize>| {
            places.map(|p| (p, alike(p))).fold((at, f32::MIN), |m, x| if x.1 > m.1 { x } else { m }).0
        };
        let rough = most(&mut (low..=high).step_by(COARSE));
        most(&mut (rough.saturating_sub(COARSE).max(low)..=(rough + COARSE).min(high)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tone keeps its pitch and loudness, and becomes as much shorter as the speed says.
    #[test]
    fn keeps_the_pitch() {
        const HZ: f64 = 48000.0;
        let tone: Vec<f32> =
            (0..96000).flat_map(|i| [(i as f64 / HZ * 440.0 * std::f64::consts::TAU).sin() as f32 * 0.5; 2]).collect();
        for rate in [0.5, 1.25, 2.0] {
            let mut stretch = Stretch::new(2, HZ, rate);
            let mut out = Vec::new();
            let mut last = f64::MIN;
            for (i, part) in tone.chunks(2 * 1024).enumerate() {
                if let Some((time, sound)) = stretch.push(10.0 + i as f64 * 1024.0 / HZ, part) {
                    assert!(time > last && (10.0..12.0).contains(&time));
                    last = time;
                    out.extend(sound.chunks_exact(2).map(|f| f[0]));
                }
            }
            let seconds = out.len() as f64 / HZ;
            assert!((seconds - 2.0 / rate).abs() < 0.15, "{rate}: {seconds}");
            let middle = &out[4800..out.len() - 4800];
            let rises = middle.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
            let pitch = rises as f64 / (middle.len() as f64 / HZ);
            assert!((pitch - 440.0).abs() < 6.0, "{rate}: {pitch}");
            let loud = (middle.iter().map(|v| v * v).sum::<f32>() / middle.len() as f32).sqrt();
            assert!((loud - 0.3535).abs() < 0.02, "{rate}: {loud}");
        }
    }

    /// Going back to the normal speed loses nothing.
    #[test]
    fn gives_back_the_rest() {
        let mut stretch = Stretch::new(1, 1000.0, 1.5);
        let sound: Vec<f32> = (0..500).map(|i| (i as f32 * 0.3).sin()).collect();
        stretch.push(5.0, &sound);
        let (time, rest) = stretch.rest().unwrap();
        assert!((time + rest.len() as f64 / 1000.0 - 5.5).abs() < 1e-9);
        assert_eq!(rest.last(), sound.last());
        assert!(stretch.rest().is_none());
    }
}
