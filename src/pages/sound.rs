//! Speakers and microphone.

use super::{Cx, Evidence, Faults, Page, small};
use crate::device::audio::{self, Player, Recorder, Sound};
use crate::device::listen;
use crate::job::Job;
use crate::model::{Status, TestId};
use crate::ui;
use crate::win::shell_open;
use eframe::egui::Ui;
use std::time::{Duration, Instant};

/// Keeps an eye on whether sound goes to, or comes from, something outside the laptop.
#[derive(Default)]
struct Outside {
    name: Option<String>,
    looked: Option<Instant>,
    job: Option<Job<(), Option<String>>>,
}

impl Outside {
    fn watch(&mut self, ui: &Ui, look: fn() -> Option<Option<String>>) -> Option<&str> {
        if let Some(result) = self.job.as_ref().and_then(Job::poll) {
            self.name = result.ok().flatten();
            self.job = None;
        }
        if self.job.is_none() && self.looked.is_none_or(|t| t.elapsed() > Duration::from_secs(2)) {
            self.looked = Some(Instant::now());
            self.job = Some(Job::start(move |_| look().flatten()));
        }
        ui.ctx().request_repaint_after(Duration::from_millis(500));
        self.name.as_deref()
    }
}

const SPEAKER_FAULTS: [&str; 3] = [
    "One side is silent or much quieter",
    "Buzzing, rattling or crackling",
    "Sound came from the wrong side",
];

#[derive(Default)]
pub struct Speakers {
    player: Option<(Sound, Player)>,
    played: Vec<Sound>,
    error: Option<String>,
    faults: Faults,
    /// Plays tones and lets the microphone judge them.
    listen: Option<Job<listen::Live, listen::Report>>,
    outside: Outside,
}

impl Drop for Speakers {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Page for Speakers {
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx) {
        ui::title(
            ui,
            "Speakers",
            "Turn the volume to about half. Unplug headphones and turn off Bluetooth headsets, or you will test those instead.",
        );
        if self.player.as_ref().is_some_and(|(_, p)| p.finished()) {
            self.player = None;
        }
        if let Some(job) = &self.listen {
            ui::label(ui, "The microphone is listening for tones from each side. Keep quiet for a few seconds.");
            ui::bar(ui, job.live().fraction, ui::c().accent);
            ui.ctx().request_repaint();
            return;
        }
        if let Some(name) = self.outside.watch(ui, audio::external_output) {
            let text = format!("Sound goes to {name}, not to the laptop's own speakers. Disconnect it, then test again.");
            if cx.results.open.get(&TestId::Speakers) != Some(&text) {
                ui::notice(ui, Status::Warn, &text);
            }
        }
        ui.horizontal_wrapped(|ui| {
            for (sound, label) in [
                (Sound::Left, "Play on the left"),
                (Sound::Right, "Play on the right"),
                (Sound::Sweep, "Play low to high"),
            ] {
                let done = self.played.contains(&sound);
                let button =
                    if done { ui::secondary(ui, label) } else { ui::primary(ui, label) };
                if button.clicked() {
                    self.player = None; // Stops the old sound before the new one starts.
                    match Player::sound(sound) {
                        Ok(p) => {
                            self.player = Some((sound, p));
                            self.played.push(sound);
                            self.error = None;
                        }
                        Err(e) => self.error = Some(e),
                    }
                }
            }
            ui.add_enabled_ui(cx.busy.is_none(), |ui| {
                if ui::secondary(ui, "Let the microphone listen").clicked() {
                    cx.results.forget(TestId::Speakers);
                    // The same tones test the microphone too.
                    if cx.results.status(TestId::Microphone) != Some(Status::Pass) {
                        cx.results.forget(TestId::Microphone);
                    }
                    self.start();
                }
            });
        });
        if let Some((_, p)) = &self.player {
            small(ui, &format!("Playing on {}", p.device));
            ui::bar(ui, p.progress(), ui::c().accent);
            ui.ctx().request_repaint();
        }
        if let Some(e) = &self.error {
            ui::notice(ui, Status::Fail, e);
        }
        small(ui, "The last one slides from a deep hum to a thin whistle over eight seconds. It should stay smooth.");
        ui::section(ui, "Tick what you heard");
        self.faults.show(ui, &SPEAKER_FAULTS);
    }

    fn start(&mut self) {
        self.player = None;
        self.listen = Some(listen::start());
    }

    /// Waits for the self-test, which may have changed the volume, to put that back.
    fn stop(&mut self) {
        if let Some(job) = self.listen.take() {
            job.stop();
            job.wait();
        }
    }

    fn running(&self) -> bool {
        self.listen.is_some()
    }

