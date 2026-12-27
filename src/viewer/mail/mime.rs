//! The parts of a mail, and of a web page that was saved as one file: its head, its texts, and the files in it. Real ones
//! are often written wrongly, so whatever can be understood is taken.
//!
//! Nothing is taken apart before it is wanted: a file of 40 MB in a mail costs nothing until somebody saves it.

use encoding_rs::Encoding;
use std::ops::Range;

/// Mails that were sent on lie in one another.
const DEEPEST: usize = 20;
const MANY: usize = 5000;
/// A head is never that long. What is longer is something else.
const HEAD: usize = 1 << 20;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Way {
    #[default]
    Plain,
    Base64,
    Quoted,
}

#[derive(Clone, Debug, Default)]
pub struct Part {
    /// Such as `text/html`, in small letters.
    pub kind: String,
    pub charset: Option<&'static Encoding>,
    /// What stands between those that lie in it.
    boundary: Option<Vec<u8>>,
    /// Which of them is to be shown first.
    start: Option<String>,
    /// Lines that end with a blank go on in the next one.
    pub flowed: bool,
    way: Way,
    pub name: Option<String>,
    /// What the text calls it.
    pub id: Option<String>,
    pub place: Option<String>,
    /// It is meant to be saved, and not to be seen in the text.
    pub attached: bool,
    pub kids: Vec<usize>,
    body: Range<usize>,
}

pub struct Mime {
    bytes: Vec<u8>,
    /// The names in small letters.
    head: Vec<(String, Vec<u8>)>,
    pub parts: Vec<Part>,
}

/// A line of the head, with those that belong to it. Gives also where the text begins.
fn head(bytes: &[u8], from: usize, end: usize) -> (Vec<(String, Vec<u8>)>, usize) {
    let mut out: Vec<(String, Vec<u8>)> = Vec::new();
    let mut at = from;
    while at < end && at - from < HEAD {
        let long = memchr::memchr(b'\n', &bytes[at..end]).map_or(end - at, |n| n + 1);
        let line = bytes[at..at + long].trim_ascii_end();
        if line.is_empty() {
            return (out, at + long);
        }
        let goes_on = matches!(line[0], b' ' | b'\t');
        match memchr::memchr(b':', line) {
            _ if goes_on => if let Some(last) = out.last_mut() {
                last.1.extend_from_slice(line);
            },
            Some(n) if n > 0 && line[..n].trim_ascii_end().iter().all(|b| b.is_ascii_graphic()) => {
                out.push((String::from_utf8_lossy(line[..n].trim_ascii_end()).to_ascii_lowercase(), line[n + 1..].trim_ascii().to_vec()));
            }
            // As mailboxes separate their mails.
            _ if at == from && line.starts_with(b"From ") => {}
            // The empty line is missing.
            _ => return (out, at),
        }
        at += long;
    }
    (out, at)
}

/// The value itself, and what is said beside it, such as `charset=utf-8`.
fn sides(value: &[u8]) -> (String, Vec<(String, Vec<u8>)>) {
    let mut out = Vec::new();
    let end = memchr::memchr(b';', value).unwrap_or(value.len());
    let main = String::from_utf8_lossy(&value[..end]).trim().to_ascii_lowercase();
    let mut rest = &value[end..];
    loop {
        rest = rest.trim_ascii_start();
        while let [b';', more @ ..] = rest {
            rest = more.trim_ascii_start();
        }
        let Some(long) = rest.iter().position(|b| matches!(b, b'=' | b';')) else { break };
        let name = String::from_utf8_lossy(&rest[..long]).trim().to_ascii_lowercase();
        if rest[long] == b';' {
            rest = &rest[long..];
            continue;
        }
        rest = rest[long + 1..].trim_ascii_start();
        let mut text = Vec::new();
        if let [b'"', quoted @ ..] = rest {
            let mut n = 0;
            while n < quoted.len() && quoted[n] != b'"' {
                // A stroke before another one or a quote only marks that. Names of files from Windows have others.
                if quoted[n] == b'\\' && matches!(quoted.get(n + 1), Some(b'"' | b'\\')) {
                    n += 1;
                }
                text.push(quoted[n]);
                n += 1;
            }
            rest = &quoted[(n + 1).min(quoted.len())..];
            rest = &rest[memchr::memchr(b';', rest).unwrap_or(rest.len())..];
        } else {
            let long = memchr::memchr(b';', rest).unwrap_or(rest.len());
            text.extend_from_slice(rest[..long].trim_ascii_end());
            rest = &rest[long..];
        }
        out.push((name, text));
    }
    (main, out)
}

