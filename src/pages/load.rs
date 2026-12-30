//! The four load tests share one page: pick a length, watch it run, read the result.

use super::{Cx, Page, auto, small};
use crate::job::Job;
use crate::model::{Outcome, Status, TestId};
use crate::probe::Probe;
use crate::stress::{cpu, drive, gpu, ram};
use crate::ui;
use eframe::egui::{Color32, Ui};
use std::time::Duration;

enum Engine {
    Cpu(Job<cpu::Live, Outcome>),
    Gpu(Job<gpu::Live, Outcome>),
    Ram(Job<ram::Live, Outcome>),
    Drive(Job<drive::Live, Outcome>),
}

/// The last readings, kept so that the chart stays after the test ends.
enum Snapshot {
    Cpu(cpu::Live),
    Gpu(gpu::Live),
    Ram(ram::Live),
    Drive(drive::Live),
}

impl Engine {
    fn snapshot(&self) -> Snapshot {
        match self {
            Engine::Cpu(j) => Snapshot::Cpu(j.live()),
            Engine::Gpu(j) => Snapshot::Gpu(j.live()),
            Engine::Ram(j) => Snapshot::Ram(j.live()),
            Engine::Drive(j) => Snapshot::Drive(j.live()),
        }
    }

    fn poll(&self) -> Option<Result<Outcome, &'static str>> {
        match self {
            Engine::Cpu(j) => j.poll(),
            Engine::Gpu(j) => j.poll(),
            Engine::Ram(j) => j.poll(),
            Engine::Drive(j) => j.poll(),
        }
    }

    fn stop(&self) {
        match self {
            Engine::Cpu(j) => j.stop(),
            Engine::Gpu(j) => j.stop(),
            Engine::Ram(j) => j.stop(),
            Engine::Drive(j) => j.stop(),
        }
    }
}

pub struct Load {
    id: TestId,
    length: usize,
    engine: Option<Engine>,
    last: Option<Snapshot>,
    /// Physical drive to sample, known once the probes are in and only with admin.
    surface: Option<(u32, u64)>,
}

impl Load {
    pub fn new(id: TestId) -> Self {
        Self { id, length: 0, engine: None, last: None, surface: None }
    }

    fn lengths(&self) -> &'static [&'static str] {
        match self.id {
            TestId::Processor | TestId::Graphics => &["1 minute", "5 minutes", "15 minutes"],
            TestId::Memory => &["Quick", "Thorough"],
            _ => &[],
        }
    }
}

impl Page for Load {
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let (title, lead) = match self.id {
            TestId::Processor => (
                "Processor",
                "Runs every core flat out on sums with known answers. Listen to the fan, and feel for hot spots. Plug the charger in first.",
            ),
            TestId::Graphics => (
                "Graphics",
                "Loads each graphics chip and checks its results, then its memory. Watch for flashes or coloured blocks. Plug the charger in first.",
            ),
            TestId::Memory => (
                "Memory",
                "Fills most of the free memory with patterns and reads them back. Close other programs first, so there is more to test.",
            ),
            _ => (
                "Drive speed",
                "Writes and reads a 1 GB temporary file on the Windows drive, then deletes it. It does not touch any other file.",
            ),
        };
        ui::title(ui, title, lead);

