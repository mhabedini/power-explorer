//! Mails that somebody keeps as files: EML, which nearly every program writes, and MSG of Outlook. And web pages in one file
//! (MHTML), which are written in the same way as an EML.
//!
//! Nothing is fetched, as whoever sent a mail could learn from that when and where it is read.

pub mod mime;
pub mod msg;

use super::office::make::Maker;
use super::office::{About, Office, Parts, Sort};
use super::page::{Look, Named, Side, What, Words};
use super::site::Site;
use super::web::PART;
use super::{Result, kind};
use mime::Mime;

/// What stands above the text.
#[derive(Clone, Debug, Default, PartialEq)]
struct Head {
    subject: String,
    from: String,
    to: String,
    copy: String,
    date: String,
    /// What the files are called, and the part that has each of them. Some cannot be taken out.
    files: Vec<(String, Option<String>)>,
}

impl Head {
    fn put(&self, maker: &mut Maker) {
        let mut title = Words::default();
        title.add(self.subject.trim(), Look::default());
        if !title.is_blank() {
            maker.put(What::Head(1, title), 0, None, Side::Begin);
        }
        let mut all = Vec::new();
        for (name, text) in [(Named::From, &self.from), (Named::To, &self.to), (Named::Copy, &self.copy), (Named::Date, &self.date)] {
            /// Some go to a whole company.
            const LONG: usize = 2000;
            let mut words = Words::default();
            words.add(&text.chars().take(LONG).collect::<String>(), Look::default());
            if text.chars().count() > LONG {
                words.add(" …", Look::default());
            }
            if !words.is_blank() {
                all.push((name, words));
            }
        }
        let mut files = Words::default();
        for (name, part) in &self.files {
            if !files.text.is_empty() {
                files.add("\n", Look::default());
            }
            let link = part.as_ref().map(|p| maker.link(p));
            files.add(name, Look { link, ..Default::default() });
        }
        if !files.is_blank() {
            all.push((Named::Files, files));
        }
        if !all.is_empty() {
            maker.put(What::Fields(all), 0, None, Side::Begin);
        }
        maker.put(What::Line, 0, None, Side::Begin);
    }

    fn about(&self, format: &str) -> About {
        About { sort: Sort::Mail, format: format.into(), title: self.subject.clone(), author: self.from.clone(), ..Default::default() }
    }

    /// With a text of plain letters.
    fn plain(&self, format: &str, texts: &[(String, bool)], parts: Parts) -> Office {
        let mut maker = Maker::default();
        self.put(&mut maker);
        for (text, flowed) in texts {
            plain(&mut maker, text, *flowed);
        }
        Office::Page(maker.page, parts, self.about(format))
    }

    /// With one that is written as a web page.
    fn site(&self, format: &str, html: String, parts: Parts) -> Site {
        let mut maker = Maker::default();
        self.put(&mut maker);
        Site::new(html, parts, self.about(format)).below(maker.page.blocks, maker.page.links)
    }
}

/// A name for a file that somebody else chose. Nothing in it may lead elsewhere or make it look like another kind.
pub fn file_name(name: &str) -> String {
    let own = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let odd = |c: char| c.is_control() || matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}');
    // The mark between half letters is a part of many Farsi names, and does not turn anything around.
    let plain: String = own.chars().filter(|c| *c == '\u{200C}' || !odd(*c)).collect();
    let mut plain: String = plain.trim().trim_end_matches(['.', ' ']).to_owned();
    if plain.chars().count() > 150 {
        let end = kind::ending(&plain).chars().take(10).collect::<String>();
        plain = format!("{}.{end}", plain.chars().take(130).collect::<String>());
    }
    if plain.is_empty() { "file".into() } else { plain }
}

