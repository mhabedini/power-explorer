//! What was tested, what came out, and the overall verdict.

use crate::icons::Icon;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
pub enum TestId {
    Specs,
    Battery,
    Storage,
    Ownership,
    Screen,
    Keyboard,
    Touchpad,
    Touchscreen,
    Speakers,
    Microphone,
    Camera,
    Ports,
    Wireless,
    Body,
    Processor,
    Graphics,
    Memory,
    DriveSpeed,
}

impl TestId {
    /// Read when the program starts.
    pub const AT_START: [TestId; 4] =
        [TestId::Specs, TestId::Battery, TestId::Storage, TestId::Ownership];
    /// Need nobody, but make a sound or switch something on, so they wait for a click.
    pub const BY_ITSELF: [TestId; 4] =
        [TestId::Wireless, TestId::Speakers, TestId::Microphone, TestId::Camera];
    /// Need eyes or hands.
    pub const HANDS_ON: [TestId; 6] = [
        TestId::Screen,
        TestId::Keyboard,
        TestId::Touchpad,
        TestId::Touchscreen,
        TestId::Ports,
        TestId::Body,
    ];
    pub const UNDER_LOAD: [TestId; 4] =
        [TestId::Processor, TestId::Graphics, TestId::Memory, TestId::DriveSpeed];

    pub fn all() -> impl Iterator<Item = TestId> {
        Self::AT_START.into_iter().chain(Self::BY_ITSELF).chain(Self::HANDS_ON).chain(Self::UNDER_LOAD)
    }