fn percent(bytes: &[u8]) -> Vec<u8> {
    let hex = |n: Option<&u8>| n.and_then(|b| (*b as char).to_digit(16));
    let mut out = Vec::with_capacity(bytes.len());
    let mut n = 0;
    while n < bytes.len() {
        match (bytes[n], hex(bytes.get(n + 1)), hex(bytes.get(n + 2))) {
            (b'%', Some(a), Some(b)) => {
                out.push((a * 16 + b) as u8);
                n += 3;
            }
            (b, ..) => {
                out.push(b);
                n += 1;
            }
        }
    }
    out
}

/// One of them, whichever way it is written: as it is, with its letters told, or cut into several.
fn side(sides: &[(String, Vec<u8>)], wanted: &str) -> Option<String> {
    let mut whole = Vec::new();
    let mut charset = None;
    let mut told = |value: &[u8]| -> Vec<u8> {
        let mut parts = value.splitn(3, |b| *b == b'\'');
        match (parts.next(), parts.next(), parts.next()) {
            (Some(name), Some(_), Some(text)) => {
                charset = Encoding::for_label(name);
                percent(text)
            }
            _ => percent(value),
        }
    };
    if let Some((_, value)) = sides.iter().find(|s| s.0.strip_prefix(wanted) == Some("*")) {
        whole = told(value);
    } else {
        for n in 0..200 {
            let own = |s: &&(String, Vec<u8>)| s.0.strip_prefix(wanted).and_then(|r| r.strip_prefix('*')).is_some_and(|r| r.trim_end_matches('*') == n.to_string());
            let Some((name, value)) = sides.iter().find(own) else { break };
            match name.ends_with('*') {
                true if n == 0 => whole = told(value),
                true => whole.extend(percent(value)),
                false => whole.extend_from_slice(value),
            }
        }
    }
    if !whole.is_empty() {
        return Some(charset.map_or_else(|| plain(&whole), |c| c.decode_without_bom_handling(&whole).0.into_owned()));
    }
    sides.iter().find(|s| s.0 == wanted).map(|s| words(&s.1))
}

/// Letters of which nothing is said.
fn plain(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => {
            let mut detector = chardetng::EncodingDetector::new(chardetng::Iso2022JpDetection::Allow);
            detector.feed(bytes, true);
            detector.guess(None, chardetng::Utf8Detection::Allow).decode_without_bom_handling(bytes).0.into_owned()
        }
    }
}