/// Plain text as mails have it: the lines stay as they are, `>` is what somebody else wrote, and addresses are links.
fn plain(maker: &mut Maker, text: &str, flowed: bool) {
    let mut words = Words::default();
    let mut quoted = 0u8;
    let mut joins = false;
    fn put(maker: &mut Maker, words: &mut Words, quoted: u8) {
        let words = std::mem::take(words).trimmed();
        if !words.is_blank() {
            maker.quoted = quoted;
            maker.put(What::Words(words), 0, None, Side::Begin);
            maker.quoted = 0;
        }
    }
    for line in text.lines() {
        if maker.is_full() {
            break;
        }
        let mut rest = line;
        let mut deep = 0u8;
        while let Some(more) = rest.strip_prefix('>').or_else(|| rest.strip_prefix(" >")) {
            rest = more;
            deep = deep.saturating_add(1);
        }
        if deep > 0 || flowed {
            rest = rest.strip_prefix(' ').unwrap_or(rest);
        }
        if rest.trim().is_empty() || deep != quoted {
            put(maker, &mut words, quoted);
            (quoted, joins) = (deep, false);
            if rest.trim().is_empty() {
                continue;
            }
        }
        if !words.text.is_empty() && !joins {
            words.add("\n", Look::default());
        }
        linked(maker, &mut words, if flowed { rest } else { rest.trim_end() });
        joins = flowed && rest.ends_with(' ') && rest != "-- ";
        /// No paragraph is that long, so it is something that a program wrote.
        const LONG: usize = 20_000;
        if words.text.len() > LONG {
            put(maker, &mut words, quoted);
        }
    }
    put(maker, &mut words, quoted);
}

/// Adds some text, with its addresses as links.
fn linked(maker: &mut Maker, words: &mut Words, text: &str) {
    let mut rest = text;
    while let Some(at) = ["https://", "http://", "www."].iter().filter_map(|s| rest.find(s)).min() {
        let end = rest[at..].find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | ')' | ']' | '«' | '»')).map_or(rest.len(), |n| at + n);
        let link = rest[at..end].trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '*', '،', '؛', '؟']);
        words.add(&rest[..at], Look::default());
        let is_one = link.len() > 9;
        let to = is_one.then(|| maker.link(&if link.starts_with("www.") { format!("https://{link}") } else { link.to_owned() }));
        words.add(link, Look { link: to, ..Default::default() });
        // Something has to be used up, so that it ends.
        rest = &rest[at + link.len()..];
        if link.is_empty() {
            break;
        }
    }
    words.add(rest, Look::default());
}

/// `Tue, 1 Jul 2003 10:52:37 +0200` as the seconds since 1970.
fn seconds(date: &str) -> Option<u64> {
    let mut words = date.split(|c: char| c.is_whitespace() || c == ',').filter(|w| !w.is_empty()).peekable();
    if words.peek()?.starts_with(char::is_alphabetic) {
        words.next();
    }
    let day: i64 = words.next()?.parse().ok()?;
    let month = words.next()?.get(..3)?.to_ascii_lowercase();
    let month = "janfebmaraprmayjunjulaugsepoctnovdec".find(&month).filter(|n| n % 3 == 0)? as i64 / 3 + 1;
    let year: i64 = words.next()?.parse().ok()?;
    let year = match year { 0..=49 => year + 2000, 50..=999 => year + 1900, _ => year };
    let mut time = words.next()?.split(':').map(|n| n.parse::<i64>().ok());
    let (hour, minute, second) = (time.next()??, time.next()??, time.next().flatten().unwrap_or(0));
    let zone = words.next().unwrap_or("+0000");
    let zone = match zone.strip_prefix(['+', '-']).filter(|z| z.len() == 4).and_then(|z| z.parse::<i64>().ok()) {
        Some(n) => (n / 100 * 60 + n % 100) * if zone.starts_with('-') { -60 } else { 60 },
        None => 3600 * match zone { "EST" => -5, "EDT" => -4, "CST" => -6, "CDT" => -5, "MST" => -7, "MDT" => -6, "PST" => -8, "PDT" => -7, _ => 0 },
    };
    if !(1..=31).contains(&day) || !(1900..3000).contains(&year) || !(0..24).contains(&hour) || !(0..60).contains(&minute) {
        return None;
    }
    // The days since 1970, with years that begin in March.
    let (y, m) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
    let days = y * 365 + y / 4 - y / 100 + y / 400 + (m * 153 + 2) / 5 + day - 1 - 719_468;
    u64::try_from(days * 86_400 + hour * 3600 + minute * 60 + second - zone).ok()
}

