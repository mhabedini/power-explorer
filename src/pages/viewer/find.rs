//! Looks for words in all pages, those after the page in view first. Small and large letters, the ways to write a Farsi
//! letter, and the ends of lines make no difference.

use super::choose::Written;
use crate::viewer::fold::{self, places};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The page, the first letter, and the one after the last.
pub type Hit = (u32, u32, u32);

/// So many pages are read ahead.
const NEXT: u32 = 40;

/// More are not counted.
pub const MOST: usize = 10_000;

#[derive(Default)]
pub struct Find {
    pub open: bool,
    /// The field is to be typed in.
    pub focus: bool,
    pub typed: String,
    asked: Vec<char>,
    /// In the order of the pages.
    pub hits: Vec<Hit>,
    pub now: Option<Hit>,
    /// Where it began, and how many pages from there are looked through.
    from: u32,
    done: u32,
    /// Any page had words at all.
    pub any: bool,
}

impl Find {
    /// Begins anew when something else was typed.
    pub fn ask(&mut self, here: u32) {
        let asked = fold::asked(&self.typed);
        if asked != self.asked {
            (self.asked, self.from, self.done, self.any) = (asked, here, 0, false);
            self.hits.clear();
            self.now = None;
        }
    }

    /// There is more to look through than before.
    pub fn again(&mut self) {
        self.asked.clear();
    }

    /// What is looked for, as it was typed, where that is done elsewhere.
    pub fn word(&self) -> &str {
        self.typed.trim()
    }

    /// What was found elsewhere, in any order. True with the first, which is then to be shown.
    pub fn feed(&mut self, new: Vec<Hit>) -> bool {
        let first = self.now.is_none();
        let Some(one) = new.first().copied() else { return false };
        self.any = true;
        let at = self.hits.partition_point(|h| *h < one);
        self.hits.splice(at..at, new);
        self.hits.truncate(2 * MOST);
        if first {
            self.now = Some(one);
        }
        first
    }

    pub fn close(&mut self) {
        *self = Self { typed: std::mem::take(&mut self.typed), ..Default::default() };
    }

    pub fn is_asked(&self) -> bool {
        self.open && !self.asked.is_empty()
    }

    pub fn is_done(&self, pages: u32) -> bool {
        self.done >= pages || self.hits.len() >= MOST
    }

    /// Looks through what is there, for a moment. Returns the pages whose words are still needed. True with the first hit,
    /// which is then to be shown.
    pub fn work(&mut self, pages: u32, written: &HashMap<u32, Arc<Written>>) -> (Vec<u32>, bool) {
        const MOMENT: Duration = Duration::from_millis(4);
        if !self.is_asked() {
            return (Vec::new(), false);
        }
        let (begun, had) = (Instant::now(), self.now.is_some());
        while !self.is_done(pages) && begun.elapsed() < MOMENT {
            let page = (self.from + self.done) % pages;
            let Some(words) = written.get(&page) else { break };
            self.any |= words.len() > 0;
            let new: Vec<Hit> = places(&self.asked, &words.chars).into_iter().map(|(from, to)| (page, from, to)).collect();
            if self.now.is_none() {
                self.now = new.first().copied();
            }
            let at = self.hits.partition_point(|h| h.0 < page);
            self.hits.splice(at..at, new);
            self.done += 1;
        }
        let missing = (self.done..pages.min(self.done + NEXT)).filter(|_| self.hits.len() < MOST).map(|n| (self.from + n) % pages).filter(|p| !written.contains_key(p)).collect();
        (missing, !had && self.now.is_some())
    }

    /// It is one of the pages that are looked through soon.
    pub fn needs(&self, page: u32, pages: u32) -> bool {
        let place = (page + pages - self.from.min(pages)) % pages.max(1);
        self.is_asked() && (self.done..self.done + 2 * NEXT).contains(&place)
    }

    /// The next one, or the one before. It goes round.
    pub fn step(&mut self, on: bool) -> Option<Hit> {
        let count = self.hits.len();
        if count == 0 {
            return None;
        }
        let now = self.place()?;
        self.now = Some(self.hits[(now + if on { 1 } else { count - 1 }) % count]);
        self.now
    }

    /// Which of all it is, from 0.
    pub fn place(&self) -> Option<usize> {
        self.hits.binary_search(&self.now?).ok()
    }

    pub fn on(&self, page: u32) -> &[Hit] {
        let from = self.hits.partition_point(|h| h.0 < page);
        let to = self.hits.partition_point(|h| h.0 <= page);
        &self.hits[from..to]
    }
}

#[cfg(test)]
mod tests {
    use super::super::choose::tests::written;
    use super::*;

    fn find(asked: &str, lines: &[(&str, bool)]) -> Vec<String> {
        let page = written(lines);
        let mut find = Find { open: true, typed: asked.into(), ..Default::default() };
        find.ask(0);
        let all = HashMap::from([(0, Arc::new(page))]);
        find.work(1, &all);
        find.hits.iter().map(|h| all[&0].text(h.1, h.2)).collect()
    }

    #[test]
    fn words_are_found_however_they_are_written() {
        assert_eq!(find("hello", &[("Hello, HELLO", false)]), ["Hello", "HELLO"]);
        assert_eq!(find("two lines", &[("a word on two", false), ("lines", false)]), ["two\nlines"]);
        assert_eq!(find("document", &[("some docu-", false), ("ment here", false)]), ["docu-\nment"]);
        assert_eq!(find("كتاب ۱۲", &[("کِتاب 12", true)]), ["کِتاب 12"]);
        assert_eq!(find("میروم", &[("می‌روم", true)]), ["می‌روم"]);
        assert_eq!(find("کتاب‌ها", &[("کتاب ھا و", true)]), ["کتاب ھا"]);
        assert_eq!(find("aa", &[("aaaa", false)]).len(), 2);
        assert!(find("  ", &[("a  b", false)]).is_empty() && find("x", &[]).is_empty());
    }

    #[test]
    fn it_begins_at_the_page_in_view_and_goes_round() {
        let page = |text: &str| Arc::new(written(&[(text, false)]));
        let mut all = HashMap::from([(0, page("cat cat")), (2, page("no")), (3, page("cat"))]);
        let mut find = Find { open: true, typed: "cat".into(), ..Default::default() };
        find.ask(2);
        assert_eq!(find.work(4, &all), (vec![1], true), "page 1 is not read yet, all others are looked through");
        assert_eq!((find.now, find.is_done(4)), (Some((3, 0, 3)), false));
        assert!(find.needs(1, 4) && !find.needs(0, 4) && !find.needs(2, 4) && !find.needs(3, 4));
        all.insert(1, page("a cat"));
        find.work(4, &all);
        assert!(find.is_done(4));
        assert_eq!((find.hits.len(), find.place(), find.on(0).len()), (4, Some(3), 2));
        assert_eq!(find.step(true), Some((0, 0, 3)));
        assert_eq!(find.step(false), Some((3, 0, 3)));
        find.typed = "dog".into();
        find.ask(0);
        find.work(4, &all);
        assert!(find.any && find.hits.is_empty() && find.step(true).is_none());
    }
}