/// A text of the head, whose foreign letters stand there as `=?utf-8?B?…?=`.
pub fn words(bytes: &[u8]) -> String {
    fn one(rest: &[u8]) -> Option<(&'static Encoding, Vec<u8>, usize)> {
        let mut marks = memchr::memchr_iter(b'?', rest.get(2..)?).map(|n| n + 2);
        let (a, b) = (marks.next()?, marks.next()?);
        let end = b + 1 + memchr::memmem::find(&rest[b + 1..], b"?=")?;
        // A language may stand behind the name of the letters.
        let name = rest[2..a].split(|c| *c == b'*').next()?;
        let coding = Encoding::for_label(name)?;
        let text = &rest[b + 1..end];
        let bytes = match &rest[a + 1..b] {
            b"B" | b"b" => base64(text),
            b"Q" | b"q" => quoted(&text.iter().map(|c| if *c == b'_' { b' ' } else { *c }).collect::<Vec<_>>()),
            _ => return None,
        };
        Some((coding, bytes, end + 2))
    }
    let mut out = String::new();
    // Letters may be cut in two between one of them and the next.
    let mut open: Option<(&'static Encoding, Vec<u8>)> = None;
    let close = |open: &mut Option<(&'static Encoding, Vec<u8>)>, out: &mut String| if let Some((coding, bytes)) = open.take() {
        out.push_str(&coding.decode_without_bom_handling(&bytes).0);
    };
    let mut rest = bytes;
    while !rest.is_empty() {
        let next = memchr::memmem::find(rest, b"=?").unwrap_or(rest.len());
        let before = &rest[..next];
        let found = one(&rest[next..]);
        // The blanks between two of them are not meant.
        if !(before.trim_ascii().is_empty() && open.is_some() && found.is_some()) && !before.is_empty() {
            close(&mut open, &mut out);
            out.push_str(&plain(before));
        }
        rest = &rest[next..];
        match found {
            Some((coding, bytes, long)) => {
                match &mut open {
                    Some((before, all)) if *before == coding => all.extend(bytes),
                    _ => {
                        close(&mut open, &mut out);
                        open = Some((coding, bytes));
                    }
                }
                rest = &rest[long..];
            }
            None if !rest.is_empty() => {
                close(&mut open, &mut out);
                out.push_str("=?");
                rest = &rest[2..];
            }
            None => {}
        }
    }
    close(&mut open, &mut out);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn base64(text: &[u8]) -> Vec<u8> {
    const NONE: u8 = 255;
    const VALUES: [u8; 256] = {
        let mut all = [NONE; 256];
        let mut n = 0;
        while n < 64 {
            all[b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"[n] as usize] = n as u8;
            n += 1;
        }
        (all[b'-' as usize], all[b'_' as usize]) = (62, 63);
        all
    };
    let mut out = Vec::with_capacity(text.len() / 4 * 3 + 3);
    let (mut held, mut bits) = (0u32, 0);
    for b in text {
        // Breaks, and whatever else does not belong there.
        let value = VALUES[*b as usize];
        if value == NONE {
            // Several may stand behind each other.
            if *b == b'=' {
                (held, bits) = (0, 0);
            }
            continue;
        }
        held = held << 6 | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((held >> bits) as u8);
            held &= (1 << bits) - 1;
        }
    }
    out
}

pub fn quoted(text: &[u8]) -> Vec<u8> {
    let hex = |n: Option<&u8>| n.and_then(|b| (*b as char).to_digit(16));
    let mut out = Vec::with_capacity(text.len());
    let mut n = 0;
    while n < text.len() {
        if text[n] != b'=' {
            let long = memchr::memchr(b'=', &text[n..]).unwrap_or(text.len() - n);
            out.extend_from_slice(&text[n..n + long]);
            n += long;
            continue;
        }
        if let (Some(a), Some(b)) = (hex(text.get(n + 1)), hex(text.get(n + 2))) {
            out.push((a * 16 + b) as u8);
            n += 3;
            continue;
        }
        // At the end of a line it says that the line goes on.
        let blank = text[n + 1..].iter().take_while(|b| matches!(b, b' ' | b'\t' | b'\r')).count();
        match text.get(n + 1 + blank) {
            Some(b'\n') => n += blank + 2,
            None => break,
            _ => {
                out.push(b'=');
                n += 1;
            }
        }
    }
    out
}

/// The places of the parts between lines with this mark, whether the last one is there or not.
fn between(bytes: &[u8], body: Range<usize>, mark: &[u8]) -> Vec<Range<usize>> {
    let own = [b"--", mark].concat();
    let mut out = Vec::new();
    let mut from = None;
    for n in memchr::memmem::find_iter(&bytes[body.clone()], &own) {
        let at = body.start + n;
        if at > body.start && bytes[at - 1] != b'\n' {
            continue;
        }
        let after = &bytes[at + own.len()..body.end];
        let long = memchr::memchr(b'\n', after).map_or(after.len(), |n| n + 1);
        let line = after[..long].trim_ascii();
        // The mark of another part may begin in the same way.
        if !line.is_empty() && !line.starts_with(b"--") {
            continue;
        }
        if let Some(from) = from.take() {
            let mut end = at - 1;
            if end > from && bytes[end - 1] == b'\r' {
                end -= 1;
            }
            out.push(from..end.max(from));
        }
        if line.starts_with(b"--") {
            return out;
        }
        from = Some(at + own.len() + long);
        if out.len() > MANY {
            break;
        }
    }
    out.extend(from.map(|f| f..body.end));
    out
}

/// By the first letters: names that every mail has, before all else. One is enough when its name says that it is a mail.
pub fn is_one(start: &[u8], named: bool) -> bool {
    const KNOWN: [&str; 14] = ["from", "to", "subject", "date", "received", "mime-version", "content-type", "return-path", "message-id", "delivered-to", "reply-to", "sender", "x-sender", "cc"];
    let start = start.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(start).trim_ascii_start();
    let head = head(start, 0, start.len()).0;
    head.iter().filter(|h| KNOWN.contains(&h.0.as_str())).count() >= if named { 1 } else { 2 }
}

impl Mime {
    pub fn open(bytes: Vec<u8>) -> Self {
        let mut out = Self { bytes, head: Vec::new(), parts: Vec::new() };
        let from = out.bytes.iter().position(|b| !b.is_ascii_whitespace() && !matches!(b, 0xEF | 0xBB | 0xBF)).unwrap_or(0);
        out.head = head(&out.bytes, from, out.bytes.len()).0;
        out.add(from..out.bytes.len(), "text/plain", 0);
        out
    }

    fn add(&mut self, whole: Range<usize>, usual: &str, deep: usize) -> usize {
        let (head, from) = head(&self.bytes, whole.start, whole.end);
        let own = |name: &str| head.iter().find(|h| h.0 == name).map(|h| h.1.as_slice());
        let (kind, about) = own("content-type").map(sides).unwrap_or_default();
        let (how, more) = own("content-disposition").map(sides).unwrap_or_default();
        let bare = |value: String| value.trim().trim_matches(['<', '>']).to_owned();
        let part = Part {
            kind: if kind.contains('/') { kind } else { usual.to_owned() },
            charset: side(&about, "charset").and_then(|c| Encoding::for_label(c.trim().as_bytes())),
            boundary: about.iter().find(|s| s.0 == "boundary").map(|s| s.1.trim_ascii_end().to_vec()).filter(|b| !b.is_empty()),
            start: side(&about, "start").map(bare),
            flowed: side(&about, "format").is_some_and(|f| f.eq_ignore_ascii_case("flowed")),
            way: match own("content-transfer-encoding").map(|w| w.to_ascii_lowercase()).unwrap_or_default().as_slice() {
                b"base64" => Way::Base64,
                b"quoted-printable" => Way::Quoted,
                _ => Way::Plain,
            },
            name: side(&more, "filename").or_else(|| side(&about, "name")).filter(|n| !n.trim().is_empty()),
            id: own("content-id").map(words).map(bare),
            place: own("content-location").map(|v| words(v).replace(' ', "")),
            attached: how == "attachment",
            kids: Vec::new(),
            body: from..whole.end,
        };
        let me = self.parts.len();
        let (body, mark) = (part.body.clone(), part.boundary.clone());
        let usual = if part.kind == "multipart/digest" { "message/rfc822" } else { "text/plain" };
        let holds = part.kind.starts_with("multipart/");
        self.parts.push(part);
        if let Some(mark) = mark.filter(|_| holds && deep < DEEPEST) {
            for one in between(&self.bytes, body, &mark) {
                if self.parts.len() > MANY {
                    break;
                }
                let kid = self.add(one, usual, deep + 1);
                self.parts[me].kids.push(kid);
            }
        }
        me
    }

    /// Of the head of the whole.
    pub fn said(&self, name: &str) -> Option<String> {
        let all: Vec<String> = self.head.iter().filter(|h| h.0 == name).map(|h| words(&h.1)).filter(|t| !t.is_empty()).collect();
        (!all.is_empty()).then(|| all.join(", "))
    }

    /// What is in a part, as it was before it was packed for the way.
    pub fn read(&self, n: usize) -> Option<Vec<u8>> {
        let part = self.parts.get(n)?;
        let body = &self.bytes[part.body.clone()];
        Some(match part.way {
            Way::Plain => body.to_vec(),
            Way::Base64 => base64(body),
            Way::Quoted => quoted(body),
        })
    }

    /// About how long it is, without taking it out.
    pub fn long(&self, n: usize) -> u64 {
        let Some(part) = self.parts.get(n) else { return 0 };
        let long = part.body.len() as u64;
        // Each line of 76 letters ends with two more.
        if part.way == Way::Base64 { long * 76 / 78 / 4 * 3 } else { long }
    }

    pub fn text(&self, n: usize) -> String {
        let bytes = self.read(n).unwrap_or_default();
        if let Some((coding, long)) = Encoding::for_bom(&bytes) {
            return coding.decode_without_bom_handling(&bytes[long..]).0.into_owned();
        }
        let html = self.parts[n].kind.contains("html");
        // Those that say that they are of plain letters often are not.
        match self.parts[n].charset {
            Some(c) if c != encoding_rs::WINDOWS_1252 || std::str::from_utf8(&bytes).is_err() => c.decode_without_bom_handling(&bytes).0.into_owned(),
            _ if html => crate::viewer::web::decoded(&bytes, encoding_rs::WINDOWS_1252),
            _ => plain(&bytes),
        }
    }

    /// The text that is to be read, by the number of its part: of several that say the same, the one that looks best.
    pub fn body(&self) -> Option<usize> {
        self.body_of(0)
    }

    fn body_of(&self, n: usize) -> Option<usize> {
        let part = self.parts.get(n)?;
        if part.attached {
            return None;
        }
        match part.kind.as_str() {
            "text/html" | "text/plain" | "application/xhtml+xml" => Some(n),
            "multipart/alternative" => {
                let all: Vec<usize> = part.kids.iter().filter_map(|k| self.body_of(*k)).collect();
                all.iter().rfind(|k| self.parts[**k].kind.contains("html")).or(all.last()).copied()
            }
            "multipart/related" => {
                let first = part.start.as_ref().and_then(|s| part.kids.iter().find(|k| self.parts[**k].id.as_ref() == Some(s)));
                first.into_iter().chain(&part.kids).find_map(|k| self.body_of(*k))
            }
            kind if kind.starts_with("multipart/") => part.kids.iter().find_map(|k| self.body_of(*k)),
            // Other texts, such as those of old programs. Whatever has a name is a file.
            kind if kind.starts_with("text/") && part.name.is_none() && kind != "text/calendar" => Some(n),
            _ => None,
        }
    }

    /// The further texts that stand below the first one, as some programs cut a mail around its pictures.
    pub fn further(&self, body: usize) -> Vec<usize> {
        let Some(outer) = self.parts.iter().find(|p| p.kind == "multipart/mixed" && p.kids.iter().any(|k| *k == body || self.body_of(*k) == Some(body))) else { return Vec::new() };
        outer.kids.iter().filter_map(|k| self.body_of(*k)).filter(|k| *k > body && self.parts[*k].name.is_none()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_of_the_head_are_read() {
        assert_eq!(words(b"=?UTF-8?B?2LPZhNin2YU=?= =?utf-8?q?_you?= there"), "سلام you there");
        assert_eq!(words(b"=?utf-8?B?2A==?=\r\n =?utf-8?B?sw==?="), "س", "a letter that was cut in two");
        assert_eq!(words(b"=?iso-8859-1*en?Q?caf=E9?= (=?nothing?B?AA==?=) =? x"), "café (=?nothing?B?AA==?=) =? x");
        assert_eq!(words("سلام  دنیا".as_bytes()), "سلام دنیا");
        assert_eq!(words(b""), "");
    }

    #[test]
    fn packed_bytes_come_out_again() {
        assert_eq!(base64(b"SGVs\r\nbG8=\r\nIQ=="), b"Hello!");
        assert_eq!(base64(b"SGVsbG8"), b"Hello");
        assert_eq!(quoted(b"a=3Db=\r\nc=C3=A9 = d=  \n!="), "a=bcé = d!".as_bytes());
    }

    #[test]
    fn what_stands_beside_a_value() {
        let (kind, all) = sides(b"Text/HTML; charset=\"utf-8\" ; name*0*=utf-8''%D8%B3; name*1=\".txt\"; x; format = flowed");
        assert_eq!((kind.as_str(), side(&all, "charset").as_deref(), side(&all, "name").as_deref(), side(&all, "format").as_deref()), ("text/html", Some("utf-8"), Some("س.txt"), Some("flowed")));
        let (_, all) = sides(b"attachment; filename=\"C:\\a \\\"b\\\".pdf\"; filename*=UTF-8''caf%C3%A9.pdf");
        assert_eq!(side(&all, "filename").as_deref(), Some("café.pdf"));
        assert_eq!(all[0].1, b"C:\\a \"b\".pdf");
        assert_eq!(side(&sides(b"a; name==?utf-8?B?2LM=?=.doc").1, "name").as_deref(), Some("س.doc"));
    }

    #[test]
    fn parts_lie_in_one_another() {
        let text = b"From a\r\nMIME-Version: 1.0\r\nSubject: One\r\n two\r\nContent-Type: multipart/mixed; boundary=\"out\"\r\n\r\nnot seen\r\n--out\r\nContent-Type: multipart/alternative; boundary=out2\r\n\r\n--out2\r\n\r\nplain\r\n--out2\r\nContent-Type: text/html\r\n\r\n<b>html</b>\r\n--out2--\r\n\r\n--out\r\nContent-Type: application/pdf; name=a.pdf\r\nContent-Transfer-Encoding: base64\r\nContent-Disposition: attachment\r\n\r\nSGVsbG8=\r\n--out--\r\nlater".to_vec();
        assert!(is_one(&text, false));
        let mail = Mime::open(text.clone());
        assert_eq!(mail.said("subject").as_deref(), Some("One two"));
        assert_eq!(mail.parts.iter().map(|p| p.kind.as_str()).collect::<Vec<_>>(), ["multipart/mixed", "multipart/alternative", "text/plain", "text/html", "application/pdf"]);
        let body = mail.body().unwrap();
        assert_eq!((mail.text(body), mail.text(2)), ("<b>html</b>".into(), "plain".into()));
        assert_eq!((mail.read(4).unwrap(), mail.parts[4].attached), (b"Hello".to_vec(), true));
        // However it is cut, it does no harm.
        for end in 0..text.len() {
            let mail = Mime::open(text[..end].to_vec());
            mail.body().map(|b| mail.text(b));
            is_one(&text[..end], true);
        }
    }

    #[test]
    fn other_texts_are_no_mails() {
        for text in [&b"Hello: world\nthis is a note that somebody wrote"[..], b"", b"\n\n", b"<html>", b"key: value\nother: value\n", b"To: do\n- milk and bread and whatever else there is in the shop that is open today, or tomorrow, which is a Sunday, and then all the others that were on the list of last week, and of the week before it too, and that is all"] {
            assert!(!is_one(text, false), "{:?}", String::from_utf8_lossy(text));
        }
    }
}
