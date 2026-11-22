//! Subtitles from files, drawn by the program over the picture. SRT and WebVTT are read here, and
//! the other kinds through FFmpeg.

use super::ffmpeg::{self, Decoder, How, Input};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use windows::Win32::Globalization::{GetACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar};

/// The kinds of files taken, the usual ones first.
pub const ENDINGS: [&str; 8] = ["srt", "vtt", "ass", "ssa", "smi", "sami", "sub", "txt"];

#[derive(Clone, Debug, PartialEq)]
pub struct Cue {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

#[derive(Clone, Debug, Default)]
pub struct Subtitles {
    pub path: String,
    cues: Vec<Cue>,
}

impl Subtitles {
    pub fn load(path: &str) -> Option<Self> {
        const MOST: u64 = 20 << 20;
        if std::fs::metadata(path).ok()?.len() > MOST {
            return None;
        }
        let mut cues = parse(&read(&std::fs::read(path).ok()?));
        if cues.is_empty() {
            cues = through_ffmpeg(path);
        }
        (!cues.is_empty()).then(|| Self { path: path.to_owned(), cues })
    }

    /// The text to show at `time`, in seconds.
    pub fn at(&self, time: f64) -> Option<String> {
        all_at(&self.cues, time)
    }
}

/// Everything that is said at `time`, the first above. `cues` are in the order of their start.
pub fn all_at(cues: &[Cue], time: f64) -> Option<String> {
    let started = cues.partition_point(|c| c.start <= time);
    let mut lines: Vec<&str> = Vec::new();
    for cue in cues[started.saturating_sub(40)..started].iter().filter(|c| time < c.end) {
        // Shadows and glows are often the same words once more.
        lines.extend(cue.text.lines().filter(|l| !lines.contains(l)).collect::<Vec<_>>());
    }
    // Signs in a drawn film can come by the dozen.
    lines.truncate(6);
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// The text of a file. Most are UTF-8. Older ones are in the Windows code page of their language,
/// which they do not name.
pub fn read(bytes: &[u8]) -> String {
    let wide = |of: fn([u8; 2]) -> u16| bytes[2..].chunks_exact(2).map(|b| of([b[0], b[1]])).collect::<Vec<u16>>();
    match bytes {
        [0xFF, 0xFE, ..] => return String::from_utf16_lossy(&wide(u16::from_le_bytes)),
        [0xFE, 0xFF, ..] => return String::from_utf16_lossy(&wide(u16::from_be_bytes)),
        _ => {}
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.to_owned();
    }
    const LATIN: u32 = 1252;
    const ARABIC: u32 = 1256;
    // In Latin languages few letters are outside plain English. Where most are, it is the script
    // of this Windows, or else Farsi or Arabic.
    let letters = bytes.iter().filter(|b| b.is_ascii_alphabetic()).count();
    let others = bytes.iter().filter(|b| **b >= 0x80).count();
    let page = match unsafe { GetACP() } {
        _ if others < letters => LATIN,
        LATIN | 65001 => ARABIC,
        own => own,
    };
    let none = MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0);
    unsafe {
        let mut text = vec![0u16; MultiByteToWideChar(page, none, bytes, None).max(0) as usize];
        let len = MultiByteToWideChar(page, none, bytes, Some(&mut text)).max(0) as usize;
        String::from_utf16_lossy(&text[..len])
    }
}

/// The words of a subtitle file of another kind.
fn through_ffmpeg(path: &str) -> Vec<Cue> {
    let Ok(mut input) = Input::open(path, &Arc::new(AtomicBool::new(false))) else { return Vec::new() };
    let Some(parameters) = input.best(ffmpeg::AVMEDIA_TYPE_SUBTITLE).and_then(|i| input.parameters(i)) else { return Vec::new() };
    let Ok(mut decoder) = Decoder::open(&parameters, How::One) else { return Vec::new() };
    let base = ffmpeg::seconds(parameters.base);
    let mut cues = Vec::new();
    while let Ok(packet) = input.read() {
        let p = packet.get();
        let start = p.pts as f64 * base;
        let lasts = if p.duration > 0 { p.duration as f64 * base } else { 4.0 };
        decoder.subtitle(&packet, |sub| {
            let text = ffmpeg::all_words(sub);
            if !text.is_empty() {
                cues.push(Cue { start, end: start + lasts, text });
            }
        });
    }
    cues.sort_by(|a, b| a.start.total_cmp(&b.start));
    cues
}

/// The words of a line of ASS, "0,0,Default,,0,0,0,,{\an8}Words\Nbelow", without its styles and
/// without what draws shapes.
pub fn from_ass(line: &str) -> String {
    let line = line.splitn(9, ',').nth(8).unwrap_or(line);
    let (mut out, mut drawing) = (String::new(), false);
    let mut rest = line;
    while let Some(c) = rest.chars().next() {
        if c == '{' && let Some(end) = rest.find('}') {
            for order in rest[1..end].split('\\') {
                // "p1" starts a shape and "p0" ends it. "pos" and "pbo" are other orders.
                if let Some(Ok(n)) = order.strip_prefix('p').map(|n| n.trim().parse::<u32>()) {
                    drawing = n > 0;
                }
            }
            rest = &rest[end + 1..];
            continue;
        }
        let (add, len) = match rest.get(..2) {
            Some("\\N" | "\\n") => ('\n', 2),
            Some("\\h") => (' ', 2),
            _ => (c, c.len_utf8()),
        };
        if !drawing {
            out.push(add);
        }
        rest = &rest[len..];
    }
    let lines: Vec<&str> = out.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    lines.join("\n")
}

/// "00:01:02,500" or "01:02.500" in seconds.
fn time(text: &str) -> Option<f64> {
    let text = text.trim().replace(',', ".");
    let mut seconds = 0.0;
    for part in text.split(':') {
        seconds = seconds * 60.0 + part.trim().parse::<f64>().ok()?;
    }
    Some(seconds)
}

/// SRT and WebVTT both put "start --> end" over the lines of text.
pub fn parse(text: &str) -> Vec<Cue> {
    let text = text.trim_start_matches('\u{FEFF}').replace("\r\n", "\n").replace('\r', "\n");
    let mut cues = Vec::new();
    for block in text.split("\n\n") {
        let mut lines = block.lines().skip_while(|l| !l.contains("-->"));
        let Some(timing) = lines.next() else { continue };
        let mut ends = timing.split("-->");
        let (Some(start), Some(end)) = (ends.next().and_then(time), ends.next().and_then(|e| time(e.split_whitespace().next()?))) else {
            continue;
        };
        let words: Vec<String> = lines.map(strip_tags).filter(|l| !l.trim().is_empty()).collect();
        if !words.is_empty() {
            cues.push(Cue { start, end, text: words.join("\n") });
        }
    }
    cues.sort_by(|a, b| a.start.total_cmp(&b.start));
    cues
}

/// Without <i>, <b>, <font ...> and {\an8}-style marks.
fn strip_tags(line: &str) -> String {
    let mut out = String::new();
    let mut skip: Option<char> = None;
    for c in line.chars() {
        match (skip, c) {
            (None, '<') => skip = Some('>'),
            (None, '{') => skip = Some('}'),
            (Some(close), c) if c == close => skip = None,
            (Some(_), _) => {}
            (None, c) => out.push(c),
        }
    }
    out
}

pub fn is_subtitle(path: &Path) -> bool {
    path.extension().is_some_and(|e| ENDINGS.iter().any(|known| e.eq_ignore_ascii_case(known) && *known != "txt"))
}

/// Subtitle files beside a video that belong to it: "Film.srt", "Film.en.srt", "Film.fa.vtt".
pub fn beside(video: &str) -> Vec<String> {
    let path = Path::new(video);
    let (Some(folder), Some(stem)) = (path.parent(), path.file_stem()) else { return Vec::new() };
    let stem = stem.to_string_lossy().to_lowercase();
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    let mut found: Vec<String> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| is_subtitle(p))
        .filter(|p| p.file_stem().is_some_and(|s| s.to_string_lossy().to_lowercase().starts_with(&stem)))
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    found.sort();
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_srt_and_vtt() {
        let srt = "1\r\n00:00:01,000 --> 00:00:03,500\r\n<i>Hello</i>\r\nthere\r\n\r\n2\r\n00:00:04,000 --> 00:00:05,000\r\n{\\an8}Top\r\n";
        let cues = parse(srt);
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[0], Cue { start: 1.0, end: 3.5, text: "Hello\nthere".into() });
        assert_eq!(cues[1].text, "Top");
        let vtt = "WEBVTT\n\n00:01.000 --> 00:02.000 align:start\nFirst\n\nnote\n01:00:00.000 --> 01:00:01.000\nLater\n";
        let cues = parse(vtt);
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[1].start, 3600.0);
        let subs = Subtitles { path: String::new(), cues: parse(srt) };
        assert_eq!(subs.at(2.0).as_deref(), Some("Hello\nthere"));
        assert_eq!(subs.at(3.7), None);
        assert_eq!(subs.at(4.5).as_deref(), Some("Top"));
    }

    #[test]
    fn reads_the_words_of_ass() {
        assert_eq!(from_ass("0,0,Default,,0,0,0,,{\\an8\\pos(3,4)}One, two\\N{\\i1}three{\\i0}"), "One, two\nthree");
        assert_eq!(from_ass("1,0,Sign,,0,0,0,,{\\p1}m 0 0 l 100 0 100 100{\\p0}Shop"), "Shop");
    }

    /// Two people at once, and a shadow that repeats the words.
    #[test]
    fn shows_all_that_is_said() {
        let cue = |start, end, text: &str| Cue { start, end, text: text.into() };
        let cues = [cue(1.0, 9.0, "A"), cue(2.0, 4.0, "B"), cue(2.0, 4.0, "B"), cue(5.0, 6.0, "C")];
        assert_eq!(all_at(&cues, 3.0).as_deref(), Some("A\nB"));
        assert_eq!(all_at(&cues, 5.5).as_deref(), Some("A\nC"));
        assert_eq!(all_at(&cues, 0.5), None);
    }

    #[test]
    fn reads_old_farsi_files() {
        // "سلام" in the Windows code page for Arabic script, and as UTF-16.
        assert_eq!(read(&[0xD3, 0xE1, 0xC7, 0xE3]), "سلام");
        let wide: Vec<u8> = [0xFF, 0xFE].into_iter().chain("سلام".encode_utf16().flat_map(u16::to_le_bytes)).collect();
        assert_eq!(read(&wide), "سلام");
        assert_eq!(read(b"caf\xE9 au lait"), "café au lait");
    }

    #[test]
    fn reads_other_kinds_through_ffmpeg() {
        let folder = crate::scratch::Scratch::new("subs");
        let path = folder.join("a.ass");
        let text = "[Script Info]\nScriptType: v4.00+\n\n[V4+ Styles]\nFormat: Name, Fontname\nStyle: Default,Arial\n\n\
                    [Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n\
                    Dialogue: 0,0:00:01.50,0:00:03.00,Default,,0,0,0,,Hello{\\i1}, you\n";
        std::fs::write(&path, text).unwrap();
        let subs = Subtitles::load(&path.to_string_lossy()).unwrap();
        assert_eq!(subs.cues, [Cue { start: 1.5, end: 3.0, text: "Hello, you".into() }]);
    }
}
