//! Tests that push one part hard and check that its answers stay correct.

pub mod cpu;
pub mod drive;
pub mod gpu;
pub mod ram;

use windows::Win32::System::Threading::{
    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
};

/// Load threads run just below normal priority, so the window and its Stop button respond.
fn yield_to_ui() {
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
}

fn threads() -> usize {
    std::thread::available_parallelism().map_or(4, |n| n.get())
}

/// Speed at the end of a run as a share of its early peak, from one sample per second.
fn sustained(speed: &[f32]) -> Option<f32> {
    if speed.len() < 12 {
        return None;
    }
    let mean = |s: &[f32]| s.iter().sum::<f32>() / s.len() as f32;
    // Averages of three seconds, so one lucky sample does not set the peak.
    let peak = speed[..speed.len().min(20)].windows(3).map(mean).fold(0.0, f32::max);
    let end = mean(&speed[speed.len() - speed.len() / 4..]);
    (peak > 0.0).then(|| (end / peak).min(1.0))
}

#[cfg(test)]
mod tests {
    use super::sustained;

    #[test]
    fn sustained_compares_the_end_with_the_peak() {
        assert_eq!(sustained(&[1.0; 5]), None);
        assert_eq!(sustained(&[10.0; 60]), Some(1.0));
        let mut dropping = vec![10.0; 15];
        dropping.extend([4.0; 45]);
        assert!((sustained(&dropping).unwrap() - 0.4).abs() < 0.01);
    }
}
