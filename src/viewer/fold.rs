//! How words are compared when somebody looks for them. Small and large letters, the ways to write a Farsi letter, and
//! the ends of lines make no difference.

use unicode_bidi::{BidiClass, bidi_class};

fn is_farsi(c: char) -> bool {
    bidi_class(c) == BidiClass::AL
}

/// As it is compared, with the place that each letter had.
pub fn fold(text: &[char]) -> (Vec<char>, Vec<u32>) {
    let (mut out, mut places) = (Vec::with_capacity(text.len()), Vec::with_capacity(text.len()));
    let mut n = 0;
    while n < text.len() {
        let c = text[n];
        let here = n as u32;
        n += 1;
        let c = match c {
            // A word that was cut at the end of a line.
            '-' | '\u{2010}' if text.get(n) == Some(&'\n') && n > 1 && text[n - 2].is_alphabetic() && text.get(n + 1).is_some_and(|c| c.is_lowercase()) => {
                n += 1;
                continue;
            }
            // Farsi is written with a space, half of one or none between the parts of a word.
            c if c.is_whitespace() && out.last().is_some_and(|c| is_farsi(*c)) && text[n..].iter().find(|c| !c.is_whitespace()).is_some_and(|c| is_farsi(*c)) => continue,
            c if c.is_whitespace() => {
                if out.last() != Some(&' ') {
                    out.push(' ');
                    places.push(here);
                }
                continue;
            }
            'ي' | 'ى' | 'ئ' => 'ی',
            'ك' => 'ک',
            // Some fonts have one shape for all of them.
            'ھ' | 'ہ' | 'ە' => 'ه',
            'أ' | 'إ' | 'آ' | 'ٱ' => 'ا',
            'ؤ' => 'و',
            'ة' | 'ۀ' => 'ه',
            '۰'..='۹' => char::from(b'0' + (c as u32 - '۰' as u32) as u8),
            '٠'..='٩' => char::from(b'0' + (c as u32 - '٠' as u32) as u8),
            '\u{2018}' | '\u{2019}' => '\'',
            '\u{201C}' | '\u{201D}' => '"',
            '\u{2010}'..='\u{2015}' => '-',
            '\u{640}' | '\u{200C}' | '\u{200D}' | '\u{AD}' => continue,
            c if bidi_class(c) == BidiClass::NSM => continue,
            c => c,
        };
        for c in c.to_lowercase().filter(|c| bidi_class(*c) != BidiClass::NSM) {
            out.push(c);
            places.push(here);
        }
    }
    (out, places)
}

/// What is looked for, ready to be compared.
pub fn asked(words: &str) -> Vec<char> {
    fold(&words.trim().chars().collect::<Vec<_>>()).0
}

/// Where the words stand in a text: the first letter, and the one after the last.
pub fn places(asked: &[char], text: &[char]) -> Vec<(u32, u32)> {
    let mut found = Vec::new();
    if asked.is_empty() {
        return found;
    }
    let (text, places) = fold(text);
    let mut at = 0;
    while at + asked.len() <= text.len() {
        if text[at] == asked[0] && text[at..].starts_with(asked) {
            found.push((places[at], places[at + asked.len() - 1] + 1));
            at += asked.len();
        } else {
            at += 1;
        }
    }
    found
}
