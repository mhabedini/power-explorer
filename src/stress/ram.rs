//! Writes patterns across most of the free memory, then reads every word back.

use super::cpu::mix;
use super::{threads, yield_to_ui};
use crate::job::{Job, Progress};
use crate::model::{Outcome, Status};
use crate::win::memory;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;

const GIB: u64 = 1 << 30;
const CHUNK_WORDS: usize = (64 << 20) / 8;

#[derive(Clone, Default)]
pub struct Live {
    pub testing: u64,
    pub fraction: f32,
    pub pattern: &'static str,
    pub errors: u64,
    pub bytes_per_second: f32,
}

#[derive(Clone, Copy)]
enum Pattern {
    /// The same word everywhere.
    Solid(u64),
    /// Each word holds a hash of its own position, which exposes crossed address lines.
    Address(u64),
}

const PATTERNS: [(&str, Pattern); 8] = [
    ("all zeros", Pattern::Solid(0)),
    ("all ones", Pattern::Solid(!0)),
    ("checkerboard", Pattern::Solid(0xAAAA_AAAA_AAAA_AAAA)),
    ("inverse checkerboard", Pattern::Solid(0x5555_5555_5555_5555)),
    ("paired bits", Pattern::Solid(0xCCCC_CCCC_CCCC_CCCC)),
    ("inverse paired bits", Pattern::Solid(0x3333_3333_3333_3333)),
    ("address hash", Pattern::Address(0)),
    ("inverse address hash", Pattern::Address(!0)),
];

pub fn start(rounds: u32) -> Job<Live, Outcome> {
    Job::start(move |progress: &Progress<Live>| {
        let (total, free) = memory();
        // Leave enough that Windows does not start swapping to disk.
        let target = (free / 10 * 7).min(free.saturating_sub(GIB + GIB / 2));
        let mut chunks: Vec<Vec<u64>> = Vec::new();
        while ((chunks.len() + 1) * CHUNK_WORDS * 8) as u64 <= target && !progress.stopped() {
            let mut chunk = Vec::new();
            if chunk.try_reserve_exact(CHUNK_WORDS).is_err() {
                break;
            }
            chunk.resize(CHUNK_WORDS, 0u64);
            chunks.push(chunk);
        }
        let testing = (chunks.len() * CHUNK_WORDS * 8) as u64;
        if progress.stopped() {
            return finish(testing, total, 0, true);
        }
        if testing < GIB / 4 {
            return Outcome::new(
                Status::Warn,
                "Too little free memory to test. Close other programs and try again.",
            );
        }
        progress.update(|l| l.testing = testing);

        let mut errors = 0;
        let phases = (rounds as usize * PATTERNS.len() * 2) as f32;
        let mut phase = 0;
        for round in 0..rounds as u64 {
            for (name, pattern) in PATTERNS {
                let pattern = match pattern {
                    Pattern::Address(x) => Pattern::Address(x ^ mix(round + 1)),
                    solid => solid,
                };
                // Everything is written before anything is read, so the data has to leave
                // the processor's cache and sit in the memory chips.
                for verify in [false, true] {
                    if progress.stopped() {
                        return finish(testing, total, errors, true);
                    }
                    let begin = Instant::now();
                    errors += run_phase(&mut chunks, pattern, verify);
                    phase += 1;
                    let speed = testing as f32 / begin.elapsed().as_secs_f32().max(1e-6);
                    progress.update(|l| {
                        l.pattern = name;
                        l.errors = errors;
                        l.fraction = phase as f32 / phases;
                        l.bytes_per_second = speed;
                    });
                }
            }
        }
        finish(testing, total, errors, false)
    })
}

fn run_phase(chunks: &mut [Vec<u64>], pattern: Pattern, verify: bool) -> u64 {
    let errors = AtomicU64::new(0);
    let share = chunks.len().div_ceil(threads().min(8));
    std::thread::scope(|scope| {
        for (group, part) in chunks.chunks_mut(share).enumerate() {
            let errors = &errors;
            scope.spawn(move || {
                yield_to_ui();
                for (i, chunk) in part.iter_mut().enumerate() {
                    let base = ((group * share + i) * CHUNK_WORDS) as u64;
                    if verify {
                        errors.fetch_add(check(chunk, pattern, base), Relaxed);
                    } else {
                        fill(chunk, pattern, base);
                    }
                }
            });
        }
    });
    errors.into_inner()
}

#[inline(never)]
fn fill(words: &mut [u64], pattern: Pattern, base: u64) {
    match pattern {
        Pattern::Solid(v) => words.fill(v),
        Pattern::Address(x) => {
            for (i, w) in words.iter_mut().enumerate() {
                *w = mix(base + i as u64) ^ x;
            }
        }
    }
}

#[inline(never)]
fn check(words: &[u64], pattern: Pattern, base: u64) -> u64 {
    match pattern {
        Pattern::Solid(v) => words.iter().map(|w| (*w != v) as u64).sum(),
        Pattern::Address(x) => words
            .iter()
            .enumerate()
            .map(|(i, w)| (*w != mix(base + i as u64) ^ x) as u64)
            .sum(),
    }
}

fn finish(testing: u64, total: u64, errors: u64, stopped: bool) -> Outcome {
    let gb = |b: u64| b as f64 / GIB as f64;
    let share = format!("{:.1} of {:.0} GB", gb(testing), gb(total));
    let outcome = if errors > 0 {
        Outcome::new(
            Status::Fail,
            format!("Memory returned {errors} wrong values. It will corrupt files and crash."),
        )
    } else if stopped {
        Outcome::new(Status::Skipped, "Memory test was stopped early.")
    } else if testing < total / 2 {
        Outcome::new(
            Status::Warn,
            format!("No errors, but only {share} was free to test. Close programs or restart, then run it again."),
        )
    } else {
        Outcome::new(Status::Pass, format!("No errors in {share} of memory."))
    };
    outcome.detail("Memory tested", share).detail("Wrong values", errors.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flipped_bit_is_found_by_every_pattern() {
        for (name, pattern) in PATTERNS {
            let mut words = vec![0u64; 4096];
            fill(&mut words, pattern, 77);
            assert_eq!(check(&words, pattern, 77), 0, "{name}");
            words[1234] ^= 1 << 40;
            assert_eq!(check(&words, pattern, 77), 1, "{name}");
        }
    }

    #[test]
    fn a_small_share_is_not_a_pass() {
        assert_eq!(finish(2 * GIB, 32 * GIB, 0, false).status, Status::Warn);
        assert_eq!(finish(20 * GIB, 32 * GIB, 0, false).status, Status::Pass);
        assert_eq!(finish(2 * GIB, 32 * GIB, 1, true).status, Status::Fail);
    }

    #[test]
    fn the_address_pattern_notices_swapped_chunks() {
        let mut words = vec![0u64; 64];
        fill(&mut words, Pattern::Address(0), 0);
        assert_eq!(check(&words, Pattern::Address(0), 64), 64);
    }
}
