//! How loud the sound leaves the player. Films are mixed far quieter than music, to keep room for the
//! loudest scene. What is quiet all along is lifted, and what would be too loud is held just below the
//! limit, so that nothing crackles.

/// How strong the sound is lifted to be, as the mean of its samples: 16 dB below the loudest there is.
const WANTED: f32 = 0.158;
/// Four times, or 12 dB. More would make the silence hiss.
const MOST: f32 = 4.0;
/// What is quieter than this is silence, and tells nothing about how loud the voices are.
const SILENCE: f32 = 0.005;
/// Of what was heard, so many seconds count.
const MEMORY: f32 = 10.0;
/// The parts in which the sound is measured, in seconds.
const PART: f32 = 0.1;
/// The loudest a sample leaves.
const TOP: f32 = 0.97;

#[derive(Default)]
pub struct Loud {
    /// The last sample of each channel. It dies away when the sound stops, so that it does not click.
    last: Vec<f32>,
    /// The loudness now. It moves over some milliseconds, for the same reason.
    now: f32,
    /// How much quiet sound is lifted. 0 before the first sound.
    lift: f32,
    sum: f32,
    count: usize,
    power: f32,
    heard: f32,
    /// How far the limit holds the sound down, 1 when it does not.
    held: f32,
    down: Vec<(f32, f32)>,
}

impl Loud {
    fn measure(&mut self, even: bool) {
        // Two channels of the same strength count as one of them, however many there are.
        let power = self.sum / self.count as f32 / 2.0;
        (self.sum, self.count) = (0.0, 0);
        if power > SILENCE * SILENCE {
            self.heard += PART;
            self.power += (power - self.power) * (PART / self.heard.min(MEMORY)).min(1.0);
        }
        let wanted = if even && self.heard > 0.0 { (WANTED / self.power.sqrt()).clamp(1.0, MOST) } else { 1.0 };
        // 6 dB a second up, twice that down.
        self.lift = if self.lift == 0.0 { wanted } else { wanted.clamp(self.lift / 1.15, self.lift * 1.07) };
    }

