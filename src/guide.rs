//! The guided check: getting ready, the list of automatic checks, and the strip of steps on top.

use crate::device::audio;
use crate::i18n::tr;
use crate::icons::{self, Icon};
use crate::job::Job;
use crate::model::{Results, Status, TestId};
use crate::pages::{self, Command, Cx, Nav, small};
use crate::probe::Probe;
use crate::ui::{self, Mark};
use crate::win;
use eframe::egui::{self, CursorIcon, Rect, Sense, Ui, Vec2, pos2, vec2};
use std::time::{Duration, Instant};

#[derive(Default, Clone, Copy)]
struct Ready {
    charger: Option<bool>,
    /// Sound goes to something that is not part of the laptop.
    headphones: bool,
}

/// Looks around again every two seconds, away from the window's thread.
#[derive(Default)]
pub struct Prepare {
    ready: Option<Ready>,
    looked: Option<Instant>,
    job: Option<Job<(), Ready>>,
}

impl Prepare {
    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx) {
        ui::title_with(
            ui,
            Some(Icon::Guide),
            "Get ready",
            "The guide takes you through every check, one step at a time. You can leave it, or open any check at the side, whenever you like.",
        );
        if let Some(result) = self.job.as_ref().and_then(Job::poll) {
            self.ready = result.ok().or(self.ready);
            self.job = None;
        }
        if self.job.is_none() && self.looked.is_none_or(|t| t.elapsed() > Duration::from_secs(2)) {
            self.looked = Some(Instant::now());
            self.job = Some(Job::start(|_| Ready {
                charger: win::on_charger(),
                headphones: matches!(audio::external_output(), Some(Some(_))),
            }));
        }
        ui.ctx().request_repaint_after(Duration::from_millis(500));

        let mark = |good: Option<bool>| match good {
            Some(true) => Mark::Status(Status::Pass),
            Some(false) => Mark::Status(Status::Warn),
            None => Mark::Waiting,
        };
        ui.spacing_mut().item_spacing.y = 4.0;
        let charger = self.ready.map(|r| r.charger != Some(false));
        let note = match charger {
            Some(true) => "The laptop has power from the wall.",
            _ => "On battery, laptops slow down, and the load tests would blame the wrong part.",
        };
        line(ui, Icon::Battery, "Plug in the charger", note, mark(charger));
        let quiet = self.ready.map(|r| !r.headphones);
        let note = match quiet {
            Some(false) => "Sound goes to a headset or an outside speaker now. Unplug it, or turn off Bluetooth.",
            _ => "The sound checks need the laptop's own speakers.",
        };
        line(ui, Icon::Speakers, "Unplug headphones", note, mark(quiet));
        line(ui, Icon::Memory, "Close other programs", "Then more of the memory can be tested, and the speeds are right.", Mark::None);
        line(ui, Icon::Screen, "Wipe the screen", "Dust looks like a dead pixel.", Mark::None);
        line(ui, Icon::Ports, "Have a USB stick at hand", "You will move it through every USB port.", Mark::None);
        let open = ui::setting(
            ui,
            Some(Icon::Wireless),
            "Turn on location access",
            "Windows 11 hides Wi-Fi networks from every program without it.",
            150.0,
            |ui| ui::secondary(ui, "Open settings").clicked(),
        );
        if open {
            let _ = win::shell_open("ms-settings:privacy-location");
        }
        let locked = matches!(cx.probes.get(&TestId::Storage), Some(Probe::Storage(d)) if d.iter().any(|d| d.needs_admin));
        if !cx.admin && locked {
            let restart = ui::setting(
                ui,
                Some(Icon::Storage),
                "Allow reading drive health",
                "A drive on this computer only shows its health to an administrator.",
                200.0,
                |ui| ui::secondary(ui, "Restart as administrator").clicked(),
            );
            if restart {
                cx.commands.push(Command::RestartAsAdmin);
            }
        }
    }
}

fn line(ui: &mut Ui, icon: Icon, title: &str, note: &str, mark: Mark) {
    ui::setting(ui, Some(icon), title, note, 30.0, |ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
        ui::paint_mark(ui, rect.center(), mark);
    });
}

pub fn automatic_ids() -> impl Iterator<Item = TestId> {
    TestId::AT_START.into_iter().chain(TestId::BY_ITSELF).chain(TestId::UNDER_LOAD)
}

