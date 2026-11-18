//! The second language, and text that runs from right to left.
//!
//! The program writes everything in English. Text is translated only at the moment it is drawn
//! or put in the report, by looking it up in `fa.rs`. So a result found an hour ago follows a
//! change of language too. Entries with `{}` match any text in that place, such as a number or
//! the name of a part, and put it into the translation.

use eframe::egui::{
    Align, Color32, FontId, Galley, Painter,
    text::{LayoutJob, LayoutSection, TextFormat},
};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap};
use std::ffi::{CString, c_char};
use std::ops::Range;
use std::sync::{Arc, OnceLock};
use unicode_bidi::{BidiClass, BidiInfo, Level, bidi_class};

thread_local! {
    /// Only the thread of the window draws text or writes the report.
    static FARSI: Cell<bool> = const { Cell::new(false) };
}

pub fn set_farsi(on: bool) {
    FARSI.set(on);
}

/// Farsi is also what decides the direction of the whole window.
pub fn farsi() -> bool {
    FARSI.get()
}

struct Template {
    /// The fixed text around the places.
    parts: Vec<&'static str>,
    farsi: &'static str,
}

struct Catalog {
    exact: HashMap<&'static str, &'static str>,
    /// The most specific first.
    templates: Vec<Template>,
}

fn catalog() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let mut c = Catalog { exact: HashMap::new(), templates: Vec::new() };
        for (english, farsi) in crate::fa::TEXT {
            if english.contains("{}") {
                c.templates.push(Template { parts: english.split("{}").collect(), farsi });
            } else {
                c.exact.insert(english, farsi);
            }
        }
        let fixed = |t: &Template| t.parts.iter().map(|p| p.len()).sum::<usize>();
        c.templates.sort_by_key(|t| std::cmp::Reverse(fixed(t)));
        c
    })
}

thread_local! {
    static DONE: RefCell<HashMap<String, String>> = RefCell::default();
    static MISSING: RefCell<BTreeSet<String>> = RefCell::default();
}

/// Texts that were shown in Farsi without a translation, for the tour to report.
pub fn missing() -> Vec<String> {
    MISSING.with_borrow(|m| m.iter().cloned().collect())
}

/// The name of a language by its code, such as "eng" or "fa", in the chosen language. From the
/// language data of Windows.
pub fn language(code: &str) -> Option<String> {
    type Name = unsafe extern "C" fn(*const c_char, *const c_char, *mut u16, i32, *mut i32) -> i32;
    static NAME: OnceLock<Option<Name>> = OnceLock::new();
    // Many films carry the older codes, after the English names.
    const OLDER: [(&str, &str); 20] = [
        ("alb", "sq"), ("arm", "hy"), ("baq", "eu"), ("bur", "my"), ("chi", "zh"), ("cze", "cs"), ("dut", "nl"), ("fre", "fr"),
        ("geo", "ka"), ("ger", "de"), ("gre", "el"), ("ice", "is"), ("mac", "mk"), ("mao", "mi"), ("may", "ms"), ("per", "fa"),
        ("rum", "ro"), ("slo", "sk"), ("tib", "bo"), ("wel", "cy"),
    ];
    let code = code.trim().to_ascii_lowercase();
    if code.is_empty() || matches!(&*code, "und" | "mul" | "zxx" | "mis" | "unk") {
        return None;
    }
    let newer = OLDER.iter().find(|(old, _)| *old == code).map_or(&*code, |(_, new)| new);
    let name = (*NAME.get_or_init(|| unsafe { crate::win::system_fn("icu.dll", "uloc_getDisplayLanguage") }))?;
    let (of, inside) = (CString::new(newer).ok()?, if farsi() { c"fa" } else { c"en" });
    let (mut text, mut status) = ([0u16; 64], 0);
    let len = unsafe { name(of.as_ptr(), inside.as_ptr(), text.as_mut_ptr(), text.len() as i32, &mut status) };
    let found = String::from_utf16_lossy(text.get(..usize::try_from(len).ok()?)?);
    // Unknown codes come back as they are.
    (status <= 0 && !found.is_empty() && found != newer).then_some(found)
}