    fn tick(&mut self, cx: &mut Cx) {
        let Some(result) = self.listen.as_ref().and_then(Job::poll) else { return };
        self.listen = None;
        let (speakers, microphone) = match result {
            Ok(r) => (r.speakers, r.microphone),
            Err(e) => (Err(e.into()), Err(e.into())),
        };
        cx.results.offer(TestId::Speakers, speakers);
        cx.results.offer(TestId::Microphone, microphone);
    }

    fn leave(&mut self) {
        self.player = None;
    }

    fn evidence(&self) -> Option<Evidence> {
        let mut problems = self.faults.ticked(&SPEAKER_FAULTS);
        problems.extend(self.error.clone());
        let all = [Sound::Left, Sound::Right, Sound::Sweep].iter().all(|s| self.played.contains(s));
        Some(Evidence {
            tried: all,
            good: if all {
                "Both speakers and the full range sounded clean.".into()
            } else {
                "The buyer heard no fault. Not every sound was played.".into()
            },
            problems,
            details: Vec::new(),
        })
    }
}

const RECORD_SECONDS: f32 = 4.0;

#[derive(Default)]
pub struct Microphone {
    recorder: Option<Recorder>,
    player: Option<Player>,
    device: String,
    peak: Option<f32>,
    samples: Vec<f32>,
    rate: u32,
    error: Option<String>,
    outside: Outside,
}

impl Microphone {
    fn play_back(&mut self) {
        match Player::recording(self.samples.clone(), self.rate) {
            Ok(p) => self.player = Some(p),
            Err(e) => self.error = Some(e),
        }
    }

    /// Below this the recording is only electrical noise.
    fn silent(&self) -> bool {
        self.peak.is_some_and(|p| p < 0.01)
    }
}

impl Page for Microphone {
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx) {
        ui::title(
            ui,
            "Microphone",
            "Records four seconds and plays them back. Speak normally, at arm's length. Nothing is saved.",
        );
        if self.recorder.as_ref().is_some_and(|r| r.seconds() >= RECORD_SECONDS) {
            let recorder = self.recorder.take().unwrap();
            self.rate = recorder.rate;
            self.samples = recorder.finish();
            self.peak = Some(self.samples.iter().fold(0.0f32, |m, s| m.max(s.abs())));
            if !self.silent() {
                self.play_back();
            }
        }
        if self.player.as_ref().is_some_and(Player::finished) {
            self.player = None;
        }
        if let Some(name) = self.outside.watch(ui, audio::external_input) {
            let text = format!("Windows listens to {name}, not to the laptop's own microphone. Disconnect it, then test again.");
            if cx.results.open.get(&TestId::Microphone) != Some(&text) {
                ui::notice(ui, Status::Warn, &text);
            }
        }
        if let Some(r) = &self.recorder {
            ui::label(ui, &format!("Recording. Speak now ({:.0} s left)", (RECORD_SECONDS - r.seconds()).ceil()));
            // Speech is quiet in linear terms; the square root makes the meter lively.
            ui::bar(ui, r.level().sqrt(), ui::c().accent);
            ui.ctx().request_repaint();
        } else if let Some(p) = &self.player {
            ui::label(ui, "Playing it back");
            ui::bar(ui, p.progress(), ui::c().accent);
            ui.ctx().request_repaint();
        } else {
            ui.horizontal(|ui| {
                let label = if self.peak.is_some() { "Record again" } else { "Record" };
                if ui::primary(ui, label).clicked() {
                    match Recorder::start() {
                        Ok(r) => {
                            self.device = r.device.clone();
                            self.recorder = Some(r);
                            self.error = None;
                        }
                        Err(e) => self.error = Some(e),
                    }
                }
                if !self.samples.is_empty() && ui::secondary(ui, "Play again").clicked() {
                    self.play_back();
                }
            });
        }
        if !self.device.is_empty() {
            small(ui, &format!("Using {}", self.device));
        }
        let problem = self.error.clone().or_else(|| {
            self.silent().then(|| "The recording is silent. Check that the microphone is not muted or blocked.".into())
        });
        if let Some(text) = problem {
            ui::notice(ui, Status::Warn, &text);
            if ui::secondary(ui, "Open microphone privacy settings").clicked() {
                let _ = shell_open("ms-settings:privacy-microphone");
            }
        }
    }

    fn leave(&mut self) {
        self.recorder = None;
        self.player = None;
    }

    fn evidence(&self) -> Option<Evidence> {
        let mut problems: Vec<String> = self.error.iter().cloned().collect();
        if self.silent() {
            problems.push("The microphone recorded only silence.".into());
        }
        Some(Evidence {
            tried: self.peak.is_some(),
            good: if self.peak.is_some() {
                "A recording played back clearly.".into()
            } else {
                "The buyer is happy with the microphone. No recording was made here.".into()
            },
            problems,
            details: self.peak.map(|p| ("Loudest level".into(), format!("{:.0}%", p * 100.0))).into_iter().collect(),
        })
    }
}
