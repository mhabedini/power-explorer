//! MSG, as Outlook keeps a mail: a container in which each fact is a file of its own, whose name is a number.

use super::Head;
use crate::viewer::office::{Office, Parts, rtf};
use crate::viewer::page::What;
use crate::viewer::web::PART;
use crate::viewer::{Result, Trouble, kind};
use encoding_rs::{Encoding, WINDOWS_1252};
use std::io::{Cursor, Read};

/// The names of the files that all of them have.
const FACTS: &str = "__properties_version1.0";
/// Of the files in it, all together.
const MOST: usize = 256 << 20;

type File = cfb::CompoundFile<Cursor<Vec<u8>>>;

/// It is in the same container as the old files of Excel.
pub fn is_one(bytes: &[u8], name: &str) -> bool {
    let wide: Vec<u8> = FACTS.encode_utf16().flat_map(u16::to_le_bytes).collect();
    kind::ending(name) == "msg" || memchr::memmem::find(bytes, &wide).is_some()
}

struct Msg {
    file: File,
    coding: &'static Encoding,
}

impl Msg {
    fn bytes(&mut self, at: &str, name: &str) -> Option<Vec<u8>> {
        let mut stream = self.file.open_stream(format!("{at}/{name}")).ok()?;
        if stream.len() > MOST as u64 {
            return None;
        }
        let mut out = Vec::new();
        stream.read_to_end(&mut out).ok()?;
        Some(out)
    }

    /// A text by its number, in whichever of the two ways it is written.
    fn text(&mut self, at: &str, id: &str) -> Option<String> {
        if let Some(wide) = self.bytes(at, &format!("__substg1.0_{id}001F")) {
            return Some(encoding_rs::UTF_16LE.decode_without_bom_handling(&wide).0.trim_end_matches('\0').to_owned());
        }
        let bytes = self.bytes(at, &format!("__substg1.0_{id}001E"))?;
        Some(self.coding.decode_without_bom_handling(&bytes).0.trim_end_matches('\0').to_owned())
    }

    fn raw(&mut self, at: &str, id: &str) -> Option<Vec<u8>> {
        self.bytes(at, &format!("__substg1.0_{id}0102"))
    }

    /// A number or a time. `skip` is what stands before all of them.
    fn number(&mut self, at: &str, skip: usize, tag: u32) -> Option<u64> {
        let all = self.bytes(at, FACTS)?;
        let one = all.get(skip..)?.chunks_exact(16).find(|c| c[..4] == tag.to_le_bytes())?;
        Some(u64::from_le_bytes(one[8..16].try_into().ok()?))
    }
}