/// The text in the chosen language.
pub fn tr(text: &str) -> String {
    if !farsi() || text.is_empty() {
        return text.to_owned();
    }
    if let Some(known) = DONE.with_borrow(|d| d.get(text).cloned()) {
        return known;
    }
    let translated = to_farsi(text).unwrap_or_else(|| {
        if text.chars().any(|c| c.is_ascii_alphabetic()) {
            MISSING.with_borrow_mut(|m| m.insert(text.to_owned()));
        }
        keep_order(text)
    });
    DONE.with_borrow_mut(|d| {
        // Counters and clocks make new texts all the time.
        if d.len() > 4000 {
            d.clear();
        }
        d.insert(text.to_owned(), translated.clone());
    });
    translated
}

pub fn to_farsi(text: &str) -> Option<String> {
    if is_number(text) {
        return Some(digits(text));
    }
    if is_count(text) {
        return Some(digits(text).replace(',', "\u{066C}"));
    }
    lookup(text).or_else(|| sentences(text)).or_else(|| list(text))
}

/// "2.4 GHz, 5 GHz", if every part is known.
fn list(text: &str) -> Option<String> {
    let parts: Option<Vec<_>> = text.contains(", ").then(|| text.split(", ").map(to_farsi).collect())?;
    Some(parts?.join("، "))
}

fn lookup(text: &str) -> Option<String> {
    let c = catalog();
    if let Some(found) = c.exact.get(text) {
        return Some((*found).to_owned());
    }
    // A fault from a list, put in the report as a sentence.
    if let Some(found) = text.strip_suffix('.').and_then(|t| c.exact.get(t)) {
        return Some(format!("{found}."));
    }
    c.templates.iter().find_map(|t| {
        let places = capture(&t.parts, text)?;
        let mut out = t.farsi.to_owned();
        for (i, place) in places.iter().enumerate() {
            let value = keep_order(&to_farsi(place).unwrap_or_else(|| (*place).to_owned()));
            out = if out.contains("{}") {
                out.replacen("{}", &value, 1)
            } else {
                out.replace(&format!("{{{i}}}"), &value)
            };
        }
        Some(out)
    })
}

/// Unseen marks around a piece that is written from left to right, whatever stands beside it.
const MARKS: [char; 2] = ['\u{2066}', '\u{2069}'];

/// Names and dates read from left to right as a whole. Without this, the "1.0" of "1.0 TB" and
/// the year of a date would end up on the other side of the rest.
fn keep_order(text: &str) -> String {
    let farsi = text.chars().any(|c| matches!(bidi_class(c), BidiClass::AL | BidiClass::R));
    let figure = !text.contains(|c: char| c.is_ascii_alphabetic() || c == ' ' || c == '-');
    if farsi || figure {
        text.to_owned()
    } else {
        format!("{}{text}{}", MARKS[0], MARKS[1])
    }
}

/// A name that ends in a sign, such as "C:", so that the sign stays at its end in Farsi.
pub fn whole(name: &str) -> String {
    if farsi() { format!("{}{name}{}", MARKS[0], MARKS[1]) } else { name.to_owned() }
}

/// Kept apart from what stands beside it, in the direction that it has itself.
pub fn own_way(text: &str) -> String {
    if text.contains(char::is_alphabetic) && !is_rtl(text) { whole(text) } else { text.to_owned() }
}

/// Findings are joined into one text, so translate it sentence by sentence. An entry may hold
/// more than one sentence, so the longest run that is known goes first.
fn sentences(text: &str) -> Option<String> {
    let ends: Vec<usize> = text.match_indices(". ").map(|(i, _)| i + 1).chain([text.len()]).collect();
    if ends.len() < 2 {
        return None;
    }
    let (mut from, mut out, mut any) = (0, Vec::new(), false);
    while from < text.len() {
        let known = ends.iter().rev().filter(|e| **e > from && !(from == 0 && **e == text.len())).find_map(|e| {
            lookup(&text[from..*e]).map(|t| (*e, t))
        });
        let (end, piece) = known.map(|(e, t)| (e, Some(t))).unwrap_or_else(|| {
            (*ends.iter().find(|e| **e > from).unwrap(), None)
        });
        any |= piece.is_some();
        out.push(piece.unwrap_or_else(|| text[from..end].to_owned()));
        from = (end + 1).min(text.len());
    }
    any.then(|| out.join(" "))
}