    pub fn name(self) -> &'static str {
        match self {
            TestId::Specs => "Specs",
            TestId::Battery => "Battery",
            TestId::Storage => "Drive health",
            TestId::Ownership => "Ownership",
            TestId::Screen => "Screen",
            TestId::Keyboard => "Keyboard",
            TestId::Touchpad => "Touchpad",
            TestId::Touchscreen => "Touchscreen",
            TestId::Speakers => "Speakers",
            TestId::Microphone => "Microphone",
            TestId::Camera => "Camera",
            TestId::Ports => "Ports",
            TestId::Wireless => "Wi-Fi and Bluetooth",
            TestId::Body => "Body",
            TestId::Processor => "Processor",
            TestId::Graphics => "Graphics",
            TestId::Memory => "Memory",
            TestId::DriveSpeed => "Drive speed",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            TestId::Specs => Icon::Specs,
            TestId::Battery => Icon::Battery,
            TestId::Storage => Icon::Storage,
            TestId::Ownership => Icon::Ownership,
            TestId::Screen => Icon::Screen,
            TestId::Keyboard => Icon::Keyboard,
            TestId::Touchpad => Icon::Touchpad,
            TestId::Touchscreen => Icon::Touchscreen,
            TestId::Speakers => Icon::Speakers,
            TestId::Microphone => Icon::Microphone,
            TestId::Camera => Icon::Camera,
            TestId::Ports => Icon::Ports,
            TestId::Wireless => Icon::Wireless,
            TestId::Body => Icon::Body,
            TestId::Processor => Icon::Processor,
            TestId::Graphics => Icon::Graphics,
            TestId::Memory => Icon::Memory,
            TestId::DriveSpeed => Icon::DriveSpeed,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Status {
    Pass,
    /// Works, but worth knowing before agreeing on a price.
    Warn,
    Fail,
    /// The laptop does not have this part, or the buyer skipped it.
    Skipped,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Outcome {
    pub status: Status,
    /// One sentence a buyer can read out to the seller.
    pub summary: String,
    /// Supporting readings for the report.
    pub details: Vec<(String, String)>,
}

impl Outcome {
    pub fn new(status: Status, summary: impl Into<String>) -> Self {
        Self { status, summary: summary.into(), details: Vec::new() }
    }

    pub fn detail(mut self, key: &str, value: impl Into<String>) -> Self {
        self.details.push((key.to_owned(), value.into()));
        self
    }
}

/// Collects findings for one check and turns them into a single outcome.
#[derive(Default)]
pub struct Findings(Vec<(Status, String)>);

impl Findings {
    pub fn fail(&mut self, text: impl Into<String>) {
        self.0.push((Status::Fail, text.into()));
    }

    pub fn warn(&mut self, text: impl Into<String>) {
        self.0.push((Status::Warn, text.into()));
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn outcome(self, all_good: impl Into<String>) -> Outcome {
        let status = [Status::Fail, Status::Warn]
            .into_iter()
            .find(|s| self.0.iter().any(|(f, _)| f == s))
            .unwrap_or(Status::Pass);
        if status == Status::Pass {
            return Outcome::new(Status::Pass, all_good);
        }
        // Worst first.
        let mut items = self.0;
        items.sort_by_key(|(s, _)| (*s != Status::Fail) as u8);
        let text: Vec<String> = items.into_iter().map(|(_, t)| t).collect();
        Outcome::new(status, text.join(" "))
    }
}

#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Results {
    pub outcomes: BTreeMap<TestId, Outcome>,
    pub notes: BTreeMap<TestId, String>,
    /// Why a self-test could not settle a check, so that the buyer knows what to do there.
    #[serde(default)]
    pub open: BTreeMap<TestId, String>,
    /// Checks that the buyer settled, as opposed to a self-test.
    #[serde(default)]
    pub by_hand: BTreeSet<TestId>,
}

/// Whose computer is checked, and why. It changes what counts and what is said, not how a check works.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Purpose {
    /// The user's own: is it healthy? What runs by itself is enough.
    Mine,
    Buying,
    Selling,
}

impl Purpose {
    pub const ALL: [Purpose; 3] = [Purpose::Mine, Purpose::Buying, Purpose::Selling];

    pub fn name(self) -> &'static str {
        match self {
            Purpose::Mine => "My computer",
            Purpose::Buying => "One I want to buy",
            Purpose::Selling => "One I want to sell",
        }
    }

    /// Whether the result waits for this check.
    pub fn needs(self, id: TestId) -> bool {
        self != Purpose::Mine || self.counts(id) && !TestId::HANDS_ON.contains(&id)
    }

    /// Whether what this check found is part of the result. That a company looks after the user's own computer is no fault of it.
    pub fn counts(self, id: TestId) -> bool {
        self != Purpose::Mine || id != TestId::Ownership
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Verdict {
    Unfinished,
    Good,
    Negotiate,
    WalkAway,
}

impl Results {
    pub fn status(&self, id: TestId) -> Option<Status> {
        self.outcomes.get(&id).map(|o| o.status)
    }

    pub fn set(&mut self, id: TestId, outcome: Outcome) {
        self.outcomes.insert(id, outcome);
        self.open.remove(&id);
    }

    /// Takes what a self-test found. What the buyer already decided stays.
    pub fn offer(&mut self, id: TestId, found: Result<Outcome, String>) {
        if self.outcomes.contains_key(&id) {
            return;
        }
        match found {
            Ok(outcome) => self.set(id, outcome),
            Err(why) => {
                self.open.insert(id, why);
            }
        }
    }

    /// Takes what the buyer decided. What a self-test had measured stays in the report.
    pub fn decide(&mut self, id: TestId, mut outcome: Outcome) {
        let before = self.outcomes.remove(&id).map(|o| o.details).unwrap_or_default();
        for (name, value) in before {
            if !value.starts_with("only an ") && outcome.details.iter().all(|(n, _)| *n != name) {
                outcome.details.push((name, value));
            }
        }
        self.set(id, outcome);
        self.by_hand.insert(id);
    }

    /// Forgets a result, before a test is run again.
    pub fn forget(&mut self, id: TestId) {
        self.outcomes.remove(&id);
        self.by_hand.remove(&id);
    }

    pub fn total() -> usize {
        TestId::all().count()
    }

    pub fn with_status(&self, status: Status) -> impl Iterator<Item = (TestId, &Outcome)> {
        self.outcomes.iter().filter(move |(_, o)| o.status == status).map(|(id, o)| (*id, o))
    }

    /// The same, of the checks that count for this purpose.
    pub fn seen(&self, purpose: Purpose, status: Status) -> impl Iterator<Item = (TestId, &Outcome)> {
        self.with_status(status).filter(move |(id, _)| purpose.counts(*id))
    }

    /// How many of the checks that are needed are done, and how many there are. On the user's own computer one that could not
    /// tell by itself is done too: the page asks to look at it.
    pub fn progress(&self, purpose: Purpose) -> (usize, usize) {
        let settled = |id: &TestId| self.outcomes.contains_key(id) || purpose == Purpose::Mine && self.open.contains_key(id);
        let needed = || TestId::all().filter(|id| purpose.needs(*id));
        (needed().filter(settled).count(), needed().count())
    }

    /// Parts whose failure is expensive to repair or cannot be repaired at all.
    fn is_dealbreaker(id: TestId) -> bool {
        matches!(
            id,
            TestId::Ownership | TestId::Processor | TestId::Graphics | TestId::Memory | TestId::Screen
        )
    }

    pub fn verdict(&self, purpose: Purpose) -> Verdict {
        let (done, total) = self.progress(purpose);
        // A serious fault is worth saying at once, even with checks left to do. On the user's own computer that is each one.
        if self.seen(purpose, Status::Fail).any(|(id, _)| purpose == Purpose::Mine || Self::is_dealbreaker(id)) {
            Verdict::WalkAway
        } else if done < total {
            Verdict::Unfinished
        } else if self.seen(purpose, Status::Fail).next().is_some()
            || self.seen(purpose, Status::Warn).next().is_some()
        {
            Verdict::Negotiate
        } else {
            Verdict::Good
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_passing() -> Results {
        let mut r = Results::default();
        for id in TestId::all() {
            r.set(id, Outcome::new(Status::Pass, "ok"));
        }
        r
    }

    /// The buyer listens after the self-test: their word counts, its measurements stay.
    #[test]
    fn the_buyer_has_the_last_word() {
        let mut r = Results::default();
        let measured = Outcome::new(Status::Pass, "heard").detail("Level", "40%").detail("Rattles", "only an ear can judge these");
        r.offer(TestId::Speakers, Ok(measured));
        assert!(!r.by_hand.contains(&TestId::Speakers));
        r.decide(TestId::Speakers, Outcome::new(Status::Fail, "It rattles."));
        r.offer(TestId::Speakers, Ok(Outcome::new(Status::Pass, "heard")));
        let o = &r.outcomes[&TestId::Speakers];
        assert_eq!((o.status, o.details.len()), (Status::Fail, 1));
        assert!(r.by_hand.contains(&TestId::Speakers));
    }

    #[test]
    fn every_test_is_listed_once() {
        let ids: std::collections::BTreeSet<_> = TestId::all().collect();
        assert_eq!(ids.len(), TestId::all().count());
        assert_eq!(ids.len(), 18);
    }

    #[test]
    fn verdict_follows_the_worst_result() {
        let mut r = all_passing();
        assert!(Purpose::ALL.iter().all(|p| r.verdict(*p) == Verdict::Good));
        r.set(TestId::Battery, Outcome::new(Status::Fail, "worn"));
        assert_eq!(Purpose::ALL.map(|p| r.verdict(p)), [Verdict::WalkAway, Verdict::Negotiate, Verdict::Negotiate]);
        r.set(TestId::Memory, Outcome::new(Status::Fail, "errors"));
        assert!(Purpose::ALL.iter().all(|p| r.verdict(*p) == Verdict::WalkAway));
    }

    /// The user's own computer needs nobody, and may belong to a company. What was tried by hand counts all the same.
    #[test]
    fn the_own_computer_is_judged_by_what_runs_by_itself() {
        let mut r = Results::default();
        let mine = Purpose::Mine;
        assert_eq!((r.progress(mine), r.progress(Purpose::Buying)), ((0, 11), (0, 18)));
        for id in TestId::AT_START.into_iter().chain(TestId::BY_ITSELF).chain(TestId::UNDER_LOAD) {
            r.set(id, Outcome::new(Status::Pass, ""));
        }
        r.set(TestId::Ownership, Outcome::new(Status::Fail, "managed"));
        assert_eq!(r.verdict(mine), Verdict::Good);
        assert_eq!((r.verdict(Purpose::Buying), r.verdict(Purpose::Selling)), (Verdict::WalkAway, Verdict::WalkAway));
        r.forget(TestId::Camera);
        assert_eq!(r.verdict(mine), Verdict::Unfinished);
        r.offer(TestId::Camera, Err("Another program is using the camera.".into()));
        assert_eq!((r.verdict(mine), r.progress(mine)), (Verdict::Good, (11, 11)));
        r.set(TestId::Screen, Outcome::new(Status::Warn, "A dead pixel."));
        assert_eq!(r.verdict(mine), Verdict::Negotiate);
    }

    #[test]
    fn a_dealbreaker_shows_before_all_checks_are_done() {
        let mut r = Results::default();
        assert_eq!(r.verdict(Purpose::Buying), Verdict::Unfinished);
        r.set(TestId::Ownership, Outcome::new(Status::Fail, "managed"));
        assert_eq!(r.verdict(Purpose::Buying), Verdict::WalkAway);
    }

    #[test]
    fn a_self_test_never_overrules_the_buyer() {
        let mut r = Results::default();
        r.offer(TestId::Camera, Err("Black.".into()));
        assert_eq!(r.status(TestId::Camera), None);
        assert!(r.open.contains_key(&TestId::Camera));
        r.set(TestId::Camera, Outcome::new(Status::Fail, "Scratched."));
        assert!(r.open.is_empty());
        r.offer(TestId::Camera, Ok(Outcome::new(Status::Pass, "Fine.")));
        assert_eq!(r.status(TestId::Camera), Some(Status::Fail));
    }

    #[test]
    fn findings_put_failures_first() {
        let mut f = Findings::default();
        f.warn("Second.");
        f.fail("First.");
        let o = f.outcome("fine");
        assert_eq!(o.status, Status::Fail);
        assert_eq!(o.summary, "First. Second.");
    }
}
