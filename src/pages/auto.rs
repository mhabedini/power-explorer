//! Pages for the checks that run by themselves at the start.

use super::{Command, Cx, Page, small};
use crate::job::{Job, Progress};
use crate::model::{Outcome, Status, TestId};
use crate::probe::{Probe, battery, storage};
use crate::ui;
use crate::win::on_charger;
use eframe::egui::Ui;
use std::time::{Duration, Instant};

fn waiting(ui: &mut Ui) {
    ui::working(ui, "Reading from Windows. Some computers take up to a minute.");
}

pub struct Specs;

impl Page for Specs {
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx) {
        ui::title(ui, "Specs", "What is inside this computer. If you want to buy it, check it against what the seller promised.");
        let Some(Probe::Specs(s)) = cx.probes.get(&TestId::Specs) else { return waiting(ui) };
        ui::panel(ui, |ui| ui::rows(ui, s.rows()));
        if !s.faulty_devices.is_empty() {
            ui::section(ui, "Parts Windows cannot use");
            ui::panel(ui, |ui| {
                ui::rows(
                    ui,
                    s.faulty_devices.iter().map(|(name, code)| {
                        let why = match code {
                            28 => "No driver installed".to_owned(),
                            10 => "Did not start (code 10)".to_owned(),
                            43 => "Reported a hardware fault (code 43)".to_owned(),
                            c => format!("Problem code {c}"),
                        };
                        (name.as_str(), why)
                    }),
                );
            });
        }
    }
}

pub struct Storage;

impl Page for Storage {
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx) {
        ui::title(
            ui,
            "Drive health",
            "Each drive keeps its own record of wear and errors. Hours powered on also hint at the computer's real age.",
        );
        let Some(Probe::Storage(drives)) = cx.probes.get(&TestId::Storage) else {
            return waiting(ui);
        };
        for d in drives {
            ui::panel(ui, |ui| {
                ui::strong(ui, &d.model);
                let kind = if d.external {
                    "external drive, not judged"
                } else if d.spinning {
                    "hard disk"
                } else {
                    "SSD"
                };
                let drive = format!("{} {}", storage::size(d.bytes), d.bus);
                small(ui, &format!("{drive}, {kind}, serial {}", d.serial));
                ui.add_space(4.0);
                if let Some(h) = &d.health {
                    if let Some(wear) = h.wear {
                        let left = 100u32.saturating_sub(wear);
                        small(ui, &format!("Rated life left: {left}%"));
                        let color = if left > 40 { ui::c().pass } else { ui::c().warn };
                        ui::bar(ui, left as f32 / 100.0, color);
                    }
                    ui::rows(ui, storage::health_rows(d));
                } else if d.needs_admin {
                    ui::label(ui, "This drive only shows its health to an administrator.");
                }
            });
        }
        if !cx.admin && drives.iter().any(|d| d.needs_admin) {
            restart_button(ui, cx);
        }
    }
}

pub fn restart_button(ui: &mut Ui, cx: &mut Cx) {
    if ui::secondary(ui, "Restart as administrator").clicked() {
        cx.commands.push(Command::RestartAsAdmin);
    }
    small(ui, "Your results so far are kept.");
}

pub struct Ownership;

impl Page for Ownership {
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx) {
        ui::title(
            ui,
            "Ownership",
            "A laptop that still belongs to a company can lock itself after you pay. No repair shop can undo that.",
        );
        let Some(Probe::Ownership(o)) = cx.probes.get(&TestId::Ownership) else {
            return waiting(ui);
        };
        ui::panel(ui, |ui| ui::rows(ui, o.rows()));
        ui::section(ui, "What Windows cannot show");
        ui::paragraph(
            ui,
            "If the seller reinstalled Windows, a company registration can be hidden until the next reset. \
             For a business model, ask for the invoice, and check with the maker's support that the serial \
             number is not reported stolen. A BIOS password is covered under Body.",
        );
    }
}

// --- Battery ---

#[derive(Clone, Default)]
struct DrainLive {
    /// (seconds since start, charge in mWh, percent)
    samples: Vec<(f32, u32, f32)>,
    unplugged: bool,
}

#[derive(Default)]
pub struct BatteryPage {
    live: Vec<battery::Battery>,
    read_at: Option<Instant>,
    drain: Option<Job<DrainLive, Outcome>>,
}

const DRAIN_SECONDS: f32 = 300.0;