/// What stands in the places of a template, if the text fits it.
fn capture<'a>(parts: &[&str], text: &'a str) -> Option<Vec<&'a str>> {
    let (first, rest) = parts.split_first()?;
    let (last, middle) = rest.split_last()?;
    let mut left = text.strip_prefix(first)?.strip_suffix(last)?;
    let mut places = Vec::new();
    for part in middle {
        // One character at least, so that two places in a row cannot both be empty.
        let skip = left.chars().next()?.len_utf8();
        let at = skip + left.get(skip..)?.find(part)?;
        places.push(&left[..at]);
        left = &left[at + part.len()..];
    }
    places.push(left);
    places.iter().all(|p| !p.is_empty() && !p.contains(". ")).then_some(places)
}

/// Short figures only: a serial number must stay as it is printed on the case.
fn is_number(text: &str) -> bool {
    text.len() <= 7
        && text.contains(|c: char| c.is_ascii_digit())
        // "0.1.0" is a version.
        && text.matches('.').count() < 2
        && text.chars().all(|c| c.is_ascii_digit() || ".%-/".contains(c))
}

/// A count in groups of three, such as "1,287,348".
fn is_count(text: &str) -> bool {
    let mut groups = text.split(',');
    let first = groups.next().unwrap_or("");
    text.contains(',')
        && (1..=3).contains(&first.len())
        && first.chars().all(|c| c.is_ascii_digit())
        && groups.all(|g| g.len() == 3 && g.chars().all(|c| c.is_ascii_digit()))
}

/// A time or date, with the digits of the language.
pub fn numerals(text: &str) -> String {
    if farsi() { digits(text) } else { text.to_owned() }
}

pub fn digits(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '0'..='9' => char::from_u32('۰' as u32 + c as u32 - '0' as u32).unwrap(),
            '.' => '٫',
            '%' => '٪',
            c => c,
        })
        .collect()
}

/// Lays out text that is already translated. Farsi lines are broken here and put in visual
/// order, because the text engine joins the letters but knows nothing about direction.
pub fn layout(p: &Painter, text: &str, font: FontId, color: Color32, width: f32) -> Arc<Galley> {
    layout_way(p, text, font, color, width, farsi())
}

/// The first letter that has a direction is written from right to left.
pub fn is_rtl(text: &str) -> bool {
    text.chars()
        .map(bidi_class)
        .find(|c| matches!(c, BidiClass::L | BidiClass::R | BidiClass::AL))
        .is_some_and(|c| c != BidiClass::L)
}

/// As [`layout`], but right to left when `rtl`, whatever the language of the program: for names
/// and subtitles, which are in their own language.
pub fn layout_way(p: &Painter, text: &str, font: FontId, color: Color32, width: f32, rtl: bool) -> Arc<Galley> {
    crate::ui::need(p.ctx(), text);
    if !rtl {
        return p.layout_job(LayoutJob::simple(text.to_owned(), font, color, width));
    }
    let measure = |word: &str| p.layout_no_wrap(word.replace(MARKS, ""), font.clone(), color).size().x;
    let space = measure("a a") - measure("aa");
    let mut job = LayoutJob { halign: Align::RIGHT, ..Default::default() };
    job.wrap.max_width = f32::INFINITY;
    let format = TextFormat { font_id: font.clone(), color, ..Default::default() };
    for paragraph in text.split('\n') {
        for line in lines(paragraph, width, space, measure) {
            let end = (!job.text.is_empty()).then(|| "\n".to_owned());
            for run in end.into_iter().chain(visual_runs(paragraph, line)) {
                // Not `append`: it joins pieces of the same format, which would then be
                // shaped as one, in the direction of the first.
                let start = job.text.len();
                job.text += &run;
                job.sections.push(LayoutSection::new(start.into()..job.text.len().into(), format.clone()));
            }
        }
    }
    p.layout_job(job)
}