        if let Some(engine) = &self.engine {
            self.last = Some(engine.snapshot());
            ui.ctx().request_repaint_after(Duration::from_millis(200));
            if ui::secondary(ui, "Stop").clicked() {
                engine.stop();
            }
        } else {
            ui.horizontal(|ui| {
                let names = self.lengths();
                if !names.is_empty() {
                    ui::choice(ui, names, &mut self.length);
                }
                let label = if cx.results.status(self.id).is_some() { "Run again" } else { "Start" };
                ui.add_enabled_ui(cx.busy.is_none(), |ui| {
                    if ui::primary(ui, label).clicked() {
                        self.start();
                    }
                });
            });
            if let Some(other) = cx.busy {
                small(ui, &format!("Waiting for {} to finish.", other.name()));
            }
        }
        if self.id == TestId::DriveSpeed {
            if cx.admin {
                small(ui, "With administrator rights it also reads 1500 places across the whole drive.");
            } else if self.engine.is_none() {
                small(ui, "As administrator, it can also look for unreadable places across the whole drive.");
                auto::restart_button(ui, cx);
            }
        }
        if let Some(last) = &self.last {
            ui.add_space(6.0);
            ui::panel(ui, |ui| draw(ui, last));
        }
    }

    fn start(&mut self) {
        self.last = None;
        let seconds = [60, 300, 900][self.length.min(2)];
        self.engine = Some(match self.id {
            TestId::Processor => Engine::Cpu(cpu::start(seconds)),
            TestId::Graphics => Engine::Gpu(gpu::start(seconds)),
            TestId::Memory => Engine::Ram(ram::start([2, 12][self.length.min(1)])),
            _ => Engine::Drive(drive::start(self.surface)),
        });
    }

    fn tick(&mut self, cx: &mut Cx) {
        if self.id == TestId::DriveSpeed && cx.admin && self.surface.is_none()
            && let Some(Probe::Storage(drives)) = cx.probes.get(&TestId::Storage)
        {
            self.surface = drives.iter().find(|d| !d.external && d.bytes > 0).map(|d| (d.index, d.bytes));
        }
        let Some(engine) = &self.engine else { return };
        if let Some(result) = engine.poll() {
            self.last = Some(engine.snapshot());
            self.engine = None;
            let outcome = result.unwrap_or_else(|e| Outcome::new(Status::Fail, e));
            cx.results.set(self.id, outcome);
        }
    }

    fn stop(&mut self) {
        if let Some(engine) = &self.engine {
            engine.stop();
        }
    }

    fn running(&self) -> bool {
        self.engine.is_some()
    }
}

fn draw(ui: &mut Ui, snapshot: &Snapshot) {
    let errors = |n: u64| ("Wrong answers", n.to_string());
    match snapshot {
        Snapshot::Cpu(l) => {
            progress(ui, l.elapsed / l.total.max(1.0), format!("{:.0} of {:.0} seconds", l.elapsed, l.total), l.errors);
            ui::chart(ui, &l.speed, "Speed over time, as a share of the peak. A falling line means it is overheating.", |_| "100%".into());
            let mut rows = vec![errors(l.errors)];
            if let Some(mhz) = l.reading.cpu_mhz {
                rows.push(("Clock now", format!("{:.1} GHz", mhz / 1000.0)));
            }
            rows.push(("Temperature", match l.celsius() {
                Some(c) => format!("{c:.0} °C at most"),
                None => "Not shared by this computer".into(),
            }));
            ui::rows(ui, rows);
        }
        Snapshot::Gpu(l) => {
            let which = if l.position.1 > 1 { format!(" ({} of {})", l.position.0, l.position.1) } else { String::new() };
            progress(ui, l.elapsed / l.total.max(1.0), format!("{}{which}. {}", l.name, l.stage), l.errors);
            ui::chart(ui, &l.speed, "Speed over time, as a share of the peak", |_| "100%".into());
            let mut rows = vec![errors(l.errors)];
            if let Some(c) = l.celsius {
                rows.push(("Temperature", format!("{c} °C")));
            }
            ui::rows(ui, rows);
        }
        Snapshot::Ram(l) => {
            progress(ui, l.fraction, format!("Pattern: {}", l.pattern), l.errors);
            ui::rows(ui, [
                ("Testing", format!("{:.1} GB", l.testing as f64 / (1u64 << 30) as f64)),
                ("Speed", format!("{:.0} GB/s", l.bytes_per_second / 1e9)),
                errors(l.errors),
            ]);
        }
        Snapshot::Drive(l) => {
            progress(ui, l.fraction, l.stage.into(), l.samples_bad as u64);
            let speed = |v: Option<f32>| v.map_or("Not yet".to_owned(), |v| format!("{v:.0} MB/s"));
            ui::rows(ui, [
                ("Writing", speed(l.write_mbs)),
                ("Reading", speed(l.read_mbs)),
                ("Small random reads", speed(l.random_mbs)),
            ]);
            if l.samples_done > 0 {
                let text = format!("{} read, {} failed, {} slow", l.samples_done, l.samples_bad, l.samples_slow);
                ui::rows(ui, [("Whole drive", text)]);
            }
        }
    }
}

fn progress(ui: &mut Ui, fraction: f32, text: String, errors: u64) {
    let color: Color32 = if errors > 0 { ui::c().fail } else { ui::c().accent };
    ui::label(ui, &text);
    ui::bar(ui, fraction, color);
}