pub fn read(bytes: Vec<u8>) -> Result<Office> {
    let file = File::open(Cursor::new(bytes)).map_err(|_| Trouble::Damaged)?;
    let mut msg = Msg { file, coding: WINDOWS_1252 };
    if !msg.file.is_stream(FACTS) {
        return Err(Trouble::Damaged);
    }
    let page = |n: Option<u64>| n.and_then(|n| codepage::to_encoding(n as u32 as u16));
    let html_coding = page(msg.number("", 32, 0x3FDE_0003));
    msg.coding = page(msg.number("", 32, 0x3FFD_0003)).filter(|c| *c != encoding_rs::UTF_16LE && *c != encoding_rs::UTF_16BE).unwrap_or(WINDOWS_1252);
    let mut said = |id: &str| msg.text("", id).unwrap_or_default();
    let (name, address) = (said("0C1A"), Some(said("5D01")).filter(|a| a.contains('@')).unwrap_or_else(|| said("0C1F")));
    let from = match address.contains('@') && !name.contains(&address) {
        true if name.is_empty() => address,
        true => format!("{name} <{address}>"),
        false => name,
    };
    let mut head = Head { subject: said("0037"), from, to: said("0E04").trim().trim_end_matches(';').into(), copy: said("0E03").trim().trim_end_matches(';').into(), ..Default::default() };
    // When it was sent, or came in: so many tenths of a millionth of a second since 1601.
    let time = msg.number("", 32, 0x0039_0040).filter(|t| *t > 0).or_else(|| msg.number("", 32, 0x0E06_0040));
    head.date = time.and_then(|t| (t / 10_000_000).checked_sub(11_644_473_600)).map(crate::win::local_time).unwrap_or_default();

    let html = msg.raw("", "1013").map(|b| match html_coding {
        Some(coding) if std::str::from_utf8(&b).is_err() || coding == encoding_rs::UTF_8 => coding.decode(&b).0.into_owned(),
        _ => crate::viewer::web::decoded(&b, WINDOWS_1252),
    }).or_else(|| msg.text("", "1013"));
    let rich = msg.raw("", "1009").and_then(|b| unpacked(&b));
    let html = html.or_else(|| rich.as_deref().and_then(html_of));
    let text = msg.text("", "1000").unwrap_or_default();

    let mut parts = Parts::default();
    let mut known = Vec::new();
    let mut names: Vec<String> = msg.file.read_root_storage().filter(|e| e.is_storage() && e.name().starts_with("__attach_version1.0_")).map(|e| e.name().to_owned()).collect();
    names.sort();
    let mut long = 0;
    for (n, at) in names.iter().enumerate().take(2000) {
        let name = ["3707", "3704", "3001"].iter().find_map(|id| msg.text(at, id).filter(|t| !t.trim().is_empty())).unwrap_or_else(|| format!("file {}", n + 1));
        let mut name = super::file_name(&name);
        let id = msg.text(at, "3712").map(|i| i.trim_matches(['<', '>']).to_owned()).filter(|i| !i.is_empty());
        let bytes = msg.raw(at, "3701").filter(|b| long + b.len() <= MOST);
        let Some(bytes) = bytes else {
            // Another mail lies in it as a container of its own.
            if msg.file.is_storage(format!("{at}/__substg1.0_3701000D")) && !name.to_lowercase().ends_with(".msg") {
                name.push_str(".msg");
            }
            head.files.push((name, None));
            continue;
        };
        long += bytes.len();
        let part = format!("{PART}{n}/{name}");
        parts.loose.insert(part.clone(), bytes);
        if let Some(id) = id {
            known.push((id.clone(), part.clone()));
            if html.as_ref().is_some_and(|h| h.contains(&id)) {
                continue;
            }
        }
        head.files.push((name, Some(part)));
    }

    if let Some(html) = html.filter(|h| !h.trim().is_empty()) {
        let mut site = head.site("MSG", html, parts);
        for (id, part) in known {
            site.know(id, part);
        }
        return Ok(Office::Site(Box::new(site)));
    }
    // With its looks, when there is more than the plain text.
    if let Some(rich) = rich.filter(|r| r.starts_with(b"{\\rtf") && memchr::memmem::find(&r[..r.len().min(1000)], b"\\fromtext").is_none()) {
        let ((page, _), loose) = rtf::read(&rich);
        if page.blocks.iter().any(|b| !matches!(b.what, What::Line)) {
            let Office::Page(mut whole, _, about) = head.plain("MSG", &[], Parts::default()) else { return Err(Trouble::Damaged) };
            let (more, links) = (whole.blocks.len() as u32, whole.links.len() as u32);
            let mut below = page;
            shift(&mut below, links);
            whole.links.extend(below.links);
            whole.places.extend(below.places.into_iter().map(|(name, at)| (name, at + more)));
            whole.blocks.extend(below.blocks);
            parts.loose.extend(loose);
            return Ok(Office::Page(whole, parts, about));
        }
    }
    Ok(head.plain("MSG", &[(text, false)], parts))
}

/// The links get other numbers, as some come before them.
fn shift(page: &mut crate::viewer::page::Page, by: u32) {
    for block in &mut page.blocks {
        let words: Vec<&mut crate::viewer::page::Words> = match &mut block.what {
            What::Words(w) | What::Head(_, w) => vec![w],
            What::Table(t) => t.rows.iter_mut().flatten().collect(),
            What::Pictures(all) => {
                all.iter_mut().for_each(|p| p.link = p.link.map(|l| l + by));
                continue;
            }
            _ => continue,
        };
        words.into_iter().flat_map(|w| &mut w.looks).for_each(|(_, look)| look.link = look.link.map(|l| l + by));
    }
}

/// What it begins with, so that even short ones become smaller.
const BEFORE: &[u8] = b"{\\rtf1\\ansi\\mac\\deff0\\deftab720{\\fonttbl;}{\\f0\\fnil \\froman \\fswiss \\fmodern \\fscript \\fdecor MS Sans SerifSymbolArialTimes New RomanCourier{\\colortbl\\red0\\green0\\blue0\r\n\\par \\pard\\plain\\f0\\fs20\\b\\i\\u\\tab\\tx";