/// Where each line begins and ends, in reading order.
fn lines(text: &str, width: f32, space: f32, measure: impl Fn(&str) -> f32) -> Vec<Range<usize>> {
    let mut lines = Vec::new();
    let (mut start, mut end, mut used, mut at) = (0, 0, 0.0, 0);
    for word in text.split_inclusive(' ') {
        let bare = word.trim_end_matches(' ');
        let wide = measure(bare);
        if end > start && used + space + wide > width + 0.5 {
            lines.push(start..end);
            (start, used) = (at, 0.0);
        }
        used += wide + if end > start && used > 0.0 { space } else { 0.0 };
        at += word.len();
        end = at - (word.len() - bare.len());
    }
    lines.push(start..end.max(start));
    lines
}

/// Pieces of one line from left to right. Each piece has one direction.
fn visual_runs(text: &str, line: Range<usize>) -> Vec<String> {
    let info = BidiInfo::new(text, Some(Level::rtl()));
    let Some(paragraph) = info.paragraphs.first() else { return Vec::new() };
    if line.is_empty() {
        return Vec::new();
    }
    let (levels, runs) = info.visual_runs(paragraph, line);
    runs.into_iter()
        .flat_map(|run| {
            let piece = &text[run.clone()].replace(MARKS, "");
            let letters = piece.chars().any(|c| matches!(bidi_class(c), BidiClass::AL | BidiClass::R));
            if !levels[run.start].is_rtl() {
                figures(piece)
            } else if letters {
                words(piece)
            } else {
                // The text engine turns pieces with letters round, but not lone punctuation.
                vec![piece.chars().rev().map(mirrored).collect()]
            }
        })
        .collect()
}

/// Words from right to left, each a piece of its own. The font of the letters may lack the spaces
/// and dots between them, and the text engine turns round only what comes from one font.
fn words(piece: &str) -> Vec<String> {
    let between = |c: char| c == ' ' || c.is_ascii_punctuation() || c == '…';
    let mut out: Vec<String> = Vec::new();
    let mut was = None;
    for c in piece.chars() {
        match out.last_mut() {
            Some(last) if was == Some(between(c)) => last.push(c),
            _ => out.push(c.into()),
        }
        was = Some(between(c));
    }
    out.reverse();
    out.into_iter().map(|p| if p.starts_with(between) { p.chars().rev().map(mirrored).collect() } else { p }).collect()
}

/// Persian digits are written from left to right, but the text engine takes them for Arabic
/// letters and turns them round. So they go in backwards, apart from any Latin text beside them.
fn figures(piece: &str) -> Vec<String> {
    let digit = |c: &char| ('۰'..='۹').contains(c);
    let chars: Vec<char> = piece.chars().collect();
    let (mut out, mut i) = (Vec::new(), 0);
    while i < chars.len() {
        let is_figure = digit(&chars[i]);
        let mut end = i + 1;
        if is_figure {
            // Signs inside a figure, and a percent sign after it, belong to it.
            while end < chars.len()
                && (digit(&chars[end])
                    || chars[end] == '٪'
                    || ("٫/.:-".contains(chars[end]) && chars.get(end + 1).is_some_and(digit)))
            {
                end += 1;
            }
            out.push(chars[i..end].iter().rev().collect());
        } else {
            while end < chars.len() && !digit(&chars[end]) {
                end += 1;
            }
            out.push(chars[i..end].iter().collect());
        }
        i = end;
    }
    out
}