/// Every check that needs nobody, with its state. `left` is how many have not been started.
pub fn automatic(ui: &mut Ui, cx: &mut Cx, left: usize, mark: impl Fn(TestId) -> Mark) {
    ui::title_with(
        ui,
        Some(Icon::Automatic),
        "Automatic checks",
        "These need nobody. They play a few tones, open the camera for a moment, then load the computer for a few minutes.",
    );
    let total = automatic_ids().count();
    let settled = |id: &TestId| cx.results.status(*id).is_some() || cx.results.open.contains_key(id);
    let done = automatic_ids().filter(settled).count();
    ui::panel(ui, |ui| {
        ui.horizontal(|ui| {
            ui::ring(ui, 72.0, done as f32 / total as f32, ui::c().accent, &format!("{done}/{total}"));
            ui.add_space(6.0);
            let room = ui.available_width() - if cx.busy.is_some() { 90.0 } else { 0.0 };
            ui.allocate_ui_with_layout(vec2(room, 72.0), ui::column(), |ui| {
                ui.add_space(8.0);
                if let Some(now) = cx.busy {
                    ui::working(ui, &format!("Checking {}", now.name()));
                    let quiet = cx.pending.contains(&TestId::Speakers);
                    small(ui, if quiet {
                        "Keep quiet until the speakers and microphone are done."
                    } else {
                        "You can go on with the next step meanwhile. The picture may stutter during the graphics check."
                    });
                } else if left > 0 {
                    if ui::primary(ui, "Start the automatic checks").clicked() {
                        cx.commands.push(Command::CheckEverything);
                    }
                } else if done < total {
                    ui::working(ui, "Reading from Windows. Some computers take up to a minute.");
                } else {
                    ui::strong(ui, "All automatic checks are done.");
                    small(ui, "Now come the parts that need your eyes and hands.");
                }
            });
            if cx.busy.is_some() {
                ui.with_layout(ui::from_far(), |ui| {
                    if ui::secondary(ui, "Stop").clicked() {
                        cx.commands.push(Command::StopRun);
                    }
                });
            }
        });
    });
    ui.add_space(4.0);
    ui.spacing_mut().item_spacing.y = 4.0;
    for id in automatic_ids() {
        let note = summary(cx.results, id);
        if ui::link_card(ui, id.icon(), id.name(), &note, mark(id)).clicked() {
            cx.commands.push(Command::Go(Nav::Test(id)));
        }
    }
}

/// What a self-test cannot judge, for every check that has run by itself but that the buyer has
/// not looked at yet.
pub fn left_for_the_buyer(results: &Results, pending: &[TestId]) -> Vec<(TestId, String)> {
    let hints = [
        (TestId::Speakers, "Play each side, and listen for rattling or buzzing."),
        (TestId::Microphone, "Record yourself, and listen to it."),
        (TestId::Camera, "See whether the picture is sharp and clean."),
        (TestId::Wireless, "Compare the signal with a phone in the same spot."),
    ];
    hints
        .into_iter()
        .filter(|(id, _)| !results.by_hand.contains(id) && !pending.contains(id))
        .filter_map(|(id, hint)| match results.status(id) {
            Some(Status::Pass) => Some((id, hint.to_owned())),
            // Here the reason says what to do.
            _ => Some((id, summary(results, id))).filter(|(_, why)| !why.is_empty()),
        })
        .collect()
}

/// What is known about a check so far.
pub fn summary(results: &Results, id: TestId) -> String {
    match (results.outcomes.get(&id), results.open.get(&id)) {
        (Some(o), _) => o.summary.clone(),
        (None, Some(why)) => why.clone(),
        _ => String::new(),
    }
}