/// The packed RTF of a mail.
fn unpacked(bytes: &[u8]) -> Option<Vec<u8>> {
    let number = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().expect("four bytes")));
    let (long, how) = (number(4)? as usize, number(8)?);
    let rest = bytes.get(16..)?;
    if how == u32::from_le_bytes(*b"MELA") {
        return Some(rest[..long.min(rest.len())].to_vec());
    }
    if how != u32::from_le_bytes(*b"LZFu") || long > MOST {
        return None;
    }
    let mut ring = [b' '; 4096];
    ring[..BEFORE.len()].copy_from_slice(BEFORE);
    let mut to = BEFORE.len();
    let mut out = Vec::with_capacity(long.min(16 << 20));
    let mut from = rest.iter().copied();
    'all: while let Some(flags) = from.next() {
        for bit in 0..8 {
            if flags >> bit & 1 == 0 {
                let Some(b) = from.next() else { break 'all };
                out.push(b);
                ring[to] = b;
                to = (to + 1) % 4096;
                continue;
            }
            let (Some(a), Some(b)) = (from.next(), from.next()) else { break 'all };
            let pair = usize::from(a) << 8 | usize::from(b);
            let (at, count) = (pair >> 4, (pair & 15) + 2);
            // It says that it ends by pointing at the place where the next one would go.
            if at == to {
                break 'all;
            }
            for n in 0..count {
                let b = ring[(at + n) % 4096];
                out.push(b);
                ring[to] = b;
                to = (to + 1) % 4096;
            }
        }
        if out.len() > MOST {
            return None;
        }
    }
    Some(out)
}