impl Page for BatteryPage {
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx) {
        ui::title(
            ui,
            "Battery",
            "Every battery loses capacity with age. This compares what it holds now with what it held when new.",
        );
        if !cx.probes.contains_key(&TestId::Battery) {
            return waiting(ui);
        }
        if self.read_at.is_none_or(|t| t.elapsed() > Duration::from_secs(2)) {
            self.live = battery::read();
            self.read_at = Some(Instant::now());
        }
        ui.ctx().request_repaint_after(Duration::from_secs(1));
        if self.live.is_empty() {
            ui::panel(ui, |ui| {
                ui::label(ui, "Windows sees no battery.");
            });
            return;
        }
        for b in &self.live {
            ui::panel(ui, |ui| {
                if let Some(h) = b.health() {
                    let color = match h {
                        h if h < 50.0 => ui::c().fail,
                        h if h < 75.0 => ui::c().warn,
                        _ => ui::c().pass,
                    };
                    ui::label(ui, &format!("Holds {:.0}% of its original charge", h.min(100.0)));
                    ui::bar(ui, h / 100.0, color);
                }
                ui::rows(ui, battery_rows(b));
            });
        }
        ui::section(ui, "Drain test");
        ui::paragraph(
            ui,
            "A worn battery can claim a full charge and still collapse. Unplug the charger and let this \
             run for five minutes. You can do other checks meanwhile.",
        );
        match &self.drain {
            Some(job) => {
                let live = job.live();
                let seconds = live.samples.last().map_or(0.0, |s| s.0);
                let text = if live.unplugged {
                    format!("Draining, {:.0} of {DRAIN_SECONDS:.0} seconds", seconds)
                } else {
                    "Unplug the charger to begin".into()
                };
                ui::label(ui, &text);
                ui::bar(ui, seconds / DRAIN_SECONDS, ui::c().accent);
                if ui::secondary(ui, "Stop").clicked() {
                    self.drain = None;
                }
            }
            None => {
                if ui::secondary(ui, "Start the drain test").clicked() {
                    self.drain = Some(Job::start(drain));
                }
            }
        }
    }

    fn tick(&mut self, cx: &mut Cx) {
        let Some(result) = self.drain.as_ref().and_then(Job::poll) else { return };
        self.drain = None;
        let Ok(drained) = result else { return };
        // Keeps the capacity finding, and lets the drain test make it worse but not better.
        let merged = match cx.results.outcomes.remove(&TestId::Battery) {
            None => drained,
            Some(mut first) => {
                let rank = |s| match s {
                    Status::Fail => 2,
                    Status::Warn => 1,
                    _ => 0,
                };
                if rank(drained.status) > rank(first.status) {
                    first.status = drained.status;
                }
                first.details.retain(|(k, _)| !k.starts_with("Drain"));
                first.details.extend(drained.details);
                first.summary = format!("{} {}", first.summary, drained.summary);
                first
            }
        };
        cx.results.set(TestId::Battery, merged);
    }
}

fn battery_rows(b: &battery::Battery) -> Vec<(&'static str, String)> {
    let mut rows = vec![
        ("Original capacity", battery::capacity(b, b.designed_mwh)),
        ("Capacity now", battery::capacity(b, b.full_mwh)),
        ("Charge cycles", battery::cycles(b)),
        ("Made by", format!("{} {} {}", b.maker, b.name, b.chemistry).trim().to_owned()),
    ];
    if let Some(p) = b.percent() {
        let doing = match (b.live.charging, b.live.discharging) {
            (true, _) => "charging",
            (_, true) => "draining",
            _ => "idle",
        };
        rows.push(("Right now", format!("{p:.0}%, {doing}")));
    }
    if let Some(mw) = b.live.milliwatts.filter(|w| *w != 0 && !b.relative_units) {
        rows.push(("Power", format!("{:.1} W", mw.abs() as f32 / 1000.0)));
    }
    if let Some(mv) = b.live.millivolts {
        rows.push(("Voltage", format!("{:.2} V", mv as f32 / 1000.0)));
    }
    rows
}

fn drain(progress: &Progress<DrainLive>) -> Outcome {
    while on_charger() != Some(false) {
        if progress.stopped() {
            return Outcome::new(Status::Skipped, "");
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    progress.update(|l| l.unplugged = true);
    let begin = Instant::now();
    let mut samples = Vec::new();
    while begin.elapsed().as_secs_f32() < DRAIN_SECONDS && !progress.stopped() {
        if on_charger() == Some(true) {
            break;
        }
        let packs = battery::read();
        let charge: u32 = packs.iter().filter_map(|b| b.live.charge_mwh).sum();
        let full: u32 = packs.iter().map(|b| b.full_mwh).sum();
        let percent = charge as f32 / full.max(1) as f32 * 100.0;
        samples.push((begin.elapsed().as_secs_f32(), charge, percent));
        progress.update(|l| l.samples = samples.clone());
        std::thread::sleep(Duration::from_secs(5));
    }
    judge_drain(&samples)
}

fn judge_drain(samples: &[(f32, u32, f32)]) -> Outcome {
    let (Some(first), Some(last)) = (samples.first(), samples.last()) else {
        return Outcome::new(Status::Warn, "The drain test got no readings.");
    };
    let minutes = (last.0 - first.0) / 60.0;
    if minutes < 2.0 {
        return Outcome::new(Status::Warn, "The drain test was too short to judge.");
    }
    let fastest_drop =
        samples.windows(2).map(|w| w[0].2 - w[1].2).fold(0.0, f32::max);
    let lost = first.2 - last.2;
    let result = if fastest_drop >= 5.0 {
        Outcome::new(
            Status::Fail,
            format!("In the drain test the charge fell {fastest_drop:.0}% in one step, so a cell is failing."),
        )
    } else if lost <= 0.05 {
        Outcome::new(Status::Pass, "The drain test saw no measurable drop.")
    } else {
        let hours = 100.0 / (lost / minutes) / 60.0;
        Outcome::new(Status::Pass, format!("At this load a full charge lasts about {hours:.1} hours."))
    };
    result.detail("Drain test", format!("{lost:.1}% in {minutes:.1} minutes"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drain_results() {
        let steady: Vec<_> = (0..=60).map(|i| (i as f32 * 5.0, 0, 80.0 - i as f32 * 0.04)).collect();
        let o = judge_drain(&steady);
        assert_eq!(o.status, Status::Pass);
        assert!(o.summary.contains("3.5 hours"), "{}", o.summary);
        let mut collapse = steady.clone();
        collapse.push((305.0, 0, 40.0));
        assert_eq!(judge_drain(&collapse).status, Status::Fail);
        assert_eq!(judge_drain(&steady[..5]).status, Status::Warn);
        assert_eq!(judge_drain(&[]).status, Status::Warn);
    }
}