/// The steps as a row of icons. Returns the one that was clicked.
pub fn strip(ui: &mut Ui, now: Nav, results: &Results, running: bool) -> Option<Nav> {
    let steps = pages::steps();
    let at = steps.iter().position(|s| *s == now)?;
    let p = ui::c();
    let mut go = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        const COUNTER: f32 = 150.0;
        let width = ((ui.available_width() - COUNTER) / steps.len() as f32).clamp(28.0, 56.0);
        for (i, step) in steps.iter().enumerate() {
            let (rect, response) = ui.allocate_exact_size(vec2(width, 42.0), Sense::click());
            let name = step.name();
            response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, i == at, tr(name)));
            if i == at || response.hovered() || response.has_focus() {
                let fill = if i == at { p.chosen } else { p.subtle };
                let back = rect.shrink2(vec2(2.0, 0.0)).with_max_y(rect.bottom() - 5.0);
                ui.painter().rect_filled(back, 5.0, fill);
            }
            let middle = pos2(rect.center().x, rect.top() + 18.0);
            icons::paint(ui, step.icon(), Rect::from_center_size(middle, Vec2::splat(20.0)));
            let status = state(*step, results);
            let color = match status {
                _ if i == at => p.accent,
                Some(s) => ui::status_color(s),
                None => ui::mix(p.ground, p.ink, 0.15),
            };
            let bar = Rect::from_min_max(
                pos2(rect.left() + 2.0, rect.bottom() - 3.0),
                pos2(rect.right() - 2.0, rect.bottom()),
            );
            ui.painter().rect_filled(bar, 1.5, color);
            let corner = middle + vec2(9.0, 8.0);
            if *step == Nav::Automatic && running {
                ui.painter().circle_filled(corner, 7.5, p.ground);
                ui::spinner_at(ui, corner, 11.0);
            } else if let Some(s) = status {
                ui.painter().circle_filled(corner, 6.5, if i == at { p.chosen } else { p.ground });
                ui::badge(ui, corner, 11.0, s);
            }
            if response.clicked() {
                go = Some(*step);
            }
            ui::tip(response.on_hover_cursor(CursorIcon::PointingHand), name);
        }
    });
    go
}

/// The mark under a step, once it has one.
fn state(step: Nav, results: &Results) -> Option<Status> {
    match step {
        Nav::Test(id) => results.status(id),
        Nav::Automatic => {
            let all: Option<Vec<_>> = automatic_ids()
                .map(|id| results.status(id).or_else(|| results.open.contains_key(&id).then_some(Status::Warn)))
                .collect();
            let all = all?;
            [Status::Fail, Status::Warn].into_iter().find(|s| all.contains(s)).or(Some(Status::Pass))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Outcome;

    /// Together with the automatic checks, the guide has to cover everything the report lists.
    #[test]
    fn the_guide_leaves_nothing_out() {
        let steps = pages::steps();
        let covered = |id: TestId| {
            automatic_ids().any(|a| a == id) || steps.contains(&Nav::Test(id)) || id == TestId::Touchscreen
        };
        assert!(TestId::all().all(covered));
        assert_eq!((steps[0], steps[1]), (Nav::Prepare, Nav::Automatic));
        assert_eq!(*steps.last().unwrap(), Nav::Report);
    }

    #[test]
    fn self_tested_parts_are_still_offered_to_the_buyer() {
        let mut r = Results::default();
        let offered = |r: &Results, pending: &[TestId]| -> Vec<TestId> {
            left_for_the_buyer(r, pending).into_iter().map(|(id, _)| id).collect()
        };
        assert!(offered(&r, &[]).is_empty());
        r.offer(TestId::Speakers, Ok(Outcome::new(Status::Pass, "")));
        r.offer(TestId::Camera, Err("Another program is using the camera.".into()));
        assert_eq!(offered(&r, &[]), [TestId::Speakers, TestId::Camera]);
        assert_eq!(offered(&r, &[TestId::Camera]), [TestId::Speakers]);
        r.decide(TestId::Speakers, Outcome::new(Status::Pass, ""));
        assert_eq!(offered(&r, &[]), [TestId::Camera]);
        // The guide leads through all of them as well.
        for id in TestId::BY_ITSELF {
            assert!(pages::steps().contains(&Nav::Test(id)));
        }
    }

    #[test]
    fn the_automatic_step_shows_its_worst_result() {
        let mut r = Results::default();
        assert_eq!(state(Nav::Automatic, &r), None);
        for id in automatic_ids() {
            r.set(id, Outcome::new(Status::Pass, ""));
        }
        assert_eq!(state(Nav::Automatic, &r), Some(Status::Pass));
        r.set(TestId::Battery, Outcome::new(Status::Fail, ""));
        assert_eq!(state(Nav::Automatic, &r), Some(Status::Fail));
    }
}
