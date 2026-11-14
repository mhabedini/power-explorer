//! Speed of the system drive, and a read sample across the whole surface.

use super::cpu::mix;
use crate::job::{Job, Progress};
use crate::model::{Findings, Outcome, Status};
use std::fs::{File, OpenOptions};
use std::os::windows::fs::{FileExt, OpenOptionsExt};
use std::time::{Duration, Instant};
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_DELETE_ON_CLOSE, FILE_FLAG_NO_BUFFERING,
};

const MIB: u64 = 1 << 20;
const BLOCK: u64 = 4 * MIB;
const FILE_SIZE: u64 = 1024 * MIB;

#[derive(Clone, Default)]
pub struct Live {
    pub stage: &'static str,
    pub fraction: f32,
    pub write_mbs: Option<f32>,
    pub read_mbs: Option<f32>,
    pub random_mbs: Option<f32>,
    pub samples_bad: u32,
    pub samples_slow: u32,
    pub samples_done: u32,
}

/// Unbuffered access needs memory aligned to the sector size.
#[repr(C, align(4096))]
#[derive(Clone, Copy)]
struct Page([u8; 4096]);
unsafe impl bytemuck::Zeroable for Page {}
unsafe impl bytemuck::Pod for Page {}

fn aligned(bytes: u64) -> Vec<Page> {
    vec![Page([0; 4096]); bytes as usize / 4096]
}

/// `surface` is the physical drive to sample (index, size), which needs admin.
pub fn start(surface: Option<(u32, u64)>) -> Job<Live, Outcome> {
    Job::start(move |progress: &Progress<Live>| {
        if let Err(e) = speed(progress) {
            return Outcome::new(Status::Warn, format!("The speed test could not finish: {e}."));
        }
        if let Some((index, bytes)) = surface.filter(|_| !progress.stopped()) {
            sample(progress, index, bytes);
        }
        let mut live = Live::default();
        progress.update(|l| live = l.clone());
        outcome(&live, progress.stopped())
    })
}

fn speed(progress: &Progress<Live>) -> std::io::Result<()> {
    let path = std::env::temp_dir().join(format!("windows-toolbox-{}.tmp", std::process::id()));
    // Delete-on-close cleans up even if the program is killed.
    let flags = FILE_FLAG_NO_BUFFERING | FILE_FLAG_DELETE_ON_CLOSE;
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .custom_flags(flags.0)
        .open(path)?;

    let mut block = aligned(BLOCK);
    // Random content, because some SSD controllers compress and would look faster.
    for (i, word) in bytemuck::cast_slice_mut::<Page, u64>(&mut block).iter_mut().enumerate() {
        *word = mix(i as u64 + 1);
    }
    let write = sequential(progress, "Writing", |at| {
        file.seek_write(bytemuck::cast_slice(&block), at).map(|_| ())
    })?;
    progress.update(|l| l.write_mbs = write);
    let read = sequential(progress, "Reading", |at| {
        file.seek_read(bytemuck::cast_slice_mut(&mut block), at).map(|_| ())
    })?;
    progress.update(|l| l.read_mbs = read);
    let random = random_reads(progress, &file)?;
    progress.update(|l| l.random_mbs = random);
    Ok(())
}

/// Runs `step` over the whole file and returns MB/s, or `None` when stopped.
fn sequential(
    progress: &Progress<Live>,
    stage: &'static str,
    mut step: impl FnMut(u64) -> std::io::Result<()>,
) -> std::io::Result<Option<f32>> {
    let begin = Instant::now();
    for at in (0..FILE_SIZE).step_by(BLOCK as usize) {
        if progress.stopped() {
            return Ok(None);
        }
        step(at)?;
        progress.update(|l| {
            l.stage = stage;
            l.fraction = (at + BLOCK) as f32 / FILE_SIZE as f32;
        });
    }
    Ok(Some(FILE_SIZE as f32 / 1e6 / begin.elapsed().as_secs_f32()))
}