/// Outlook puts the web page that a mail was into an RTF, from which it can be taken out again.
fn html_of(rtf: &[u8]) -> Option<String> {
    memchr::memmem::find(&rtf[..rtf.len().min(2000)], b"\\fromhtml")?;
    #[derive(Clone, Copy)]
    struct State {
        /// What stands there is for other programs.
        skips: bool,
        /// Only for those that do not know this.
        other: bool,
        unicode: usize,
        coding: &'static Encoding,
        fonts: bool,
    }
    let mut out = String::new();
    let mut raw: Vec<u8> = Vec::new();
    let mut now = State { skips: false, other: false, unicode: 1, coding: WINDOWS_1252, fonts: false };
    let mut usual = WINDOWS_1252;
    let mut open: Vec<State> = Vec::new();
    let mut fonts: std::collections::HashMap<i32, &'static Encoding> = Default::default();
    let mut font = 0;
    let mut skip = 0;
    let mut at = 0;
    let mut starred = false;
    let mut half = 0;
    let flush = |raw: &mut Vec<u8>, out: &mut String, coding: &'static Encoding| if !raw.is_empty() {
        out.push_str(&coding.decode_without_bom_handling(raw).0);
        raw.clear();
    };
    while at < rtf.len() {
        let b = rtf[at];
        at += 1;
        let seen = !now.skips && !now.other && !now.fonts;
        match b {
            b'{' => {
                flush(&mut raw, &mut out, now.coding);
                if open.len() > 2000 {
                    break;
                }
                open.push(now);
                (starred, skip) = (false, 0);
            }
            b'}' => {
                flush(&mut raw, &mut out, now.coding);
                now = open.pop().unwrap_or(now);
                skip = 0;
            }
            b'\r' | b'\n' => {}
            b'\\' => {
                let Some(next) = rtf.get(at).copied() else { break };
                if !next.is_ascii_alphabetic() {
                    at += 1;
                    match next {
                        b'\'' => {
                            let hex = rtf.get(at..at + 2).and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
                            at += 2;
                            if skip > 0 {
                                skip -= 1;
                            } else if seen {
                                raw.extend(hex);
                            }
                        }
                        b'*' => starred = true,
                        b'\\' | b'{' | b'}' if seen => raw.push(next),
                        b'~' if seen => raw.extend(b"&nbsp;"),
                        b'_' if seen => raw.push(b'-'),
                        _ => {}
                    }
                    continue;
                }
                let from = at;
                while rtf.get(at).is_some_and(u8::is_ascii_alphabetic) {
                    at += 1;
                }
                let word = &rtf[from..at];
                let digits = at;
                if rtf.get(at) == Some(&b'-') {
                    at += 1;
                }
                while rtf.get(at).is_some_and(u8::is_ascii_digit) {
                    at += 1;
                }
                let number: Option<i32> = std::str::from_utf8(&rtf[digits..at]).ok().and_then(|n| n.parse().ok());
                if rtf.get(at) == Some(&b' ') {
                    at += 1;
                }
                let is_starred = std::mem::take(&mut starred);
                match word {
                    b"htmltag" => (now.skips, now.other) = (false, false),
                    _ if is_starred => now.skips = true,
                    b"htmlrtf" => {
                        flush(&mut raw, &mut out, now.coding);
                        now.other = number != Some(0);
                    }
                    b"fonttbl" => now.fonts = true,
                    b"colortbl" | b"stylesheet" | b"info" | b"pntext" | b"pict" => now.skips = true,
                    b"ansicpg" => {
                        usual = number.and_then(|n| codepage::to_encoding(n as u16)).unwrap_or(usual);
                        now.coding = usual;
                    }
                    b"f" => {
                        flush(&mut raw, &mut out, now.coding);
                        font = number.unwrap_or(0);
                        if !now.fonts {
                            now.coding = fonts.get(&font).copied().unwrap_or(usual);
                        }
                    }
                    b"fcharset" if now.fonts => if let Some(coding) = number.filter(|n| *n > 1).and_then(rtf::of_charset) {
                        fonts.insert(font, coding);
                    },
                    b"uc" => now.unicode = number.unwrap_or(1).clamp(0, 10) as usize,
                    b"u" => {
                        flush(&mut raw, &mut out, now.coding);
                        if seen {
                            // Letters beyond the first 65536 come in two halves, which stand as numbers until both are there.
                            let unit = number.unwrap_or(0) as u16;
                            match char::from_u32(unit.into()) {
                                Some(c) => out.push(c),
                                None if unit < 0xDC00 => half = unit,
                                None => out.extend(char::decode_utf16([half, unit]).flatten()),
                            }
                        }
                        skip = now.unicode;
                    }
                    b"par" | b"line" if seen => raw.extend(b"\r\n"),
                    b"tab" if seen => raw.push(b'\t'),
                    b"lquote" if seen => raw.extend(b"&lsquo;"),
                    b"rquote" if seen => raw.extend(b"&rsquo;"),
                    b"ldblquote" if seen => raw.extend(b"&ldquo;"),
                    b"rdblquote" if seen => raw.extend(b"&rdquo;"),
                    b"bullet" if seen => raw.extend(b"&bull;"),
                    b"endash" if seen => raw.extend(b"&ndash;"),
                    b"emdash" if seen => raw.extend(b"&mdash;"),
                    b"bin" => at = at.saturating_add(number.unwrap_or(0).max(0) as usize),
                    _ => {}
                }
            }
            _ if skip > 0 => skip -= 1,
            _ if seen => raw.push(b),
            _ => {}
        }
    }
    flush(&mut raw, &mut out, now.coding);
    (!out.trim().is_empty()).then_some(out)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::io::Write;

    /// As Outlook packs it, but with all letters as they are.
    pub fn packed(rtf: &[u8]) -> Vec<u8> {
        let mut out = vec![0; 4];
        out.extend((rtf.len() as u32).to_le_bytes());
        out.extend(b"LZFu\0\0\0\0");
        for part in rtf.chunks(8) {
            out.push(0);
            out.extend(part);
        }
        out
    }

    /// A mail, with the bytes of each of its facts.
    pub fn made(facts: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let mut file = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
        for (name, bytes) in facts {
            if let Some((folder, _)) = name.rsplit_once('/')
                && !file.exists(folder)
            {
                file.create_storage(folder).unwrap();
            }
            file.create_stream(name).unwrap().write_all(bytes).unwrap();
        }
        file.flush().unwrap();
        file.into_inner().into_inner()
    }

    pub fn wide(text: &str) -> Vec<u8> {
        text.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    #[test]
    fn packed_letters_come_out() {
        // The example that Microsoft gives.
        let bytes = [0x2d, 0, 0, 0, 0x2b, 0, 0, 0, 0x4c, 0x5a, 0x46, 0x75, 0xf1, 0xc5, 0xc7, 0xa7, 0x03, 0, 0x0a, 0, 0x72, 0x63, 0x70, 0x67, 0x31, 0x32, 0x35, 0x42, 0x32, 0x0a, 0xf3, 0x20, 0x68, 0x65, 0x6c, 0x09, 0, 0x20, 0x62, 0x77, 0x05, 0xb0, 0x6c, 0x64, 0x7d, 0x0a, 0x80, 0x0f, 0xa0];
        assert_eq!(unpacked(&bytes).unwrap(), b"{\\rtf1\\ansi\\ansicpg1252\\pard hello world}\r\n");
        assert_eq!(unpacked(&packed(b"{\\rtf1 abcdefghij}")).unwrap(), b"{\\rtf1 abcdefghij}");
        (0..bytes.len()).for_each(|n| _ = unpacked(&bytes[..n]));
    }

    #[test]
    fn a_web_page_comes_out_of_the_rtf_around_it() {
        let rtf = br"{\rtf1\ansi\ansicpg1252\fromhtml1 \deff0{\fonttbl{\f0\fswiss Arial;}{\f1\fcharset178 Arial;}}{\*\generator x;}{\*\htmltag18 <html>}{\*\htmltag64 <p class='a'>}\htmlrtf {\b\htmlrtf0 One \{ two\'e9 \u1587?\u8204?{\f1 \'d3}\htmlrtf }\htmlrtf0 \par {\*\htmltag72 </p>}{\*\mhtmltag3 no}\lquote \u-10179?\u-8704?}";
        assert_eq!(html_of(rtf).unwrap(), "<html><p class='a'>One { two\u{e9} س\u{200C}س\r\n</p>&lsquo;😀");
        assert!(html_of(b"{\\rtf1 x}").is_none());
        (0..rtf.len()).for_each(|n| _ = html_of(&rtf[..n]));
    }
}
