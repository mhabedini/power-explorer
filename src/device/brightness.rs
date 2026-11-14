//! Sweeps the built-in screen's backlight down and back up.

use crate::job::Job;
use crate::probe::wmi::{RowExt, Wmi};
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// The current level, or `None` when Windows cannot control this screen.
pub fn current() -> Option<u8> {
    let w = Wmi::open("ROOT\\WMI")?;
    let row = w.first("SELECT CurrentBrightness FROM WmiMonitorBrightness WHERE Active = TRUE");
    row.num("CurrentBrightness").map(|v| v as u8)
}

/// Live value is the level being shown.
pub fn sweep() -> Job<u8, Result<(), String>> {
    Job::start(|progress| {
        let start = current().ok_or("Windows cannot control this screen's brightness.")?;
        let w = Wmi::open("ROOT\\WMI").ok_or("The brightness control did not answer.")?;
        let path = w
            .first("SELECT * FROM WmiMonitorBrightnessMethods WHERE Active = TRUE")
            .text("__Path");
        let down = (0..=10).rev().map(|n| n * 10);
        let up = (0..=10).map(|n| n * 10);
        let mut result = Ok(());
        for level in down.chain(up) {
            if progress.stopped() {
                break;
            }
            progress.update(|l| *l = level);
            if let Err(e) = set(&w, &path, level) {
                result = Err(e);
                break;
            }
            std::thread::sleep(Duration::from_millis(220));
        }
        set(&w, &path, start).and(result)
    })
}

#[allow(non_snake_case)]
fn set(w: &Wmi, path: &str, level: u8) -> Result<(), String> {
    #[derive(Serialize)]
    struct Input {
        Timeout: u32,
        Brightness: u8,
    }
    #[derive(Deserialize)]
    struct WmiMonitorBrightnessMethods;
    w.connection()
        .exec_instance_method::<WmiMonitorBrightnessMethods, ()>(
            path,
            "WmiSetBrightness",
            Input { Timeout: 0, Brightness: level },
        )
        .map_err(|e| format!("Brightness did not change: {e}"))
}
