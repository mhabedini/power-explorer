//! Wi-Fi and Bluetooth.

use super::{Cx, Evidence, Page, small};
use crate::device::wireless::{Scan, scan};
use crate::job::Job;
use crate::model::{Status, TestId};
use crate::ui;
use crate::win::shell_open;
use eframe::egui::{self, Ui};

#[derive(Default)]
pub struct Wireless {
    job: Option<Job<Scan, Scan>>,
    scan: Option<Scan>,
}

impl Page for Wireless {
    fn show(&mut self, ui: &mut Ui, _cx: &mut Cx) {
        ui::title(
            ui,
            "Wi-Fi and Bluetooth",
            "Scans for both, which proves that the adapter and its antennas work. It does not connect to anything.",
        );
        if let Some(job) = &self.job {
            ui::working(ui, job.live().stage);
            ui.ctx().request_repaint();
        } else if ui::secondary(ui, "Scan again").clicked() {
            self.job = Some(scan());
        }
        // Back from the settings of Windows, where location access may be on by now.
        let returned = ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::WindowFocused(true))));
        if returned && self.scan.as_ref().is_some_and(|s| s.blocked) {
            self.start();
        }
        let Some(s) = &self.scan else { return };
        if s.blocked {
            ui::notice(ui, Status::Warn, "Windows 11 only shows networks when location access is on. Turn it on for desktop apps, then scan again.");
            if ui::secondary(ui, "Open location settings").clicked() {
                let _ = shell_open("ms-settings:privacy-location");
            }
        }
        ui::panel(ui, |ui| {
            let bluetooth = match (s.bluetooth, s.nearby) {
                (false, _) => "Off or missing".to_owned(),
                (true, n) => format!("On, {n} devices nearby"),
            };
            let networks = match s.networks.len() {
                0 => "None".into(),
                n => format!("{n} ({})", s.bands()),
            };
            ui::rows(
                ui,
                [
                    ("Wi-Fi adapter", s.adapter.clone().unwrap_or_else(|| "Not found".into())),
                    ("Networks seen", networks),
                    ("Bluetooth", bluetooth),
                ],
            );
        });
        if !s.networks.is_empty() {
            ui::section(ui, "Strongest networks");
            small(ui, "Compare with a phone in the same spot. Closer to zero is stronger, and below -80 is weak.");
            ui::panel(ui, |ui| {
                ui::rows(
                    ui,
                    s.networks.iter().filter(|n| !n.name.is_empty()).take(6).map(|n| {
                        (n.name.clone(), format!("{} dBm, {}", n.dbm, n.band))
                    }),
                );
            });
        }
    }

    fn enter(&mut self, _ctx: &egui::Context) {
        if self.scan.is_none() {
            self.start();
        }
    }

    fn start(&mut self) {
        if self.job.is_none() {
            self.job = Some(scan());
        }
    }

    fn running(&self) -> bool {
        self.job.is_some()
    }

    fn tick(&mut self, cx: &mut Cx) {
        if let Some(result) = self.job.as_ref().and_then(Job::poll) {
            self.job = None;
            match result {
                Ok(s) => {
                    if !cx.results.by_hand.contains(&TestId::Wireless) {
                        cx.results.set(TestId::Wireless, s.outcome());
                    }
                    self.scan = Some(s);
                }
                Err(e) => cx.results.offer(TestId::Wireless, Err(e.into())),
            }
        }
    }

    fn evidence(&self) -> Option<Evidence> {
        let found = self.scan.as_ref().map(Scan::outcome);
        Some(Evidence {
            tried: found.is_some() && self.job.is_none(),
            good: match &found {
                Some(o) if o.status == Status::Pass => o.summary.clone(),
                _ => "The buyer is happy with Wi-Fi and Bluetooth.".into(),
            },
            problems: Vec::new(),
            details: found.map(|o| o.details).unwrap_or_default(),
        })
    }
}
