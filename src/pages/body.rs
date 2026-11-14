//! Things only eyes, ears and hands can check.

use super::{Cx, Evidence, Page};
use crate::model::{Findings, Status, TestId};
use crate::ui;
use eframe::egui::Ui;

#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub enum Answer {
    #[default]
    Open,
    Good,
    Bad,
}

/// Lines that are each answered with "Good" or "Problem".
#[derive(Default)]
pub struct Checklist(Vec<Answer>);

impl Checklist {
    pub fn show(&mut self, ui: &mut Ui, items: &[Item]) {
        self.0.resize(items.len(), Answer::Open);
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            for (answer, (name, look)) in self.0.iter_mut().zip(items) {
                ui::setting(ui, None, name, look, 180.0, |ui| {
                    for (value, label, status) in
                        [(Answer::Bad, "Problem", Status::Fail), (Answer::Good, "Good", Status::Pass)]
                    {
                        let on = *answer == value;
                        if ui::answer(ui, label, on, status).clicked() {
                            *answer = if on { Answer::Open } else { value };
                        }
                    }
                });
            }
        });
    }

    pub fn set(&mut self, index: usize, answer: Answer) {
        if self.0.len() <= index {
            self.0.resize(index + 1, Answer::Open);
        }
        self.0[index] = answer;
    }

    fn get(&self, index: usize) -> Answer {
        self.0.get(index).copied().unwrap_or_default()
    }

    pub fn problems(&self, items: &[Item]) -> Vec<String> {
        (0..items.len())
            .filter(|i| self.get(*i) == Answer::Bad)
            .map(|i| format!("{} has a problem.", items[i].0))
            .collect()
    }

    pub fn details(&self, items: &[Item]) -> Vec<(String, String)> {
        (0..items.len())
            .filter(|i| self.get(*i) != Answer::Open)
            .map(|i| {
                let answer = if self.get(i) == Answer::Good { "good" } else { "problem" };
                (items[i].0.to_owned(), answer.to_owned())
            })
            .collect()
    }
}

/// What to look at, and what it should be like.
pub type Item = (&'static str, &'static str);

const SWOLLEN: usize = 0;
const BIOS: usize = 8;
const ITEMS: [Item; 9] = [
    ("Flat case", "Closed on a table it does not rock, and the touchpad is not pushed up"),
    ("Hinges", "Hold the screen at any angle, with no crack or creak"),
    ("Case", "No cracks near the hinges, corners or ports"),
    ("Screws", "All there, and their heads not chewed up"),
    ("Charger", "Right wattage, fits firmly, cable not repaired"),
    ("Fan", "No grinding or rattling, air comes out of the vent"),
    ("Liquid", "No stains or stickiness around keys and ports"),
    ("Sleep", "Closing the lid sleeps it, opening wakes it up"),
    ("BIOS", "Opens without a password (restart, then press F2, Del or F1)"),
];

#[derive(Default)]
pub struct Body {
    list: Checklist,
    before: Vec<Answer>,
}

impl Body {
    fn answered(&self) -> usize {
        (0..ITEMS.len()).filter(|i| self.list.get(*i) != Answer::Open).count()
    }
}

impl Page for Body {
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx) {
        ui::title(
            ui,
            "Body",
            "What no software can see. Leave the BIOS check for last, because it needs a restart. Save the report first.",
        );
        if !cx.pending.is_empty() {
            super::small(ui, "Other checks are still running. Do not close the lid or restart until they are done.");
        }
        self.list.show(ui, &ITEMS);
    }

    fn evidence(&self) -> Option<Evidence> {
        let answered = self.answered();
        Some(Evidence {
            tried: answered > 0,
            good: format!("No fault seen, with {answered} of {} points looked at.", ITEMS.len()),
            problems: self.list.problems(&ITEMS),
            details: self.list.details(&ITEMS),
        })
    }

    fn tick(&mut self, cx: &mut Cx) {
        if self.before == self.list.0 {
            return;
        }
        self.before = self.list.0.clone();
        let answered = self.answered();
        let problems = self.list.problems(&ITEMS);
        // Wait for every line, unless something is already wrong.
        if problems.is_empty() && answered < ITEMS.len() {
            cx.results.outcomes.remove(&TestId::Body);
            return;
        }
        let mut f = Findings::default();
        for (i, item) in ITEMS.iter().enumerate() {
            if self.list.get(i) != Answer::Bad {
                continue;
            }
            match i {
                SWOLLEN => f.fail("The case is bulging, which usually means a swollen battery. That is a fire risk."),
                BIOS => f.fail("The BIOS has a password. Do not buy it unless the seller can remove it in front of you."),
                _ => f.warn(format!("{} has a problem.", item.0)),
            }
        }
        let mut outcome = f.outcome("Nothing wrong with the case, hinges, charger, fan or BIOS.");
        outcome.details = self.list.details(&ITEMS);
        cx.results.set(TestId::Body, outcome);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn special_lines_point_at_the_right_items() {
        assert!(ITEMS[SWOLLEN].0.starts_with("Flat case"));
        assert!(ITEMS[BIOS].0.starts_with("BIOS"));
    }

    #[test]
    fn a_checklist_reports_only_what_was_answered() {
        let mut list = Checklist::default();
        assert!(list.details(&ITEMS).is_empty());
        list.set(1, Answer::Bad);
        list.set(2, Answer::Good);
        assert_eq!(list.problems(&ITEMS), ["Hinges has a problem."]);
        assert_eq!(list.details(&ITEMS).len(), 2);
    }
}
