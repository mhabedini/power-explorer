//! Speakers and microphone testing each other: tones go out on the left, then on the right,
//! and the laptop's own microphone has to hear them.
//!
//! Silence proves nothing about which of the two is at fault, or whether the sound driver
//! filtered the tones out as noise. So only what was heard becomes a result. Everything else
//! is left for the buyer, with the reason.

use super::audio::{Loud, Player, Recorder, external_input, external_output};
use crate::job::{Job, Progress};
use crate::model::{Outcome, Status};
use std::f32::consts::TAU;
use std::time::{Duration, Instant};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};

/// Left side first. No tone is a multiple of another, so distortion cannot pass for one.
const TONES: [f32; 8] = [523.0, 1109.0, 2093.0, 3520.0, 587.0, 1245.0, 2349.0, 3951.0];
const SIDE: usize = TONES.len() / 2;
const LEAD_IN: f32 = 0.5;
const TONE: f32 = 0.3;
const STEP: f32 = 0.42;
/// The longest delay between playing and hearing that is searched for.
const MAX_LAG: f32 = 1.2;
const PLAY_SECONDS: f32 = LEAD_IN + STEP * TONES.len() as f32;

#[derive(Clone, Default)]
pub struct Live {
    pub fraction: f32,
}

/// `Err` holds the reason why the check is still open.
#[derive(Debug)]
pub struct Report {
    pub speakers: Result<Outcome, String>,
    pub microphone: Result<Outcome, String>,
}

impl Report {
    fn open(why: &str) -> Self {
        Self { speakers: Err(why.into()), microphone: Err(why.into()) }
    }
}

pub fn start() -> Job<Live, Report> {
    Job::start(|progress| unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let report = run(progress);
        CoUninitialize();
        report
    })
}

fn run(progress: &Progress<Live>) -> Report {
    let missing = |what: &str| Ok(Outcome::new(Status::Warn, format!("Windows found no {what}. It is missing, broken or has no driver.")));
    let by_hand = "The other half of the self-test is missing, so try this by hand.";
    match (external_output(), external_input()) {
        (None, None) => return Report { speakers: missing("speakers"), microphone: missing("microphone") },
        (None, _) => return Report { speakers: missing("speakers"), microphone: Err(by_hand.into()) },
        (_, None) => return Report { speakers: Err(by_hand.into()), microphone: missing("microphone") },
        // A headset would pass the test in place of the laptop.
        (Some(Some(name)), _) => {
            return Report::open(&format!("Sound goes to {name}, not to the laptop's own speakers. Disconnect it, then test again."));
        }
        (_, Some(Some(name))) => {
            return Report::open(&format!("Windows listens to {name}, not to the laptop's own microphone. Disconnect it, then test again."));
        }
        (Some(None), Some(None)) => {}
    }
    let _loud = Loud::at_least(0.5);
    let recorder = match Recorder::start() {
        Ok(r) => r,
        Err(e) => return Report { speakers: Err(by_hand.into()), microphone: Err(e) },
    };
    let begin = Instant::now();
    while recorder.seconds() == 0.0 && begin.elapsed() < Duration::from_secs(3) && !progress.stopped() {
        std::thread::sleep(Duration::from_millis(10));
    }
    let played_at = recorder.seconds();
    let _player = match Player::start(PLAY_SECONDS, tones) {
        Ok(p) => p,
        Err(e) => return Report { speakers: Err(e), microphone: Err(by_hand.into()) },
    };
    let needed = played_at + PLAY_SECONDS + MAX_LAG;
    while recorder.seconds() < needed {
        if progress.stopped() {
            return Report::open("The self-test was stopped early.");
        }
        if begin.elapsed() > Duration::from_secs(15) {
            return Report::open("The microphone stopped sending sound. Try both by hand.");
        }
        progress.update(|l| l.fraction = recorder.seconds() / needed);
        std::thread::sleep(Duration::from_millis(50));
    }
    let rate = recorder.rate as f32;
    let channels = recorder.finish_channels();
    let silent = channels.iter().flatten().all(|s| s.abs() < 1e-6);
    // One microphone of an array can be dead or covered, so the best one counts.
    let best = channels
        .iter()
        .map(|c| analyse(c, rate, played_at))
        .max_by_key(|h| h.count(0) + h.count(1));
    judge(best.unwrap_or_default(), silent)
}

