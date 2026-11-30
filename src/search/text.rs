//! Names as they are compared: without capitals, and with the forms that one Farsi letter has in
//! Arabic and Farsi keyboards made the same.

/// The letter that stands for this one, or `None` for what cannot be seen.
pub fn fold(c: char) -> Option<char> {
    Some(match c {
        c if c.is_ascii() => c.to_ascii_lowercase(),
        'ي' | 'ى' | 'ئ' => 'ی',
        'ك' => 'ک',
        'ة' | 'ۀ' => 'ه',
        'أ' | 'إ' | 'آ' | 'ٱ' => 'ا',
        'ؤ' => 'و',
        '۰'..='۹' => (b'0' + (c as u32 - '۰' as u32) as u8) as char,
        '٠'..='٩' => (b'0' + (c as u32 - '٠' as u32) as u8) as char,
        // Joiners, marks of direction, vowel signs, and the line that makes a word longer.
        '\u{200B}'..='\u{200F}' | '\u{2066}'..='\u{2069}' | '\u{064B}'..='\u{065F}' | '\u{0640}' | '\u{FEFF}' => return None,
        c => c.to_lowercase().next().unwrap_or(c),
    })
}

pub fn folded(text: &str) -> String {
    text.chars().filter_map(fold).collect()
}

/// What was typed, as the words that a name must have, in any order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Query {
    pub words: Vec<String>,
}

impl Query {
    pub fn new(typed: &str) -> Self {
        // Stars, quotes and slashes are habits from other programs. No name has them.
        let text = folded(typed).replace(['*', '"', '\\', '/', '?', '<', '>', '|', '\0'], " ");
        let mut words: Vec<String> = text.split_whitespace().take(8).map(str::to_owned).collect();
        words.dedup();
        Self { words }
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// How well a folded name fits, lower is better. `None` when a word is missing.
    pub fn score(&self, name: &str) -> Option<u32> {
        let mut score = 0;
        for word in &self.words {
            score += place(name.as_bytes(), word.as_bytes())?;
        }
        Some(self.finish(name.as_bytes(), score))
    }

    /// The same for the whole name: one that is just what was typed goes first, and a short one
    /// before a long one.
    pub(super) fn finish(&self, name: &[u8], places: u32) -> u32 {
        let stem = name.iter().rposition(|b| *b == b'.').filter(|at| *at > 0).unwrap_or(name.len());
        let typed: usize = self.words.iter().map(String::len).sum::<usize>() + self.words.len().saturating_sub(1);
        let whole = places == 0 && (name.len() == typed || stem == typed);
        if whole { 0 } else { 10 + places + (name.len() as u32).min(80) }
    }
}

/// Costs of where a word is in a name.
const WORD: u32 = 100;
const INSIDE: u32 = 300;

/// The best place of a word in a name: at its start, at the start of a word, or anywhere.
pub(super) fn place(name: &[u8], word: &[u8]) -> Option<u32> {
    let mut best = None;
    for at in memchr::memmem::find_iter(name, word) {
        match at {
            0 => return Some(0),
            _ if starts_word(name, at) => return Some(WORD),
            _ => best = Some(INSIDE),
        }
    }
    best
}

/// Whether a word starts here: after a sign or a space, or where figures follow letters.
fn starts_word(name: &[u8], at: usize) -> bool {
    let (before, first) = (name[at - 1], name[at]);
    before.is_ascii() && !before.is_ascii_alphanumeric() || before.is_ascii_digit() != first.is_ascii_digit() && before.is_ascii()
}

/// The parts of a name that were typed, as places in its bytes, for drawing them stronger.
pub fn marks(name: &str, query: &Query) -> Vec<(usize, usize)> {
    let (mut text, mut from) = (String::new(), Vec::new());
    for (at, c) in name.char_indices() {
        if let Some(f) = fold(c) {
            for _ in 0..f.len_utf8() {
                from.push((at, at + c.len_utf8()));
            }
            text.push(f);
        }
    }
    let mut on = vec![false; name.len()];
    for word in &query.words {
        let all: Vec<usize> = memchr::memmem::find_iter(text.as_bytes(), word.as_bytes()).collect();
        // The place that counted.
        let best = all.iter().copied().find(|at| *at == 0 || starts_word(text.as_bytes(), *at)).or(all.first().copied());
        if let Some(at) = best {
            let (start, end) = (from[at].0, from[at + word.len() - 1].1);
            on[start..end].fill(true);
        }
    }
    let mut out: Vec<(usize, usize)> = Vec::new();
    for (i, _) in on.iter().enumerate().filter(|(_, on)| **on) {
        match out.last_mut() {
            Some(last) if last.1 == i => last.1 = i + 1,
            _ => out.push((i, i + 1)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_have_one_form() {
        assert_eq!(folded("گزارش كلي ۱۴۰۳.PDF"), "گزارش کلی 1403.pdf");
        assert_eq!(folded("می\u{200C}خواهم"), "میخواهم");
        assert_eq!(folded("آهنگ"), folded("اهنگ"));
    }

    #[test]
    fn words_come_in_any_order() {
        let q = Query::new("  2160 HOLIDAY ");
        assert!(q.score("holiday film 2160p.mkv").is_some());
        assert!(q.score("holiday film.mkv").is_none());
        assert_eq!(Query::new("*.pdf").words, [".pdf"]);
        assert!(Query::new(" * ").is_empty());
    }

    #[test]
    fn better_places_go_first() {
        let q = Query::new("report");
        let order = ["report.docx", "report final.docx", "monthly report.pdf", "myreport.txt"];
        let scores: Vec<_> = order.iter().map(|n| q.score(n).unwrap()).collect();
        assert!(scores.is_sorted_by(|a, b| a < b), "{scores:?}");
        // "2" starts a word in "v2".
        assert!(Query::new("2").score("v2 plan.txt") < Query::new("2").score("12 plan.txt"));
    }

    #[test]
    fn marks_are_on_the_shown_name() {
        let cut = |name: &str, typed: &str| marks(name, &Query::new(typed)).iter().map(|(a, b)| name[*a..*b].to_owned()).collect::<Vec<_>>();
        assert_eq!(cut("Holiday Film 2160p.mkv", "film hol"), ["Hol", "Film"]);
        assert_eq!(cut("گزارش كلي.pdf", "کلی"), ["كلي"]);
        assert_eq!(cut("می\u{200C}خواهم.txt", "میخ"), ["می\u{200C}خ"]);
        // The start of a word is what counted, not the first place.
        assert_eq!(cut("myreport report.txt", "report").len(), 1);
        assert_eq!(marks("myreport report.txt", &Query::new("report")), [(9, 15)]);
    }
}
