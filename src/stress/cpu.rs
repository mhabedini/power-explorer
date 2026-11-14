//! Runs every core flat out on sums with a known answer.

use super::{sustained, threads, yield_to_ui};
use crate::job::{Job, Progress};
use crate::model::{Findings, Outcome, Status};
use crate::probe::sensors::{Reading, Sensors};
use std::hint::black_box;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

#[derive(Clone, Default)]
pub struct Live {
    pub elapsed: f32,
    pub total: f32,
    /// Work units per second, one sample each second.
    pub speed: Vec<f32>,
    pub reading: Reading,
    /// Lowest and highest zone temperature seen.
    pub zone: Option<(f64, f64)>,
    pub errors: u64,
}

impl Live {
    /// Peak temperature, unless the sensor is one of the many that never move.
    pub fn celsius(&self) -> Option<f64> {
        self.zone.filter(|(low, high)| high - low >= 3.0).map(|(_, high)| high)
    }
}

const SEEDS: u64 = 16;

pub fn start(seconds: u32) -> Job<Live, Outcome> {
    Job::start(move |progress: &Progress<Live>| {
        let answers: Vec<u64> = (0..SEEDS).map(work).collect();
        let sensors = Sensors::open();
        let (done, errors, quit) = (AtomicU64::new(0), AtomicU64::new(0), AtomicBool::new(false));
        let mut live = Live { total: seconds as f32, ..Default::default() };

        std::thread::scope(|scope| {
            for thread in 0..threads() as u64 {
                let (answers, done, errors, quit) = (&answers, &done, &errors, &quit);
                scope.spawn(move || {
                    yield_to_ui();
                    let mut seed = thread % SEEDS;
                    while !quit.load(Relaxed) {
                        if work(black_box(seed)) != answers[seed as usize] {
                            errors.fetch_add(1, Relaxed);
                        }
                        done.fetch_add(1, Relaxed);
                        seed = (seed + 1) % SEEDS;
                    }
                });
            }

            let begin = Instant::now();
            let (mut last_count, mut last_time) = (0, begin);
            while begin.elapsed().as_secs_f32() < live.total && !progress.stopped() {
                std::thread::sleep(Duration::from_millis(250));
                live.elapsed = begin.elapsed().as_secs_f32();
                live.errors = errors.load(Relaxed);
                if last_time.elapsed() >= Duration::from_secs(1) {
                    let count = done.load(Relaxed);
                    let seconds = last_time.elapsed().as_secs_f32();
                    live.speed.push((count - last_count) as f32 / seconds);
                    (last_count, last_time) = (count, Instant::now());
                    live.reading = sensors.as_ref().map(Sensors::read).unwrap_or_default();
                    if let Some(c) = live.reading.zone_celsius {
                        let (low, high) = live.zone.unwrap_or((c, c));
                        live.zone = Some((low.min(c), high.max(c)));
                    }
                }
                progress.update(|l| *l = live.clone());
            }
            quit.store(true, Relaxed);
        });
        live.errors = errors.load(Relaxed);
        outcome(&live, progress.stopped())
    })
}

fn outcome(live: &Live, stopped: bool) -> Outcome {
    let keeps = sustained(&live.speed);
    let seconds = live.elapsed.round();
    let mut f = Findings::default();
    if live.errors > 0 {
        f.fail(format!(
            "The processor gave {} wrong answers under load. Do not buy it.",
            live.errors
        ));
    }
    if let Some(k) = keeps.filter(|k| *k < 0.5) {
        f.warn(format!(
            "It slowed to {:.0}% of its starting speed under load. The cooling may be dusty or worn.",
            k * 100.0
        ));
    }
    let mut o = if stopped && live.errors == 0 {
        let text = format!("Stopped after {seconds:.0} seconds, before it could judge.");
        Outcome::new(Status::Skipped, text)
    } else {
        f.outcome(match keeps {
            Some(k) => format!(
                "All cores were correct for {seconds:.0} seconds and kept {:.0}% of their peak speed.",
                k * 100.0
            ),
            None => format!("All cores were correct for {seconds:.0} seconds."),
        })
    };
    if let Some(k) = keeps {
        o = o.detail("Speed kept", format!("{:.0}%", k * 100.0));
    }
    if let Some(mhz) = live.reading.cpu_mhz {
        o = o.detail("Clock at the end", format!("{:.1} GHz", mhz / 1000.0));
    }
    if let Some(c) = live.celsius() {
        o = o.detail("Hottest", format!("{c:.0} °C"));
    }
    o.detail("Wrong answers", live.errors.to_string())
}

/// About a millisecond of work whose result depends on every step.
fn work(seed: u64) -> u64 {
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") {
        return unsafe { work_avx2(seed) };
    }
    work_plain(seed)
}

const STEPS: usize = 250_000;

/// Keeps both 256-bit multiply-add units busy, which is what heats a modern core most.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn work_avx2(seed: u64) -> u64 {
    use std::arch::x86_64::*;
    // A multiplier just under one keeps every lane bounded and away from denormals.
    let mul = _mm256_set1_pd(0.999_999_7);
    let add = _mm256_set_pd(1.1e-3, 1.3e-3, 1.7e-3, 1.9e-3);
    let mut lanes: [__m256d; 10] =
        std::array::from_fn(|i| _mm256_set1_pd(1.0 + (seed * 10 + i as u64) as f64 * 0.37));
    for _ in 0..STEPS {
        for lane in &mut lanes {
            *lane = _mm256_fmadd_pd(*lane, mul, add);
        }
    }
    let mut hash = seed;
    for lane in lanes {
        let mut out = [0f64; 4];
        unsafe { _mm256_storeu_pd(out.as_mut_ptr(), lane) };
        for v in out {
            hash = mix(hash ^ v.to_bits());
        }
    }
    hash
}

fn work_plain(seed: u64) -> u64 {
    let mut lanes: [f64; 8] = std::array::from_fn(|i| 1.0 + (seed * 8 + i as u64) as f64 * 0.37);
    let mut hash = seed | 1;
    for _ in 0..STEPS {
        for lane in &mut lanes {
            *lane = *lane * 0.999_999_7 + 1.3e-3;
        }
        hash = mix(hash);
    }
    lanes.iter().fold(hash, |h, v| mix(h ^ v.to_bits()))
}

/// The finaliser from SplitMix64.
pub fn mix(mut x: u64) -> u64 {
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_is_repeatable_and_depends_on_the_seed() {
        assert_eq!(work(3), work(3));
        assert_ne!(work(3), work(4));
        assert_eq!(work_plain(3), work_plain(3));
        assert_ne!(work_plain(3), work_plain(4));
    }

    #[test]
    fn wrong_answers_fail_and_slowing_down_warns() {
        let steady = Live { speed: vec![10.0; 60], elapsed: 60.0, ..Default::default() };
        assert_eq!(outcome(&steady, false).status, Status::Pass);
        assert_eq!(outcome(&Live { errors: 1, ..steady.clone() }, false).status, Status::Fail);
        // Stopping early must not hide an error that was already seen.
        assert_eq!(outcome(&Live { errors: 1, ..steady.clone() }, true).status, Status::Fail);
        assert_eq!(outcome(&steady, true).status, Status::Skipped);
        let mut speed = vec![10.0; 15];
        speed.extend([3.0; 45]);
        assert_eq!(outcome(&Live { speed, ..steady }, false).status, Status::Warn);
    }
}