    /// Makes `sound` as loud as it is to be, and lets `rest`, for which there is none, fall silent.
    /// `volume` is 1 for the sound as it is. With `even`, quiet sound is lifted first.
    pub fn shape(&mut self, sound: &mut [f32], rest: &mut [f32], channels: usize, hz: f32, volume: f32, even: bool) {
        self.last.resize(channels, 0.0);
        let part = (hz * PART) as usize;
        self.down.clear();
        for frame in sound.chunks_exact_mut(channels) {
            self.sum += frame.iter().map(|v| v * v).sum::<f32>();
            self.count += 1;
            if self.count >= part {
                self.measure(even);
            }
            let lift = if self.lift == 0.0 { 1.0 } else { self.lift };
            self.now += (volume * lift - self.now) * 0.01;
            let mut peak = 0f32;
            for v in frame {
                *v *= self.now;
                peak = peak.max(v.abs());
            }
            self.down.push((if peak > TOP { TOP / peak } else { 1.0 }, 1.0));
        }
        // Held down slowly, over the whole wave before a peak. Following each wave would flatten it.
        let slow = 1.0 / (hz * 0.1);
        let mut ahead = 1f32;
        for d in self.down.iter_mut().rev() {
            // Beside how far it must go down here stands how far it should.
            ahead = d.0.min(ahead + slow);
            d.1 = ahead;
        }
        // Down within a millisecond, up again over 200 of them.
        let (fast, back) = (1.0 / (hz * 0.001), 1.0 / (hz * 0.2));
        if self.held == 0.0 {
            self.held = 1.0;
        }
        for (frame, d) in sound.chunks_exact_mut(channels).zip(&self.down) {
            let up = self.held + (1.0 - self.held) * back;
            self.held = up.min(d.1.max(self.held - fast)).min(d.0);
            for (v, last) in frame.iter_mut().zip(&mut self.last) {
                *v *= self.held;
                *last = *v;
            }
        }
        for frame in rest.chunks_exact_mut(channels) {
            self.now = 0.0;
            for (v, last) in frame.iter_mut().zip(&mut self.last) {
                *last *= 0.98;
                *v = *last;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(strength: f32, seconds: f32) -> Vec<f32> {
        (0..(seconds * 48000.0) as usize).flat_map(|i| [(i as f32 * 0.05).sin() * strength; 2]).collect()
    }

    /// In pieces of 10 ms, as the speakers ask for it.
    fn shaped(mut sound: Vec<f32>, volume: f32, even: bool) -> Vec<f32> {
        let mut loud = Loud::default();
        for piece in sound.chunks_mut(960) {
            loud.shape(piece, &mut [], 2, 48000.0, volume, even);
        }
        sound
    }

    fn strength(sound: &[f32]) -> f32 {
        let end = &sound[sound.len() - 48000..];
        (end.iter().map(|v| v * v).sum::<f32>() / end.len() as f32).sqrt()
    }

    #[test]
    fn quiet_sound_is_lifted() {
        let near = |a: f32, b: f32| assert!((a / b - 1.0).abs() < 0.03, "{a} and {b}");
        near(strength(&shaped(tone(0.08, 5.0), 1.0, true)), WANTED);
        near(strength(&shaped(tone(0.08, 5.0), 1.0, false)), 0.08 / 2f32.sqrt());
        near(strength(&shaped(tone(0.08, 5.0), 2.0, false)), 0.16 / 2f32.sqrt());
        near(strength(&shaped(tone(0.08, 5.0), 0.5, true)), WANTED / 2.0);
        // Loud sound stays as it is, very quiet sound is lifted only so far, and silence not at all.
        near(strength(&shaped(tone(0.6, 5.0), 1.0, true)), 0.6 / 2f32.sqrt());
        near(strength(&shaped(tone(0.02, 5.0), 1.0, true)), 0.02 / 2f32.sqrt() * MOST);
        near(strength(&shaped(tone(0.002, 5.0), 1.0, true)), 0.002 / 2f32.sqrt());
    }

    #[test]
    fn nothing_is_cut_off() {
        // A bang after a quiet scene, at twice the volume.
        let mut sound = tone(0.03, 4.0);
        sound.extend(tone(1.4, 0.5));
        sound.extend(tone(0.03, 1.0));
        let out = shaped(sound.clone(), 2.0, true);
        assert!(out.iter().all(|v| v.abs() <= TOP + 1e-4));
        // It is turned down, and its form stays: a wave that is cut off would stand still at its top.
        let bang = &out[2 * 200_000..2 * 214_000];
        let flat = bang.windows(8).step_by(2).filter(|w| w[0].abs() > 0.9 && w[0] == w[2] && w[2] == w[4] && w[4] == w[6]).count();
        assert!(flat < 5, "{flat}");
        assert!(strength(&out[..2 * 216_000]) > 0.6);
    }

    /// `TOOLBOX_FILM=file cargo test how_loud_a_film_is -- --ignored --nocapture`: three short parts of
    /// it, as they are and as they leave the player.
    #[test]
    #[ignore]
    fn how_loud_a_film_is() {
        use crate::media::ffmpeg::{self, Decoder, Frame, Got, How, Input, Mixer};
        let db = |v: f32| 20.0 * v.max(1e-6).log10();
        ffmpeg::find().unwrap();
        let film = std::env::var("TOOLBOX_FILM").unwrap();
        // A spinning drive may need more than one try.
        let open = || (0..9).find_map(|_| Input::open(&film, &Default::default()).ok()).unwrap();
        let mut input = open();
        let stream = input.best(1).unwrap();
        let mut decoder = Decoder::open(&input.parameters(stream).unwrap(), How::One).unwrap();
        let length = input.duration().unwrap();
        for part in [0.03, 0.1, 0.2] {
            input = open();
            input.only(|i| i == stream);
            input.seek(length * part);
            decoder.flush();
            let (mut mixer, mut sound, mut frame) = (None, Vec::new(), Frame::new());
            while sound.len() < 2 * 48000 * 20 {
                let Ok(packet) = input.read() else { break };
                if packet.get().stream_index as usize != stream || decoder.send(Some(&packet)).is_err() {
                    continue;
                }
                while let Got::Frame = decoder.receive(&mut frame) {
                    let f = frame.take();
                    let mixer = mixer.get_or_insert_with(|| {
                        println!("{} channels, {} a second", f.get().ch_layout.nb_channels, f.get().sample_rate);
                        Mixer::new(&f, 2, 48000).unwrap()
                    });
                    sound.extend(mixer.mix(Some(&f)));
                }
            }
            let peak = |s: &[f32]| s.iter().fold(0f32, |m, v| m.max(v.abs()));
            let mean = |s: &[f32]| (s.iter().map(|v| v * v).sum::<f32>() / s.len() as f32).sqrt();
            let out = shaped(sound.clone(), 1.0, true);
            println!("{:.0}%: mean {:.1} dB, peak {:.1} dB; leaves with mean {:.1} dB, peak {:.1} dB", part * 100.0, db(mean(&sound)), db(peak(&sound)), db(mean(&out)), db(peak(&out)));
        }
        if let Some((_, config)) = crate::media::engine::speakers() {
            println!("the speakers: {} channels, {} a second", config.channels, config.sample_rate);
        }
    }

    #[test]
    fn the_end_dies_away() {
        let (mut sound, mut rest) = (tone(0.5, 0.1), vec![1.0; 2 * 960]);
        let mut loud = Loud::default();
        loud.shape(&mut sound, &mut rest, 2, 48000.0, 1.0, false);
        assert!((rest[0] - sound[sound.len() - 2]).abs() < 0.02 && rest[2 * 900].abs() < 1e-6);
    }
}
