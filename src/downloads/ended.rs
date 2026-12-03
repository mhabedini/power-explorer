//! What to say of downloads that are complete. A folder of many small files is one thing to the user, and is told once,
//! when all of it is there. So are many single ones that end shortly after each other.

use super::{State, View};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// A group may get more files, as when the browser still finds some, so it has to be at rest for so long.
const REST: Duration = Duration::from_secs(12);
/// Single ones are told at once, but not more often than this while others run.
const APART: Duration = Duration::from_secs(60);

/// One that is complete.
#[derive(Clone, Debug, PartialEq)]
pub struct End {
    pub name: String,
    pub file: PathBuf,
    pub group: String,
}

/// What is to be told: a name, what it opens, and how many files it was. The name is empty when they have none in common.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Said {
    pub name: String,
    pub file: PathBuf,
    pub files: usize,
}

static ENDS: Mutex<Vec<End>> = Mutex::new(Vec::new());

pub fn add(end: End) {
    ENDS.lock().unwrap_or_else(|e| e.into_inner()).push(end);
}

pub fn take() -> Vec<End> {
    std::mem::take(&mut ENDS.lock().unwrap_or_else(|e| e.into_inner()))
}

#[derive(Default)]
pub struct Teller {
    /// Those of each group, and when the last sign of life came. Single ones are in a group without a name.
    groups: Vec<(String, Vec<End>, Instant)>,
    told: Option<Instant>,
}

impl Teller {
    pub fn step(&mut self, new: Vec<End>, view: &View, now: Instant) -> Vec<Said> {
        for end in new {
            match self.groups.iter_mut().find(|g| g.0 == end.group) {
                Some(group) => {
                    group.1.push(end);
                    group.2 = now;
                }
                None => self.groups.push((end.group.clone(), vec![end], now)),
            }
        }
        let mut said = Vec::new();
        self.groups.retain_mut(|(name, ends, since)| {
            let runs = view.rows.iter().any(|r| r.group == *name && !r.from_player && !r.done && (r.state.runs() || r.state == State::Waiting) && !(r.state == State::Looking && r.have == 0));
            if !name.is_empty() {
                if runs {
                    *since = now;
                }
                if now.duration_since(*since) < REST {
                    return true;
                }
            } else if runs && self.told.is_some_and(|t| now.duration_since(t) < APART) {
                return true;
            }
            let first = ends[0].clone();
            said.push(match ends.len() {
                1 => Said { name: first.name, file: first.file, files: 1 },
                files => Said { name: name.clone(), file: first.file, files },
            });
            if name.is_empty() {
                self.told = Some(now);
            }
            false
        });
        said
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::downloads::Row;

    fn end(name: &str, group: &str) -> End {
        End { name: name.into(), file: name.into(), group: group.into() }
    }

    fn view(running: &[&str]) -> View {
        let row = |(i, group): (usize, &&str)| Row { id: i.to_string(), group: (*group).into(), state: State::Downloading, ..Default::default() };
        View { rows: running.iter().enumerate().map(row).collect(), ..Default::default() }
    }

    #[test]
    fn a_group_is_told_once_when_all_of_it_is_here() {
        let (mut t, start) = (Teller::default(), Instant::now());
        let at = |s: u64| start + Duration::from_secs(s);
        for s in 0..200 {
            assert!(t.step(vec![end(&format!("{s}.jpg"), "Trip")], &view(&["Trip"]), at(s)).is_empty());
        }
        // For a moment nothing runs, and then more is found.
        assert!(t.step(Vec::new(), &view(&[]), at(203)).is_empty());
        assert!(t.step(vec![end("last.jpg", "Trip")], &view(&[]), at(208)).is_empty());
        assert!(t.step(Vec::new(), &view(&[]), at(215)).is_empty());
        assert_eq!(t.step(Vec::new(), &view(&["Other"]), at(221)), [Said { name: "Trip".into(), file: "0.jpg".into(), files: 201 }]);
        assert!(t.step(Vec::new(), &view(&[]), at(300)).is_empty());
    }

    #[test]
    fn single_ones_do_not_come_in_a_swarm() {
        let (mut t, start) = (Teller::default(), Instant::now());
        let at = |s: u64| start + Duration::from_secs(s);
        assert_eq!(t.step(vec![end("a", "")], &view(&[""]), at(0)), [Said { name: "a".into(), file: "a".into(), files: 1 }]);
        assert!(t.step(vec![end("b", ""), end("c", "")], &view(&[""]), at(5)).is_empty());
        assert_eq!(t.step(vec![end("d", "")], &view(&[]), at(9)), [Said { name: String::new(), file: "b".into(), files: 3 }]);
        assert_eq!(t.step(vec![end("e", "")], &view(&[""]), at(80)).len(), 1, "a long time after the last");
    }
}
