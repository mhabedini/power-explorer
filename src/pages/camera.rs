//! Live camera preview.

use super::{Cx, Evidence, Page, small};
use crate::device::camera::{self, Live};
use crate::job::Job;
use crate::model::{Outcome, Status, TestId};
use crate::ui;
use crate::win::shell_open;
use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions, Ui, vec2};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Camera {
    job: Option<Job<Live, Result<(), String>>>,
    index: usize,
    started: Option<Instant>,
    texture: Option<TextureHandle>,
    frames: u64,
    seen: Option<(String, [usize; 2])>,
    dark: bool,
    error: Option<String>,
    check: Option<Check>,
    /// The last picture of the self-test. It stays in memory only.
    snapshot: Option<Arc<ColorImage>>,
}

/// The self-test, which looks at the picture without anyone there.
struct Check {
    began: Instant,
    first_picture: Option<Instant>,
}

const WATCH: Duration = Duration::from_millis(2500);
const PATIENCE: Duration = Duration::from_secs(12);

impl Camera {
    fn open(&mut self) {
        self.texture = None;
        self.frames = 0;
        self.error = None;
        self.job = Some(camera::start(self.index));
        self.started = Some(Instant::now());
    }
}

impl Page for Camera {
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx) {
        ui::title(
            ui,
            "Camera",
            "Look for a sharp, steady picture, and check that the light beside the lens comes on. Nothing is saved.",
        );
        if let Some(job) = &self.job {
            let live = job.live();
            if let Some(frame) = live.frame.filter(|_| live.frames != self.frames) {
                self.frames = live.frames;
                self.dark = live.brightness < 0.02;
                self.seen = Some((live.name.clone(), frame.resolution()));
                match &mut self.texture {
                    Some(t) => t.set(frame, TextureOptions::LINEAR),
                    None => {
                        self.texture =
                            Some(ui.ctx().load_texture("camera", frame, TextureOptions::LINEAR));
                    }
                }
            }
            match &self.texture {
                Some(t) => {
                    picture(ui, t);
                    let seconds = self.started.map_or(1.0, |s| s.elapsed().as_secs_f32());
                    small(ui, &format!("{}, about {:.0} pictures a second", live.name, self.frames as f32 / seconds));
                }
                None => {
                    ui::working(ui, "Starting the camera");
                }
            }
            ui.ctx().request_repaint();
            ui.horizontal(|ui| {
                if self.check.is_some() {
                    small(ui, "The self-test is watching the picture for a moment.");
                } else if ui::secondary(ui, "Stop").clicked() {
                    self.job = None;
                    self.texture = None;
                } else if ui::secondary(ui, "Try the next camera").clicked() {
                    self.index += 1;
                    self.job = None; // Releases this one before the next is opened.
                    self.open();
                }
            });
            if self.dark && self.texture.is_some() {
                ui::notice(ui, Status::Warn, "The picture is black. Look for a shutter over the lens, or a camera key on the keyboard.");
            }
        } else {
            if let Some(shot) = &self.snapshot {
                let t = self.texture.get_or_insert_with(|| {
                    ui.ctx().load_texture("snapshot", shot.clone(), TextureOptions::LINEAR)
                });
                picture(ui, t);
                small(ui, "From the self-test. Is it sharp, without spots or wrong colours?");
            }
            if ui::primary(ui, "Start the camera").clicked() {
                self.open();
            }
        }
        if let Some(e) = &self.error {
            // The self-test says the same below.
            if cx.results.status(TestId::Camera).is_none() && !cx.results.open.contains_key(&TestId::Camera) {
                ui::notice(ui, Status::Warn, e);
            }
            ui.horizontal(|ui| {
                if ui::secondary(ui, "Open the Windows Camera app").clicked() {
                    let _ = shell_open("microsoft.windows.camera:");
                }
                if ui::secondary(ui, "Open camera privacy settings").clicked() {
                    let _ = shell_open("ms-settings:privacy-webcam");
                }
            });
        }
    }

    fn start(&mut self) {
        if self.job.is_none() {
            self.open();
        }
        self.check = Some(Check { began: Instant::now(), first_picture: None });
    }

    fn stop(&mut self) {
        if self.check.take().is_some() {
            self.job = None;
            self.texture = None;
        }
    }

    fn running(&self) -> bool {
        self.check.is_some()
    }

    fn tick(&mut self, cx: &mut Cx) {
        if let Some(result) = self.job.as_ref().and_then(Job::poll) {
            self.job = None;
            self.texture = None;
            self.error = match result {
                Ok(Ok(())) => None,
                Ok(Err(e)) => Some(e),
                Err(e) => Some(e.into()),
            };
        }
        let Some(check) = &mut self.check else { return };
        let found = match &self.job {
            None => match self.error.as_deref() {
                Some(camera::NOT_FOUND) => Ok(Outcome::new(
                    Status::Warn,
                    "Windows found no camera. It is missing, broken, or has no driver.",
                )),
                other => Err(other.unwrap_or("The camera closed before the self-test ended.").to_owned()),
            },
            Some(job) => {
                let live = job.live();
                if live.frames == 0 {
                    if check.began.elapsed() < PATIENCE {
                        return;
                    }
                    Err("The camera opened, but sent no picture.".into())
                } else {
                    let first = *check.first_picture.get_or_insert_with(Instant::now);
                    if first.elapsed() < WATCH {
                        return;
                    }
                    if let Some(frame) = &live.frame {
                        self.seen = Some((live.name.clone(), frame.resolution()));
                    }
                    let found = camera::judge(&live, first.elapsed().as_secs_f32());
                    self.snapshot = live.frame;
                    found
                }
            }
        };
        self.check = None;
        self.job = None;
        self.texture = None;
        cx.results.offer(TestId::Camera, found);
    }

    fn leave(&mut self) {
        // The self-test goes on while the buyer looks at other pages.
        if self.check.is_none() {
            self.job = None;
        }
        self.texture = None;
    }

    fn evidence(&self) -> Option<Evidence> {
        Some(Evidence {
            tried: self.seen.is_some(),
            good: match &self.seen {
                Some((name, _)) => format!("{name} shows a good picture."),
                None => "The buyer is happy with the camera. It was not opened here.".into(),
            },
            problems: Vec::new(),
            details: self.seen.iter().map(|(name, _)| ("Camera".into(), name.clone())).collect(),
        })
    }
}

fn picture(ui: &mut Ui, t: &TextureHandle) {
    let room = vec2(ui.available_width(), 400.0);
    let size = t.resolution_vec2();
    let scale = (room.x / size.x).min(room.y / size.y);
    ui.add(egui::Image::new((t.id(), size * scale)).corner_radius(8));
}