/// Sound source for the player.
fn tones(rate: f32) -> impl FnMut() -> [f32; 2] + Send + 'static {
    let mut frame = 0u64;
    move || {
        let t = (frame as f64 / rate as f64) as f32 - LEAD_IN;
        frame += 1;
        let index = (t / STEP).floor();
        let within = t - index * STEP;
        if index < 0.0 || index as usize >= TONES.len() || within >= TONE {
            return [0.0, 0.0];
        }
        let index = index as usize;
        let fade = (within * 50.0).min((TONE - within) * 50.0).min(1.0);
        let v = (within * TONES[index] * TAU).sin() * 0.4 * fade;
        if index < SIDE { [v, 0.0] } else { [0.0, v] }
    }
}

#[derive(Default)]
struct Heard {
    /// Power of each tone while it should sound, and how far that is above the rest of the recording.
    power: [f32; TONES.len()],
    ratio: [f32; TONES.len()],
}

impl Heard {
    fn tone(&self, i: usize) -> bool {
        // 13 dB above the room, and above the rounding noise of a muted input.
        self.ratio[i] > 20.0 && self.power[i] > 1e-8
    }

    /// Tones heard on a side: 0 is left, 1 is right.
    fn count(&self, side: usize) -> usize {
        (side * SIDE..(side + 1) * SIDE).filter(|i| self.tone(*i)).count()
    }

    /// How much louder the left is than the right, in dB, over the tones heard from both.
    fn balance(&self) -> f32 {
        let both: Vec<f32> = (0..SIDE)
            .filter(|i| self.tone(*i) && self.tone(i + SIDE))
            .map(|i| 10.0 * (self.power[i] / self.power[i + SIDE]).log10())
            .collect();
        both.iter().sum::<f32>() / both.len().max(1) as f32
    }
}

/// Looks for the tones in their known order and rhythm, at the delay that fits best. Speech or
/// music in the room can contain a tone by chance, but not the whole pattern.
fn analyse(samples: &[f32], rate: f32, played_at: f32) -> Heard {
    const WINDOW: f32 = 0.05;
    const HOP: f32 = 0.02;
    let (window, hop) = ((WINDOW * rate) as usize, (HOP * rate) as usize);
    if window == 0 || samples.len() < window {
        return Heard::default();
    }
    let strength: Vec<Vec<f32>> = TONES
        .iter()
        .map(|f| {
            let shape = |i: usize| 0.5 - 0.5 * (TAU * i as f32 / window as f32).cos();
            let total: f32 = (0..window).map(shape).sum();
            let probe: Vec<(f32, f32)> = (0..window)
                .map(|i| {
                    let (s, c) = (TAU * f * i as f32 / rate).sin_cos();
                    (shape(i) * s, shape(i) * c)
                })
                .collect();
            samples
                .windows(window)
                .step_by(hop)
                .map(|w| {
                    let (mut a, mut b) = (0.0, 0.0);
                    for (v, (s, c)) in w.iter().zip(&probe) {
                        a += v * s;
                        b += v * c;
                    }
                    4.0 * (a * a + b * b) / (total * total)
                })
                .collect()
        })
        .collect();

    let at_lag = |lag: f32| {
        let mut heard = Heard::default();
        for (i, row) in strength.iter().enumerate() {
            let from = played_at + lag + LEAD_IN + STEP * i as f32;
            let (mut during, mut other) = (Vec::new(), Vec::new());
            for (k, p) in row.iter().enumerate() {
                let t = k as f32 * hop as f32 / rate;
                if t >= from + 0.02 && t + WINDOW <= from + TONE - 0.02 {
                    during.push(*p);
                } else if t < from - 0.1 || t > from + TONE + 0.4 {
                    other.push(*p);
                }
            }
            if during.is_empty() || other.is_empty() {
                continue;
            }
            other.sort_by(f32::total_cmp);
            heard.power[i] = during.iter().sum::<f32>() / during.len() as f32;
            heard.ratio[i] = heard.power[i] / (other[other.len() / 2] + 1e-10);
        }
        heard
    };
    let fit = |h: &Heard| h.ratio.iter().map(|r| (r + 1e-3).ln()).sum::<f32>();
    (0..=(MAX_LAG / HOP) as usize)
        .map(|n| at_lag(n as f32 * HOP))
        .max_by(|a, b| fit(a).total_cmp(&fit(b)))
        .unwrap_or_default()
}