/// By its name, and what is in it.
pub fn is_one(head: &[u8], name: &str) -> bool {
    kind::is_mail(name) && mime::is_one(head, true) || kind::is_web_archive(name) && mime::is_one(head, true)
}

pub fn open(bytes: Vec<u8>, name: &str) -> Result<Office> {
    let mime = Mime::open(bytes);
    let body = mime.body();
    if kind::is_web_archive(name) {
        let about = About { sort: Sort::Site, format: "MHTML".into(), title: mime.said("subject").unwrap_or_default(), ..Default::default() };
        let Some(body) = body else { return Ok(Office::Page(Default::default(), Parts::default(), about)) };
        let own = mime.parts[body].place.clone().or_else(|| mime.said("snapshot-content-location"));
        let text = mime.text(body);
        if !mime.parts[body].kind.contains("html") {
            let mut maker = Maker::default();
            plain(&mut maker, &text, false);
            return Ok(Office::Page(maker.page, Parts::default(), about));
        }
        let mut site = Site::new(text, Parts { mime: Some(mime), ..Default::default() }, about);
        site.with_parts(own.as_deref());
        return Ok(Office::Site(Box::new(site)));
    }
    let said = |name: &str| mime.said(name).unwrap_or_default();
    let date = mime.said("date").map(|d| seconds(&d).map_or(d, crate::win::local_time)).unwrap_or_default();
    let is_html = body.is_some_and(|b| mime.parts[b].kind.contains("html"));
    let text = body.map(|b| mime.text(b)).unwrap_or_default();
    let further: Vec<usize> = body.map(|b| mime.further(b)).unwrap_or_default();
    let mut files = Vec::new();
    for (n, part) in mime.parts.iter().enumerate() {
        let main = part.kind.split('/').next().unwrap_or_default();
        let is_file = part.name.is_some() || part.attached || main == "message" && part.kind != "message/delivery-status" || part.id.is_none() && matches!(main, "image" | "application" | "audio" | "video");
        // A picture that stands in the text is no file beside it.
        let in_text = main == "image" && part.id.as_ref().is_some_and(|id| is_html && !id.is_empty() && text.contains(id.as_str()));
        if main == "multipart" || !is_file || in_text || Some(n) == body || further.contains(&n) {
            continue;
        }
        let name = match &part.name {
            Some(name) => file_name(name),
            None => {
                let end = match part.kind.as_str() { "message/rfc822" => "eml", "image/jpeg" => "jpg", "text/plain" => "txt", kind => kind.rsplit(['/', '+']).next().filter(|e| e.len() < 6).unwrap_or("bin") };
                format!("file {}.{end}", files.len() + 1)
            }
        };
        files.push((name.clone(), Some(format!("{PART}{n}/{name}"))));
    }
    let head = Head { subject: said("subject"), from: said("from"), to: said("to"), copy: said("cc"), date, files };
    if !is_html {
        let texts: Vec<(String, bool)> = body.into_iter().chain(further).map(|n| (if mime.parts[n].kind.contains("html") { text_only(&mime.text(n)) } else { mime.text(n) }, mime.parts[n].flowed)).collect();
        return Ok(head.plain("EML", &texts, Parts { mime: Some(mime), ..Default::default() }));
    }
    let mut whole = text;
    for n in further {
        let more = mime.text(n);
        whole.push_str("<div>");
        if mime.parts[n].kind.contains("html") { whole.push_str(&more) } else { whole.push_str(&format!("<p>{}</p>", more.replace('&', "&amp;").replace('<', "&lt;").replace('\n', "<br>"))) }
        whole.push_str("</div>");
    }
    let mut site = head.site("EML", whole, Parts { mime: Some(mime), ..Default::default() });
    site.with_parts(None);
    Ok(Office::Site(Box::new(site)))
}

/// The words of a web page.
fn text_only(html: &str) -> String {
    use super::web::{Token, Tokens, unescaped};
    let mut out = String::new();
    for token in Tokens::new(html) {
        match token {
            Token::Text(text) => out.push_str(&unescaped(text)),
            Token::Open(name, ..) if ["br", "p", "div", "tr"].iter().any(|n| n.eq_ignore_ascii_case(name)) => out.push('\n'),
            _ => {}
        }
    }
    out
}

#[cfg(test)]
pub mod tests;