fn random_reads(progress: &Progress<Live>, file: &File) -> std::io::Result<Option<f32>> {
    const LENGTH: Duration = Duration::from_secs(4);
    let mut page = aligned(4096);
    let begin = Instant::now();
    let mut count = 0u64;
    while begin.elapsed() < LENGTH {
        if progress.stopped() {
            return Ok(None);
        }
        let at = mix(count + 1) % (FILE_SIZE / 4096) * 4096;
        file.seek_read(bytemuck::cast_slice_mut(&mut page), at)?;
        count += 1;
        if count.is_multiple_of(64) {
            progress.update(|l| {
                l.stage = "Small random reads";
                l.fraction = begin.elapsed().as_secs_f32() / LENGTH.as_secs_f32();
            });
        }
    }
    Ok(Some(count as f32 * 4096.0 / 1e6 / begin.elapsed().as_secs_f32()))
}

/// Reads 1500 evenly spaced megabytes. Read-only, and catches large damaged areas.
fn sample(progress: &Progress<Live>, index: u32, bytes: u64) {
    const SAMPLES: u64 = 1500;
    let Ok(disk) = OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_NO_BUFFERING.0)
        .open(format!(r"\\.\PhysicalDrive{index}"))
    else {
        return;
    };
    let mut block = aligned(MIB);
    for i in 0..SAMPLES {
        if progress.stopped() {
            return;
        }
        let at = (bytes.saturating_sub(MIB) / SAMPLES * i) / MIB * MIB;
        let begin = Instant::now();
        let failed = disk.seek_read(bytemuck::cast_slice_mut(&mut block), at).is_err();
        let slow = begin.elapsed() > Duration::from_millis(700);
        progress.update(|l| {
            l.stage = "Sampling the whole drive";
            l.fraction = (i + 1) as f32 / SAMPLES as f32;
            l.samples_done += 1;
            l.samples_bad += failed as u32;
            l.samples_slow += (slow && !failed) as u32;
        });
    }
}

fn outcome(live: &Live, stopped: bool) -> Outcome {
    let mut f = Findings::default();
    if live.samples_bad > 0 {
        f.fail(format!("{} places on the drive could not be read. Replace it.", live.samples_bad));
    }
    if live.samples_slow > 5 {
        f.warn(format!(
            "{} places on the drive were very slow to read, an early sign of wear.",
            live.samples_slow
        ));
    }
    let read = live.read_mbs.unwrap_or(0.0);
    if live.read_mbs.is_some() && read < 300.0 {
        f.warn(format!("The drive reads at only {read:.0} MB/s. A faster SSD would help a lot."));
    }
    let mut o = if stopped && live.samples_bad == 0 {
        Outcome::new(Status::Skipped, "Drive speed test was stopped early.")
    } else {
        f.outcome(format!("The drive reads at {read:.0} MB/s."))
    };
    for (name, value) in [
        ("Reading", live.read_mbs),
        ("Writing", live.write_mbs),
        ("Small random reads", live.random_mbs),
    ] {
        if let Some(v) = value {
            o = o.detail(name, format!("{v:.0} MB/s"));
        }
    }
    if live.samples_done > 0 {
        let text = format!(
            "{} read, {} failed, {} slow",
            live.samples_done, live.samples_bad, live.samples_slow
        );
        o = o.detail("Whole-drive sample", text);
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unreadable_places_fail_even_when_stopped() {
        let fast = Live { read_mbs: Some(3000.0), samples_done: 10, ..Default::default() };
        assert_eq!(outcome(&fast, false).status, Status::Pass);
        assert_eq!(outcome(&fast, true).status, Status::Skipped);
        let bad = Live { samples_bad: 1, ..fast.clone() };
        assert_eq!(outcome(&bad, true).status, Status::Fail);
        let slow = Live { read_mbs: Some(90.0), ..fast };
        assert_eq!(outcome(&slow, false).status, Status::Warn);
    }
}