fn mirrored(c: char) -> char {
    match c {
        '(' => ')',
        ')' => '(',
        '[' => ']',
        ']' => '[',
        '«' => '»',
        '»' => '«',
        c => c,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The number of a file stays before its name, also in a line that goes from right to left.
    #[test]
    fn names_that_begin_with_a_number_keep_their_order() {
        let shown = |text: &str| visual_runs(text, 0..text.len()).concat().replace(MARKS, "");
        assert_eq!(shown("1 letter"), "letter 1");
        assert_eq!(shown(&format!("{}1 letter{}", MARKS[0], MARKS[1])), "1 letter");
    }

    #[test]
    fn places_are_found_and_filled() {
        assert_eq!(capture(&["", " of ", " GB"], "2.4 of 32 GB"), Some(vec!["2.4", "32"]));
        assert_eq!(capture(&["", " is healthy."], "A is healthy. B is healthy."), None);
        assert_eq!(capture(&["Port ", ": ", ""], "Port 3.1: Stick"), Some(vec!["3.1", "Stick"]));
        assert_eq!(to_farsi("Checking Camera").unwrap(), "در حال بررسی دوربین");
    }

    #[test]
    fn figures_change_but_serial_numbers_do_not() {
        assert_eq!(to_farsi("2.4%").unwrap(), "۲٫۴٪");
        assert_eq!(to_farsi("0123456789"), None);
        assert_eq!(to_farsi("1,287,348").unwrap(), "۱٬۲۸۷٬۳۴۸");
        assert_eq!(to_farsi("12,34"), None);
    }

    #[test]
    fn joined_findings_are_translated_one_by_one() {
        let text = "Battery holds 60% of its original charge, so expect shorter runtime. It has been through 900 charge cycles.";
        let farsi = to_farsi(text).unwrap();
        assert!(!farsi.contains(|c: char| c.is_ascii_alphabetic()), "{farsi}");
        assert!(farsi.contains("۹۰۰") && farsi.contains("۶۰"));
        let mixed = to_farsi("Samsung SSD 980 is healthy. Nobody translated this.").unwrap();
        assert!(mixed.contains("Samsung SSD 980") && mixed.ends_with("Nobody translated this."));
    }

    #[test]
    fn lines_break_between_words_in_reading_order() {
        let text = "یک دو سه چهار";
        let found = lines(text, 6.0, 1.0, |w| w.chars().count() as f32);
        let found: Vec<_> = found.into_iter().map(|r| &text[r]).collect();
        assert_eq!(found, ["یک دو", "سه", "چهار"]);
    }

    #[test]
    fn mixed_lines_read_from_the_right() {
        let text = "کارت RTX 3080 سالم است";
        let runs = visual_runs(text, 0..text.len());
        // From left to right, with every Farsi word on its own.
        let runs: Vec<&str> = runs.iter().map(|r| r.trim()).filter(|r| !r.is_empty()).collect();
        assert_eq!(runs, ["است", "سالم", "RTX 3080", "کارت"]);
    }

    /// Titles come in every script. None of their letters may be an empty box.
    #[test]
    fn letters_of_other_scripts_have_a_font() {
        use eframe::egui;
        let ctx = egui::Context::default();
        crate::ui::install(&ctx, false);
        let titles = ["『グランド・セフト・オートVI』トレーラー", "公式", "流浪地球", "기생충", "Дюна", "दंगल", "ฉลาดเกมส์โกง", "𝗙𝘂𝗹𝗹 𝗠𝗼𝘃𝗶𝗲"];
        let mut lacking = Vec::new();
        for round in 0..2 {
            let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
                for title in titles {
                    layout_way(ui.painter(), title, FontId::proportional(14.0), Color32::BLACK, f32::INFINITY, false);
                    let odd = |c: &char| !c.is_whitespace() && !ui.fonts_mut(|f| f.has_glyph(&FontId::proportional(14.0), *c));
                    if round == 1 {
                        lacking.extend(title.chars().filter(odd));
                    }
                }
            });
        }
        assert!(lacking.is_empty(), "{lacking:?}");
    }

    /// Where each character lands on the screen, with the fonts that the window uses.
    fn drawn(text: &str) -> String {
        use eframe::egui;
        let ctx = egui::Context::default();
        crate::ui::install(&ctx, false);
        let mut shown = Vec::new();
        for _ in 0..2 {
            let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
                let g = layout_way(ui.painter(), text, FontId::proportional(14.0), Color32::BLACK, f32::INFINITY, farsi() || is_rtl(text));
                // The text engine pads joined letters with glyphs that have no width and no picture.
                shown = g.rows[0].glyphs.iter().filter(|g| g.advance_width > 0.0).map(|g| (g.pos.x, g.chr)).collect();
            });
        }
        shown.sort_by(|a: &(f32, char), b| a.0.total_cmp(&b.0));
        shown.into_iter().map(|(_, c)| c).collect()
    }

    #[test]
    fn farsi_lands_in_the_right_order_on_screen() {
        set_farsi(true);
        assert_eq!(drawn("۵۲٫۴"), "۵۲٫۴");
        assert_eq!(drawn("۱۸/۵"), "۱۸/۵");
        assert_eq!(drawn("سه"), "هس");
        assert_eq!(drawn("رم ۳۲ سالم"), "ملاس ۳۲ مر");
        assert_eq!(drawn("در RTX 30 است"), "تسا RTX 30 رد");
        assert_eq!(drawn("(سه) در.zip"), "zip.رد )هس(".replace(')', "<").replace('(', ")").replace('<', "("));
        // Names and dates stay whole.
        assert_eq!(drawn(&tr("1.0 TB SATA, hard disk, serial 12_A.")), ".12_A لایرس ،کسید دراه ،1.0 TB SATA".replace(".12_A", "12_A."));
        assert_eq!(drawn(&tr("F15 from 2022-08-12")), "2022-08-12 خیرات ،F15");
        assert_eq!(drawn(&tr("i5-12600K, 10 cores, 16 threads")), "هتشر ۱۶ ،هتسه ۱۰ ،i5-12600K");
        // Every translation has to survive the text engine.
        for (_, farsi) in crate::fa::TEXT {
            let filled = farsi.replace("{}", "۱۲").replace("{0}", "RTX 3080").replace("{1}", "۴٫۵٪").replace("{2}", "A");
            let seen = drawn(&filled);
            let written = |c: &char| c.is_alphanumeric() && bidi_class(*c) != BidiClass::NSM;
            let lost: Vec<char> = filled.chars().filter(|c| written(c) && !seen.contains(*c)).collect();
            // Lam and alef share one picture, under the name of the first of them.
            assert!(lost.iter().all(|c| "اآ".contains(*c)), "{filled} lost {lost:?}");
        }
        set_farsi(false);
        // A Farsi name in the English program, where the spaces come from another font.
        assert_eq!(drawn("گزارش سفر.docx"), "docx.رفس شرازگ");
    }

    /// Every entry must keep its places: a lost one would hide a figure from the buyer.
    #[test]
    fn translations_keep_their_places() {
        for (english, farsi) in crate::fa::TEXT {
            let wanted = english.matches("{}").count();
            let numbered = (0..wanted).filter(|i| farsi.contains(&format!("{{{i}}}"))).count();
            assert!(
                farsi.matches("{}").count() == wanted || numbered == wanted,
                "{english:?} and {farsi:?} have different places"
            );
            let words = english.chars().any(|c| c.is_ascii_lowercase()) && english.contains(' ');
            assert!(farsi.chars().any(|c| c > '\u{600}') || !words, "{english:?}");
        }
        let names: BTreeSet<_> = crate::fa::TEXT.iter().map(|(e, _)| e).collect();
        assert_eq!(names.len(), crate::fa::TEXT.len(), "an entry is there twice");
    }

    /// Reads the program's own source, so that a new English text without a translation fails.
    #[test]
    fn every_text_is_translated() {
        let mut lost = Vec::new();
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        for file in files(&folder) {
            let name = file.file_name().unwrap().to_string_lossy().into_owned();
            if ["fa.rs", "i18n.rs", "icons.rs", "tour.rs", "headless.rs", "main.rs", "wmi.rs", "win.rs", "tests.rs", "old_tests.rs", "scratch.rs"].contains(&name.as_str()) {
                continue;
            }
            let source = std::fs::read_to_string(&file).unwrap();
            let source = source.replace("#[cfg(test)]\npub mod ", "#[cfg(test)]\nmod ");
            let source = source.split("#[cfg(test)]\nmod ").next().unwrap().split("#[cfg(test)]\npub mod tests {").next().unwrap().to_owned();
            for text in literals(&source) {
                let text = text.trim().to_owned();
                if is_for_people(&text) && !crate::fa::NOT_SHOWN.contains(&text.as_str()) && lookup(&text).is_none() {
                    lost.push(format!("{name}: {text}"));
                }
            }
        }
        assert!(lost.is_empty(), "{} texts have no Farsi:\n{}", lost.len(), lost.join("\n"));
    }

    fn files(folder: &std::path::Path) -> Vec<std::path::PathBuf> {
        let mut found = Vec::new();
        for entry in std::fs::read_dir(folder).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                found.extend(files(&path));
            } else if path.extension().is_some_and(|e| e == "rs") {
                found.push(path);
            }
        }
        found
    }

    fn is_for_people(text: &str) -> bool {
        let words = text.contains(' ') && text.chars().any(|c| c.is_ascii_lowercase());
        let word = text.len() > 2
            && text.starts_with(|c: char| c.is_ascii_uppercase())
            && text.chars().skip(1).all(|c| c.is_ascii_lowercase());
        let code = ["\\", "SELECT ", "::", "ROOT", "<", "=\"", ".dll", "#"].iter().any(|c| text.contains(c));
        (words || word) && !code
    }

    /// Ordinary string literals, with every `{…}` turned into `{}`.
    fn literals(source: &str) -> Vec<String> {
        let chars: Vec<char> = source.chars().collect();
        let (mut i, mut found) = (0, Vec::new());
        while i < chars.len() {
            match chars[i] {
                '/' if chars.get(i + 1) == Some(&'/') => {
                    while i < chars.len() && chars[i] != '\n' {
                        i += 1;
                    }
                }
                '\'' if chars.get(i + 1) == Some(&'\\') => {
                    i += 3;
                    while i < chars.len() && chars[i] != '\'' {
                        i += 1;
                    }
                }
                '\'' if chars.get(i + 2) == Some(&'\'') => i += 2,
                // Raw strings hold paths and other names for Windows.
                'r' if chars.get(i + 1) == Some(&'"') && !(i > 0 && chars[i - 1].is_alphanumeric() && !(chars[i - 1] == 'b' && !(i > 1 && chars[i - 2].is_alphanumeric()))) => {
                    i += 2;
                    while i < chars.len() && chars[i] != '"' {
                        i += 1;
                    }
                }
                'r' if chars.get(i + 1) == Some(&'#') && chars.get(i + 2) == Some(&'"') => {
                    i += 3;
                    while i + 1 < chars.len() && !(chars[i] == '"' && chars[i + 1] == '#') {
                        i += 1;
                    }
                    i += 1;
                }
                '"' => {
                    let mut text = String::new();
                    i += 1;
                    while i < chars.len() && chars[i] != '"' {
                        match (chars[i], chars.get(i + 1)) {
                            ('\\', Some('\n')) => {
                                i += 1;
                                while chars[i + 1].is_whitespace() {
                                    i += 1;
                                }
                            }
                            ('\\', Some('u')) => {
                                while chars[i] != '}' {
                                    i += 1;
                                }
                                text.push('?');
                            }
                            ('\\', Some(c)) => {
                                text.push(if *c == 'n' { '\n' } else { *c });
                                i += 1;
                            }
                            ('{', Some('{')) | ('}', Some('}')) => {
                                text.push(chars[i]);
                                i += 1;
                            }
                            // One that is not closed before the end is just a sign.
                            ('{', _) if chars[i..].iter().find(|c| matches!(c, '}' | '"')) != Some(&'}') => text.push('{'),
                            ('{', _) => {
                                while chars[i] != '}' {
                                    i += 1;
                                }
                                text.push_str("{}");
                            }
                            (c, _) => text.push(c),
                        }
                        i += 1;
                    }
                    found.push(text);
                }
                _ => {}
            }
            i += 1;
        }
        found
    }

    #[test]
    fn literals_are_read_like_the_compiler_does() {
        let source = "let a = \"Port {n:.1}: \\\n      {}\"; // \"not this\"\nlet b = '\"'; f(\"It\\\"s {{x}}\")";
        assert_eq!(literals(source), ["Port {}: {}", "It\"s {x}"]);
    }
}