fn judge(heard: Heard, silent: bool) -> Report {
    const ENOUGH: usize = SIDE - 1;
    let (left, right) = (heard.count(0), heard.count(1));
    let picked_up = || {
        Ok(Outcome::new(Status::Pass, "It clearly picked up the test tones.")
            .detail("Test tones heard", format!("{} of {}", left + right, TONES.len())))
    };
    let warn = |text: String| {
        Ok(Outcome::new(Status::Warn, text)
            .detail("Tones heard from the left", format!("{left} of {SIDE}"))
            .detail("Tones heard from the right", format!("{right} of {SIDE}")))
    };
    if silent {
        let quiet = "The microphone sends complete silence, so it is muted or blocked.";
        return Report {
            speakers: Err(format!("{quiet} Listen to the speakers yourself.")),
            microphone: Err(quiet.into()),
        };
    }
    match (left >= ENOUGH, right >= ENOUGH) {
        (true, true) => {
            let balance = heard.balance();
            let speakers = if balance.abs() > 18.0 {
                let side = if balance > 0.0 { "right" } else { "left" };
                warn(format!("The {side} speaker is much quieter than the other. Play each side to make sure."))
            } else {
                Ok(Outcome::new(Status::Pass, "The microphone heard both the left and the right speaker.")
                    .detail("Test tones heard", format!("{} of {}", left + right, TONES.len()))
                    .detail("Rattles and buzz", "only an ear can judge these"))
            };
            Report { speakers, microphone: picked_up() }
        }
        (true, false) if right <= 1 => Report {
            speakers: warn("Only the left speaker was heard. Play the right one to make sure.".into()),
            microphone: picked_up(),
        },
        (false, true) if left <= 1 => Report {
            speakers: warn("Only the right speaker was heard. Play the left one to make sure.".into()),
            microphone: picked_up(),
        },
        _ => Report::open(
            "The microphone did not clearly hear the speakers. Either may be at fault, or the room is loud. Try both by hand.",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f32 = 48_000.0;
    const PLAYED_AT: f32 = 0.2;

    /// What a microphone would record: delayed, quiet, and over noise.
    fn room(left: f32, right: f32, noise: f32, lag: f32) -> Vec<f32> {
        let mut next = tones(RATE);
        let mut seed = 1u32;
        let mut random = move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as f32 / u32::MAX as f32 * 2.0 - 1.0
        };
        let before = ((PLAYED_AT + lag) * RATE) as usize;
        let total = ((PLAYED_AT + PLAY_SECONDS + MAX_LAG) * RATE) as usize;
        (0..total)
            .map(|i| {
                let [l, r] = if i < before { [0.0, 0.0] } else { next() };
                l * left + r * right + random() * noise
            })
            .collect()
    }

    fn report(samples: &[f32]) -> Report {
        judge(analyse(samples, RATE, PLAYED_AT), false)
    }

    fn status(r: &Result<Outcome, String>) -> Option<Status> {
        r.as_ref().ok().map(|o| o.status)
    }

    #[test]
    fn both_sides_pass_at_any_delay_and_over_noise() {
        for lag in [0.0, 0.07, 0.31, 1.0] {
            let r = report(&room(0.02, 0.01, 0.01, lag));
            assert_eq!(status(&r.speakers), Some(Status::Pass), "lag {lag}: {r:?}");
            assert_eq!(status(&r.microphone), Some(Status::Pass));
        }
    }

    #[test]
    fn a_dead_side_is_named() {
        let r = report(&room(0.02, 0.0, 0.002, 0.1));
        assert_eq!(status(&r.speakers), Some(Status::Warn));
        assert!(r.speakers.unwrap().summary.contains("Only the left"));
        assert_eq!(status(&r.microphone), Some(Status::Pass));
        let r = report(&room(0.0, 0.02, 0.002, 0.1));
        assert!(r.speakers.unwrap().summary.contains("Only the right"));
    }

    #[test]
    fn a_much_quieter_side_is_named() {
        let r = report(&room(0.1, 0.005, 0.0005, 0.1));
        assert!(r.speakers.unwrap().summary.contains("right speaker is much quieter"));
    }

    #[test]
    fn nothing_heard_stays_open() {
        let r = report(&room(0.0, 0.0, 0.01, 0.0));
        assert!(r.speakers.is_err() && r.microphone.is_err());
        let r = judge(analyse(&vec![0.0; 300_000], RATE, PLAYED_AT), true);
        assert!(r.microphone.unwrap_err().contains("muted"));
    }

    #[test]
    fn a_steady_hum_is_not_a_tone() {
        let hum: Vec<f32> = room(0.0, 0.0, 0.001, 0.0)
            .iter()
            .enumerate()
            .map(|(i, n)| n + TONES.iter().map(|f| 0.05 * (TAU * f * i as f32 / RATE).sin()).sum::<f32>())
            .collect();
        assert!(report(&hum).speakers.is_err());
    }
}
