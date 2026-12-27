//! Reads HTML into the parts of a page, as books have it, whether it is written with care or not. Only what matters for
//! reading is taken: text, headings, lists, tables, pictures and links, and of the styles how letters look.
//!
//! Nothing is fetched and nothing is run here.

use super::office::make::{Cell, Maker, cell};
use super::page::{Block, Look, Page, Shown, Side, Sign, What, Words};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

// --- Its parts, one after the other ---

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Token<'a> {
    /// The name, what stands behind it, and whether it ends itself.
    Open(&'a str, &'a str, bool),
    Close(&'a str),
    /// With signs such as `&amp;` still in it.
    Text(&'a str),
    /// As it is: a style, a script, or text that was marked so.
    Raw(&'a str),
}

pub struct Tokens<'a> {
    text: &'a str,
    pub at: usize,
    /// The element whose text is no HTML.
    raw: Option<&'a str>,
}

impl<'a> Tokens<'a> {
    pub fn new(text: &'a str) -> Self {
        Self::from(text, 0)
    }

    /// Those from a place on, where one stopped before.
    pub fn from(text: &'a str, at: usize) -> Self {
        Self { text, at, raw: None }
    }

    /// One can stop here, as nothing has to be remembered.
    pub fn is_between(&self) -> bool {
        self.raw.is_none()
    }

    /// Goes on behind the end of an element, and gives all of it from `from` on.
    pub fn whole(&mut self, from: usize, name: &str) -> &'a str {
        let rest = &self.text[self.at..];
        let end = end_of(rest, name).map_or(rest.len(), |n| n + rest[n..].find('>').map_or(rest.len() - n, |n| n + 1));
        self.at += end;
        &self.text[from..self.at]
    }
}

/// Where the end of an element begins.
fn end_of(text: &str, name: &str) -> Option<usize> {
    memchr::memmem::find_iter(text.as_bytes(), b"</").find(|n| text.as_bytes()[n + 2..].get(..name.len()).is_some_and(|b| b.eq_ignore_ascii_case(name.as_bytes())))
}

fn tag_end(tag: &str) -> Option<usize> {
    /// A longer one has lost the end of a quote.
    const LONG: usize = 100 << 10;
    let mut quote = 0;
    for (n, b) in tag.bytes().enumerate().take(LONG) {
        match b {
            _ if quote != 0 => if b == quote { quote = 0 },
            b'"' | b'\'' => quote = b,
            b'>' => return Some(n),
            _ => {}
        }
    }
    tag.find('>')
}

impl<'a> Iterator for Tokens<'a> {
    type Item = Token<'a>;

    fn next(&mut self) -> Option<Token<'a>> {
        loop {
            let rest = self.text.get(self.at..).filter(|r| !r.is_empty())?;
            if let Some(name) = self.raw.take() {
                let end = end_of(rest, name).unwrap_or(rest.len());
                self.at += end;
                if end > 0 {
                    return Some(Token::Raw(&rest[..end]));
                }
                continue;
            }
            let past = |what: &str| rest.find(what).map_or(rest.len(), |n| n + what.len());
            if rest.starts_with("<!--") {
                self.at += past("-->");
                continue;
            }
            if let Some(plain) = rest.strip_prefix("<![CDATA[") {
                self.at += past("]]>");
                return Some(Token::Raw(&plain[..plain.find("]]>").unwrap_or(plain.len())]));
            }
            if rest.starts_with("<!") || rest.starts_with("<?") {
                // One that tells of its kind may bring words of its own in brackets.
                let inner = rest.find('[').is_some_and(|open| rest.starts_with("<!") && rest.find('>').is_some_and(|close| open < close));
                self.at += if inner { past("]").max(rest.find("]>").map_or(0, |n| n + 2)) } else { past(">") };
                continue;
            }
            if let Some(body) = rest.strip_prefix('<') {
                let (closes, body) = body.strip_prefix('/').map_or((false, body), |b| (true, b));
                if body.starts_with(|c: char| c.is_alphabetic() || c == '_')
                    && let Some(end) = tag_end(rest)
                {
                    let from = 1 + usize::from(closes);
                    let whole = &rest[from..end.max(from)];
                    self.at += end + 1;
                    let long = whole.find(|c: char| c.is_ascii_whitespace() || c == '/').unwrap_or(whole.len());
                    let (name, sides) = whole.split_at(long);
                    if closes {
                        return Some(Token::Close(name));
                    }
                    let closed = whole.ends_with('/');
                    if !closed && ["script", "style"].iter().any(|n| name.eq_ignore_ascii_case(n)) {
                        self.raw = Some(name);
                    }
                    return Some(Token::Open(name, sides.trim_end_matches('/'), closed));
                }
            }
            // A sign that stands alone is only a sign.
            let end = memchr::memchr(b'<', &rest.as_bytes()[1..]).map_or(rest.len(), |n| n + 1);
            self.at += end;
            return Some(Token::Text(&rest[..end]));
        }
    }
}

/// Its names and values, as they are written.
pub fn sides(text: &str) -> impl Iterator<Item = (&str, &str)> {
    let mut rest = text;
    std::iter::from_fn(move || {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '/' || c == '=');
        if rest.is_empty() {
            return None;
        }
        let long = rest.find(|c: char| c.is_ascii_whitespace() || c == '=').unwrap_or(rest.len());
        let (name, after) = rest.split_at(long);
        let after = after.trim_start();
        let Some(value) = after.strip_prefix('=').map(str::trim_start) else {
            rest = after;
            return Some((name, ""));
        };
        let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''));
        let (value, after) = match quote {
            Some(q) => value[1..].split_once(q).unwrap_or((&value[1..], "")),
            None => value.split_at(value.find(|c: char| c.is_ascii_whitespace()).unwrap_or(value.len())),
        };
        rest = after;
        Some((name, value))
    })
}

/// Without the word before the colon, which each file may choose for itself.
pub fn local(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

pub fn value(sides_of: &str, wanted: &str) -> Option<String> {
    sides(sides_of).find(|s| s.0.eq_ignore_ascii_case(wanted)).or_else(|| sides(sides_of).find(|s| local(s.0).eq_ignore_ascii_case(wanted))).map(|s| unescaped(s.1.trim()))
}

// --- Signs ---

/// Those from 160 to 255, in their order.
const LATIN: &str = "nbsp iexcl cent pound curren yen brvbar sect uml copy ordf laquo not shy reg macr deg plusmn sup2 sup3 acute micro para middot cedil sup1 ordm raquo frac14 frac12 frac34 iquest Agrave Aacute Acirc Atilde Auml Aring AElig Ccedil Egrave Eacute Ecirc Euml Igrave Iacute Icirc Iuml ETH Ntilde Ograve Oacute Ocirc Otilde Ouml times Oslash Ugrave Uacute Ucirc Uuml Yacute THORN szlig agrave aacute acirc atilde auml aring aelig ccedil egrave eacute ecirc euml igrave iacute icirc iuml eth ntilde ograve oacute ocirc otilde ouml divide oslash ugrave uacute ucirc uuml yacute thorn yuml";
const OTHERS: &str = "amp & lt < gt > quot \" apos ' OElig Œ oelig œ Scaron Š scaron š Yuml Ÿ fnof ƒ circ ˆ tilde ˜ ndash – mdash — lsquo ‘ rsquo ’ sbquo ‚ ldquo “ rdquo ” bdquo „ dagger † Dagger ‡ bull • hellip … permil ‰ prime ′ Prime ″ lsaquo ‹ rsaquo › oline ‾ frasl ⁄ euro € image ℑ weierp ℘ real ℜ trade ™ larr ← uarr ↑ rarr → darr ↓ harr ↔ crarr ↵ lArr ⇐ uArr ⇑ rArr ⇒ dArr ⇓ hArr ⇔ forall ∀ part ∂ exist ∃ empty ∅ nabla ∇ isin ∈ notin ∉ ni ∋ prod ∏ sum ∑ minus − lowast ∗ radic √ prop ∝ infin ∞ ang ∠ and ∧ or ∨ cap ∩ cup ∪ int ∫ there4 ∴ sim ∼ cong ≅ asymp ≈ ne ≠ equiv ≡ le ≤ ge ≥ sub ⊂ sup ⊃ nsub ⊄ sube ⊆ supe ⊇ oplus ⊕ otimes ⊗ perp ⊥ sdot ⋅ loz ◊ spades ♠ clubs ♣ hearts ♥ diams ♦ Alpha Α Beta Β Gamma Γ Delta Δ Epsilon Ε Zeta Ζ Eta Η Theta Θ Iota Ι Kappa Κ Lambda Λ Mu Μ Nu Ν Xi Ξ Omicron Ο Pi Π Rho Ρ Sigma Σ Tau Τ Upsilon Υ Phi Φ Chi Χ Psi Ψ Omega Ω alpha α beta β gamma γ delta δ epsilon ε zeta ζ eta η theta θ iota ι kappa κ lambda λ mu μ nu ν xi ξ omicron ο pi π rho ρ sigmaf ς sigma σ tau τ upsilon υ phi φ chi χ psi ψ omega ω";

/// What a name between `&` and `;` stands for.
pub fn sign(name: &str) -> Option<char> {
    if let Some(n) = name.strip_prefix('#') {
        let n: u32 = n.strip_prefix(['x', 'X']).map_or_else(|| n.parse().ok(), |x| u32::from_str_radix(x, 16).ok())?;
        // Old books count these as Windows did.
        if (0x80..0xA0).contains(&n) {
            return encoding_rs::WINDOWS_1252.decode(&[n as u8]).0.chars().next().filter(|c| !c.is_control());
        }
        return char::from_u32(n).filter(|c| !c.is_control() || matches!(c, '\n' | '\t'));
    }
    match name {
        "ensp" => return Some('\u{2002}'),
        "emsp" => return Some('\u{2003}'),
        "thinsp" => return Some('\u{2009}'),
        "zwnj" => return Some('\u{200C}'),
        "zwj" => return Some('\u{200D}'),
        "lrm" => return Some('\u{200E}'),
        "rlm" => return Some('\u{200F}'),
        _ => {}
    }
    if let Some(n) = LATIN.split(' ').position(|l| l == name) {
        return char::from_u32(160 + n as u32);
    }
    let mut all = OTHERS.split(' ');
    while let (Some(own), Some(sign)) = (all.next(), all.next()) {
        if own == name {
            return sign.chars().next();
        }
    }
    None
}

pub fn unescaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest.char_indices().take(12).find(|(_, c)| *c == ';').map(|f| f.0);
        match end.and_then(|end| Some((sign(&rest[1..end])?, end))) {
            Some((c, end)) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out + rest
}

/// The text of a part, in the letters that it says itself. `usual` is for one that says nothing and is no UTF-8.
pub fn decoded(bytes: &[u8], usual: &'static encoding_rs::Encoding) -> String {
    if encoding_rs::Encoding::for_bom(bytes).is_some() {
        return encoding_rs::UTF_8.decode(bytes).0.into_owned();
    }
    decoded_as(bytes, told(bytes), usual)
}

/// Which letters a page says that it is written in.
pub fn told(bytes: &[u8]) -> Option<&'static encoding_rs::Encoding> {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]).to_ascii_lowercase();
    let told = |mark: &str| {
        let rest = head[head.find(mark)? + mark.len()..].trim_start().strip_prefix('=')?.trim_start().trim_start_matches(['"', '\'']);
        encoding_rs::Encoding::for_label(rest.split(['"', '\'', ' ', '>', '?', ';', '/']).next()?.as_bytes())
    };
    told("encoding").or_else(|| told("charset")).filter(|c| *c != encoding_rs::UTF_16LE && *c != encoding_rs::UTF_16BE)
}

fn decoded_as(bytes: &[u8], coding: Option<&'static encoding_rs::Encoding>, usual: &'static encoding_rs::Encoding) -> String {
    match coding {
        Some(coding) if coding != encoding_rs::UTF_8 => coding.decode(bytes).0.into_owned(),
        _ if std::str::from_utf8(bytes).is_ok() || coding.is_some() => String::from_utf8_lossy(bytes).into_owned(),
        _ => usual.decode(bytes).0.into_owned(),
    }
}

/// With the letters that stand as `%20` and so on in an address.
pub fn from_address(link: &str) -> String {
    String::from_utf8(bytes_of_address(link)).unwrap_or_else(|_| link.to_owned())
}

/// What stands in an address itself, such as `data:image/png;base64,`, and what it is.
pub fn data(link: &str) -> Option<(String, Vec<u8>)> {
    let (kind, data) = link.get(5..)?.split_once(',')?;
    let kind = kind.to_ascii_lowercase();
    let bytes = if kind.ends_with("base64") { super::mail::mime::base64(&bytes_of_address(data)) } else { bytes_of_address(data) };
    Some((kind, bytes))
}

fn bytes_of_address(link: &str) -> Vec<u8> {
    let bytes = link.as_bytes();
    let mut plain = Vec::with_capacity(bytes.len());
    let mut n = 0;
    while n < bytes.len() {
        let hex = |at: usize| bytes.get(at).and_then(|b| (*b as char).to_digit(16));
        match (bytes[n], hex(n + 1), hex(n + 2)) {
            (b'%', Some(a), Some(b)) => {
                plain.push((a * 16 + b) as u8);
                n += 3;
            }
            (b, ..) => {
                plain.push(b);
                n += 1;
            }
        }
    }
    plain
}

// --- Styles ---

#[derive(Clone, Copy, Debug, PartialEq)]
enum Size {
    /// So many times that around it.
    Times(f32),
    /// The same, of the usual one.
    Whole(f32),
}

/// What a style says of how text looks. Of all else nothing is kept.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Style {
    strong: Option<bool>,
    leaning: Option<bool>,
    under: Option<bool>,
    struck: Option<bool>,
    code: Option<bool>,
    hidden: Option<bool>,
    block: Option<bool>,
    raised: Option<i8>,
    size: Option<Size>,
    side: Option<Side>,
    color: Option<[u8; 3]>,
    /// The points of a list have signs.
    signs: Option<bool>,
}

impl Style {
    fn over(self, before: Self) -> Self {
        Self {
            strong: self.strong.or(before.strong),
            leaning: self.leaning.or(before.leaning),
            under: self.under.or(before.under),
            struck: self.struck.or(before.struck),
            code: self.code.or(before.code),
            hidden: self.hidden.or(before.hidden),
            block: self.block.or(before.block),
            raised: self.raised.or(before.raised),
            size: self.size.or(before.size),
            side: self.side.or(before.side),
            color: self.color.or(before.color),
            signs: self.signs.or(before.signs),
        }
    }

    pub fn read(text: &str) -> Self {
        let mut out = Self::default();
        for one in text.split(';') {
            let Some((name, value)) = one.split_once(':') else { continue };
            let value = value.trim().trim_end_matches("!important").trim().to_ascii_lowercase();
            let value = value.as_str();
            match name.trim().to_ascii_lowercase().as_str() {
                "font-weight" => out.strong = match value {
                    "bold" | "bolder" => Some(true),
                    "normal" | "lighter" => Some(false),
                    n => n.parse::<u32>().ok().map(|n| n >= 600),
                },
                "font-style" => out.leaning = Some(value.starts_with("italic") || value.starts_with("oblique")),
                "font" => {
                    out.leaning = value.contains("italic").then_some(true);
                    out.strong = value.contains("bold").then_some(true);
                }
                "font-family" => out.code = value.contains("monospace").then_some(true),
                "font-size" => out.size = size(value),
                "text-decoration" | "text-decoration-line" => {
                    out.under = Some(value.contains("underline"));
                    out.struck = Some(value.contains("line-through"));
                }
                "text-align" => out.side = match value {
                    "center" => Some(Side::Middle),
                    "right" => Some(Side::Right),
                    "end" => Some(Side::End),
                    "left" | "justify" | "start" => Some(Side::Begin),
                    _ => None,
                },
                "vertical-align" => out.raised = match value {
                    "super" => Some(1),
                    "sub" => Some(-1),
                    "baseline" => Some(0),
                    _ => None,
                },
                "display" => {
                    out.hidden = Some(value == "none");
                    out.block = Some(matches!(value, "block" | "list-item" | "table" | "flex" | "grid" | "flow-root"));
                }
                "color" => out.color = color(value),
                "list-style" | "list-style-type" => out.signs = Some(!value.contains("none")),
                _ => {}
            }
        }
        out
    }
}

fn size(value: &str) -> Option<Size> {
    let number = |end: &str| value.strip_suffix(end).and_then(|n| n.trim().parse::<f32>().ok()).filter(|n| n.is_finite() && *n > 0.0);
    Some(match value {
        "xx-small" => Size::Whole(0.6),
        "x-small" => Size::Whole(0.75),
        "small" => Size::Whole(0.88),
        "medium" => Size::Whole(1.0),
        "large" => Size::Whole(1.2),
        "x-large" => Size::Whole(1.5),
        "xx-large" => Size::Whole(2.0),
        "smaller" => Size::Times(0.83),
        "larger" => Size::Times(1.2),
        _ => match (number("rem"), number("em"), number("%"), number("px"), number("pt")) {
            (Some(n), ..) => Size::Whole(n),
            (_, Some(n), ..) => Size::Times(n),
            (.., Some(n), _, _) => Size::Times(n / 100.0),
            (.., Some(n), _) => Size::Whole(n / 16.0),
            (.., Some(n)) => Size::Whole(n / 12.0),
            _ => return None,
        },
    })
}

fn color(value: &str) -> Option<[u8; 3]> {
    if let Some(short) = value.strip_prefix('#').filter(|v| v.len() == 3 && v.is_ascii()) {
        let one = |n: usize| u8::from_str_radix(&short[n..n + 1], 16).ok().map(|n| n * 17);
        return Some([one(0)?, one(1)?, one(2)?]);
    }
    if let Some(all) = value.strip_prefix("rgb(").and_then(|v| v.strip_suffix(')')) {
        let mut all = all.split(',').map(|n| n.trim().parse::<u8>().ok());
        return Some([all.next()??, all.next()??, all.next()??]);
    }
    let known = match value {
        "red" => [255, 0, 0],
        "maroon" => [128, 0, 0],
        "blue" => [0, 0, 255],
        "navy" => [0, 0, 128],
        "green" => [0, 128, 0],
        "teal" => [0, 128, 128],
        "purple" => [128, 0, 128],
        "brown" => [165, 42, 42],
        "orange" => [255, 165, 0],
        "black" => [0, 0, 0],
        _ => return value.starts_with('#').then(|| super::office::pack::color(value)).flatten(),
    };
    Some(known)
}

/// The rules of a style sheet that speak of one element alone, by its name, its class or its own name.
#[derive(Default)]
pub struct Sheet {
    rules: HashMap<String, Style>,
}

impl Sheet {
    pub fn read(text: &str) -> Self {
        let mut out = Self::default();
        out.add(text, 0);
        out
    }

    fn add(&mut self, text: &str, deep: u32) {
        const MOST: usize = 50_000;
        let mut plain = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(at) = rest.find("/*") {
            plain.push_str(&rest[..at]);
            rest = rest[at..].find("*/").map_or("", |n| &rest[at + n + 2..]);
        }
        plain.push_str(rest);
        let mut rest = plain.as_str();
        while let Some(open) = rest.find('{') {
            // Orders without a body, such as those that fetch another sheet, end with a sign of their own.
            let names = rest[..open].rsplit(';').next().unwrap_or_default().trim();
            let mut level = 0;
            let close = rest[open..].bytes().position(|b| {
                level += match b { b'{' => 1, b'}' => -1, _ => 0 };
                level == 0
            });
            let Some(close) = close.map(|n| open + n) else { return };
            let body = &rest[open + 1..close];
            rest = &rest[close + 1..];
            if names.starts_with('@') {
                // What is said for screens counts here too, and not what is for paper or the night.
                if deep < 3 && names.starts_with("@media") && !names.contains("print") && !names.contains("dark") && !names.contains("max-width") {
                    self.add(body, deep + 1);
                }
                continue;
            }
            let style = Style::read(body);
            if style == Style::default() {
                continue;
            }
            for name in names.split(',').map(str::trim) {
                let bare = name.trim_start_matches(['.', '#']);
                let odd = |c: char| c.is_whitespace() || matches!(c, '>' | '+' | '~' | ':' | '[' | '*');
                if name.is_empty() || name.contains(odd) || bare.matches(['.', '#']).count() > usize::from(name.len() == bare.len()) || self.rules.len() > MOST {
                    continue;
                }
                let name = match name.split_once('.') {
                    Some((element, class)) => format!("{}.{class}", element.to_ascii_lowercase()),
                    None if name.starts_with('#') => name.to_owned(),
                    None => name.to_ascii_lowercase(),
                };
                let before = self.rules.get(&name).copied().unwrap_or_default();
                self.rules.insert(name, style.over(before));
            }
        }
    }

    fn of(&self, name: &str, class: &str, id: &str) -> Style {
        let mut out = self.rules.get(name).copied().unwrap_or_default();
        if class.is_empty() && id.is_empty() || self.rules.is_empty() {
            return out;
        }
        // One text for all of them, as a page has many thousands.
        let mut key = String::with_capacity(48);
        let mut look = |before: &str, sign: char, after: &str| {
            key.clear();
            key.push_str(before);
            key.push(sign);
            key.push_str(after);
            if let Some(style) = self.rules.get(&key) {
                out = style.over(out);
            }
        };
        for class in class.split_ascii_whitespace() {
            look("", '.', class);
            look(name, '.', class);
        }
        if !id.is_empty() {
            look("", '#', id);
        }
        out
    }
}

// --- Putting the page together ---

/// What an element says of itself that matters here.
#[derive(Clone, Debug, Default)]
pub struct Sides {
    pub id: String,
    pub class: String,
    pub style: String,
    pub link: Option<String>,
    pub from: Option<String>,
    /// Where the picture is that a script would have put there.
    pub lazy: Option<String>,
    pub role: String,
    pub about: String,
    pub size: [Option<f32>; 2],
    pub over: usize,
    pub down: usize,
    pub start: Option<u64>,
}

impl Sides {
    pub fn read(text: &str) -> Self {
        let mut out = Self { over: 1, down: 1, ..Default::default() };
        let mut other = Style::default();
        for (name, value) in sides(text) {
            let small = name.to_ascii_lowercase();
            let own = || unescaped(value.trim());
            match local(&small) {
                "id" => out.id = own(),
                // As old pages call the places in them.
                "name" if out.id.is_empty() => out.id = own(),
                "class" => out.class = own(),
                "style" => out.style = own(),
                "href" => out.link = Some(own()),
                "filepos" => out.link = Some(format!("filepos:{}", own())),
                "src" => out.from = Some(own()),
                "recindex" => out.from = Some(format!("recindex:{}", own())),
                "data-src" | "data-lazy-src" | "data-original" => out.lazy = Some(own()),
                // The first of several sizes.
                "srcset" | "data-srcset" if out.lazy.is_none() => out.lazy = own().split_ascii_whitespace().next().map(|s| s.trim_end_matches(',').to_owned()),
                "role" => out.role = own(),
                "alt" => out.about = own(),
                "width" => out.size[0] = own().trim_end_matches("px").parse().ok(),
                "height" => out.size[1] = own().trim_end_matches("px").parse().ok(),
                "colspan" => out.over = own().parse().unwrap_or(1),
                "rowspan" => out.down = own().parse().unwrap_or(1),
                "start" | "value" => out.start = own().parse().ok(),
                "align" => other.side = Style::read(&format!("text-align:{}", own())).side,
                "hidden" => other.hidden = Some(true),
                _ => {}
            }
        }
        if let Some(side) = other.side {
            out.style = format!("text-align:{};{}", match side { Side::Middle => "center", Side::Right => "right", _ => "left" }, out.style);
        }
        if other.hidden.is_some() {
            out.style.push_str(";display:none");
        }
        out
    }

    pub fn id(id: &str) -> Self {
        Self { id: id.to_owned(), over: 1, down: 1, ..Default::default() }
    }

    pub fn styled(style: &str) -> Self {
        Self { style: style.to_owned(), over: 1, down: 1, ..Default::default() }
    }
}

/// One that was begun and has not ended.
#[derive(Clone, Debug, Default)]
struct Open {
    name: String,
    look: Look,
    /// Of the letters, and of those of the whole paragraph.
    size: f32,
    base: f32,
    side: Side,
    /// Nothing of it is seen.
    hidden: bool,
    /// That is so because a style says it.
    styled: bool,
    /// Breaks in it are breaks.
    pre: bool,
    block: bool,
    /// It began a list, or stands further in.
    list: bool,
    shift: bool,
}

#[derive(Default)]
struct Table {
    rows: Vec<Vec<Draft>>,
    /// The first row has names only.
    head: bool,
    /// The cell that is written now.
    in_cell: bool,
    /// How many were open when it began.
    from: usize,
    /// It holds other things in their places: it says so, or another table is in it.
    layout: bool,
}

#[derive(Default)]
struct Draft {
    blocks: Vec<Block>,
    over: usize,
    down: usize,
}

/// What a file is asked while its page is put together.
pub enum Ask<'a> {
    /// Where a link leads: `#` and the key of a place, or an address on the web.
    Link(&'a str),
    /// The name of the part that has a picture.
    Picture(&'a str),
}

pub type Ways<'w> = dyn FnMut(Ask) -> Option<String> + 'w;

const DEEPEST: usize = 400;

/// Before the names of those that lie in the file itself. No file beside it can be called so.
pub const PART: &str = "part:";

#[derive(Default)]
pub struct Weaver {
    pub maker: Maker,
    open: Vec<Open>,
    words: Words,
    /// Pictures that come before and after the words.
    before: Vec<Shown>,
    after: Vec<Shown>,
    /// The next number, or none for a list with dots, and whether it has signs at all.
    lists: Vec<(Option<u64>, bool)>,
    sign: Option<Sign>,
    tables: Vec<Table>,
    code: String,
    pub sheets: Vec<Rc<Sheet>>,
    /// Which block each place is at, by the key of the file.
    places: HashMap<String, u32>,
    /// What stands before the names of places in the part that is read now.
    pub part: String,
    /// Drawings that stand in the text itself.
    pub loose: HashMap<String, Vec<u8>>,
    drawn: usize,
    drawings: usize,
    /// It is a page of the web or a mail, and not a book.
    pub site: bool,
    /// What styles hide is shown all the same.
    pub shows_all: bool,
    /// So many letters were hidden by styles, and so many are seen.
    pub letters: [usize; 2],
    /// Where the text begins, below the menus that stand above it, and how sure that is.
    main: Option<(u32, u8)>,
}

impl Weaver {
    pub fn of_site(shows_all: bool) -> Self {
        Self { site: true, shows_all, ..Default::default() }
    }
}

const VOID: [&str; 16] = ["br", "hr", "img", "image", "meta", "link", "input", "col", "wbr", "area", "base", "embed", "source", "track", "param", "mbp:pagebreak"];

fn is_block(name: &str) -> bool {
    matches!(
        name,
        "address" | "article" | "aside" | "blockquote" | "body" | "center" | "dd" | "details" | "div" | "dl" | "dt" | "fieldset" | "figcaption" | "figure" | "footer" | "form" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "header" | "html" | "li" | "main"
            | "nav" | "ol" | "p" | "pre" | "section" | "summary" | "table" | "tr" | "td" | "th" | "thead" | "tbody" | "tfoot" | "ul" | "caption" | "mbp:section" | "legend" | "hgroup" | "search" | "menu"
    )
}

/// Which heading it is.
fn level(name: &str) -> Option<u8> {
    match name.as_bytes() {
        [b'h', n @ b'1'..=b'6'] => Some(n - b'0'),
        _ => None,
    }
}

impl Weaver {
    pub fn is_full(&self) -> bool {
        self.maker.is_full()
    }

    fn now(&self) -> Open {
        self.open.last().cloned().unwrap_or(Open { size: 1.0, base: 1.0, ..Default::default() })
    }

    /// The next words can be reached by this name.
    pub fn place(&mut self, id: &str) {
        let at = self.maker.page.blocks.len() as u32;
        self.places.entry(format!("{}#{id}", self.part)).or_insert(at);
    }

    /// The pictures come out of a table with it, as cells have only room for words.
    fn put(&mut self, what: What, sign: Option<Sign>, side: Side) {
        if let Some(cell) = self.tables.last_mut().filter(|t| t.in_cell).and_then(|t| t.rows.last_mut()).and_then(|r| r.last_mut()) {
            return cell.blocks.push(Block { what, deep: 0, quoted: 0, sign, side });
        }
        let deep = self.lists.len() + self.open.iter().filter(|o| o.shift).count();
        self.maker.put(what, deep.min(20) as u8, sign, side);
    }

    /// Ends the paragraph.
    pub fn flush(&mut self) {
        let now = self.now();
        let before = std::mem::take(&mut self.before);
        if !before.is_empty() {
            self.put(What::Pictures(before), None, now.side);
        }
        let words = std::mem::take(&mut self.words);
        let heading = self.open.iter().rev().find_map(|o| level(&o.name));
        if !words.is_blank() {
            let words = words.trimmed();
            let sign = self.sign.take();
            match heading {
                Some(level) => self.put(What::Head(level, words), sign, now.side),
                None => self.put(What::Words(words), sign, now.side),
            }
        } else if words.text.contains('\u{A0}') && self.sign.is_none() && heading.is_none() {
            self.gap();
        }
        let after = std::mem::take(&mut self.after);
        if !after.is_empty() {
            self.put(What::Pictures(after), None, now.side);
        }
    }

    /// Some room between two parts of a chapter.
    pub fn gap(&mut self) {
        let is_gap = |b: &Block| matches!(&b.what, What::Words(w) if w.is_blank());
        if self.tables.is_empty() && self.maker.page.blocks.last().is_some_and(|b| !is_gap(b)) {
            let mut words = Words::default();
            words.add("\u{A0}", Look { size: 100, ..Default::default() });
            self.put(What::Words(words), None, Side::Begin);
        }
    }

    pub fn text(&mut self, text: &str) {
        let now = self.now();
        self.letters[usize::from(!now.hidden)] += if now.hidden && !now.styled { 0 } else { text.trim().len() };
        if now.hidden {
            return;
        }
        if now.pre {
            return self.code.push_str(text);
        }
        if self.tables.last().is_some_and(|t| !t.in_cell) && text.trim().is_empty() {
            return;
        }
        let is_space = |c: char| c.is_ascii_whitespace();
        let begins = self.words.text.is_empty() || self.words.text.ends_with(is_space);
        let mut out = String::with_capacity(text.len());
        for c in text.chars() {
            if !is_space(c) {
                // What no font has is of no use to anybody.
                if !c.is_control() && c != '\u{AD}' && c != '\u{FEFF}' {
                    out.push(c);
                }
            } else if !(out.ends_with(' ') || out.is_empty() && begins) {
                out.push(' ');
            }
        }
        let size = (now.size.min(now.base * 1.6) * 100.0).round().clamp(30.0, 250.0) as u8;
        self.words.add(&out, Look { size, ..now.look });
    }

    pub fn line_break(&mut self) {
        if self.now().pre {
            return self.code.push('\n');
        }

        self.words.add("\n", Look { size: 100, ..Default::default() });
    }

    pub fn picture(&mut self, one: Shown) {
        // One of a point or two only tells somebody that the page was read.
        if self.now().hidden || self.site && one.size.is_some_and(|[w, h]| w.min(h) < 0.2) {
            return;
        }
        if self.words.is_blank() { self.before.push(one) } else { self.after.push(one) }
    }

    pub fn begin(&mut self, name: &str, sides: &Sides, ways: &mut Ways) {
        if !sides.id.is_empty() {
            if is_block(name) {
                self.flush();
            }
            self.place(&sides.id);
        }
        match name {
            "br" => return self.line_break(),
            "hr" => {
                self.flush();
                return self.put(What::Line, None, Side::Begin);
            }
            "mbp:pagebreak" => return self.flush(),
            "img" | "image" => {
                // What stands there until a script brings the real one is of no use.
                let own = sides.from.as_deref().filter(|f| sides.lazy.is_none() || !f.starts_with("data:"));
                let from = own.or(sides.lazy.as_deref()).or(sides.link.as_deref()).filter(|_| !self.now().hidden).and_then(|f| ways(Ask::Picture(f)));
                match from {
                    Some(from) => {
                        // A letter that was drawn belongs to its word.
                        let letter = sides.about.chars().count() <= 2 && sides.about.chars().any(char::is_alphanumeric);
                        if letter && self.open.iter().any(|o| o.block) && self.words.is_blank() {
                            return self.text(&sides.about);
                        }
                        let size = match sides.size { [Some(w), Some(h)] if w > 0.0 && h > 0.0 => Some([w / 16.0, h / 16.0]), _ => None };
                        self.picture(Shown { from, about: sides.about.clone(), link: self.now().look.link, size });
                    }
                    None => self.text(&sides.about),
                }
                return;
            }
            _ if VOID.contains(&name) || self.open.len() >= DEEPEST => return,
            _ => {}
        }
        let before = self.now();
        let mut style = Style::default();
        for sheet in &self.sheets {
            style = sheet.of(name, &sides.class, &sides.id).over(style);
        }
        if !sides.style.is_empty() {
            style = Style::read(&sides.style).over(style);
        }
        let mut now = Open { name: name.to_owned(), list: false, shift: false, block: is_block(name) || style.block == Some(true), ..before };
        if now.block {
            self.flush();
        }
        if self.site {
            let sure = match name {
                "main" => 3,
                _ if sides.role == "main" => 3,
                "article" => 2,
                _ if matches!(sides.id.as_str(), "content" | "main" | "main-content" | "mw-content-text") => 1,
                _ => 0,
            };
            if sure > self.main.map_or(0, |m| m.1) && !before.hidden {
                self.main = Some((self.maker.page.blocks.len() as u32, sure));
            }
            // What can only be used with scripts, and what stands for something that does not play here.
            let in_name = || self.open.iter().any(|o| o.name == "summary" || level(&o.name).is_some());
            now.hidden |= matches!(name, "select" | "datalist" | "dialog" | "object" | "iframe" | "canvas" | "audio" | "video") || name == "button" && !in_name();
        }
        let look = &mut now.look;
        match name {
            // Here no script runs, and this is meant for that.
            "noscript" if self.site => {}
            "b" | "strong" | "th" | "dt" | "summary" => look.strong = true,
            "i" | "em" | "cite" | "dfn" | "var" => look.leaning = true,
            "u" | "ins" => look.under = true,
            "s" | "del" | "strike" => look.struck = true,
            "code" | "kbd" | "samp" | "tt" => look.code = true,
            "sup" => look.raised = 1,
            "sub" => look.raised = -1,
            "big" => now.size *= 1.2,
            "small" => now.size *= 0.85,
            "a" => if let Some(to) = sides.link.as_deref().and_then(|l| ways(Ask::Link(l))) {
                look.link = Some(self.maker.link(&to));
            },
            "center" => now.side = Side::Middle,
            "script" | "style" | "template" | "head" | "rp" | "noscript" | "title" => now.hidden = true,
            "rt" => self.text("("),
            _ if level(name).is_some() => (now.size, now.base) = (1.0, 1.0),
            _ => {}
        }
        if style.hidden == Some(true) && !self.shows_all && !now.hidden {
            (now.hidden, now.styled) = (true, true);
        }
        let look = &mut now.look;
        // That of a heading as a whole is given by which one it is.
        if level(name).is_none() {
            match style.size {
                Some(Size::Times(n)) => now.size *= n,
                Some(Size::Whole(n)) => now.size = n,
                None => {}
            }
        }
        now.size = now.size.clamp(0.3, 2.5);
        if now.block {
            now.base = now.size;
        }
        look.strong = style.strong.unwrap_or(look.strong);
        look.leaning = style.leaning.unwrap_or(look.leaning);
        // A line below what is around it goes through all of it.
        look.under |= style.under == Some(true);
        look.struck |= style.struck == Some(true);
        look.code |= style.code == Some(true) && !now.block;
        look.raised = style.raised.unwrap_or(look.raised);
        look.color = style.color.or(look.color);
        now.side = style.side.unwrap_or(now.side);
        match name {
            "ul" | "ol" | "menu" => {
                now.list = true;
                self.lists.push(((name == "ol").then_some(sides.start.unwrap_or(1)), style.signs != Some(false)));
            }
            "li" => {
                self.sign = match self.lists.last_mut() {
                    Some((_, false)) => None,
                    Some((Some(n), _)) => {
                        let own = sides.start.unwrap_or(*n);
                        *n = own.saturating_add(1);
                        Some(Sign::Number(own))
                    }
                    _ => Some(Sign::Dot),
                };
            }
            "dd" | "blockquote" => now.shift = true,
            "pre" => {
                self.code.clear();
                now.pre = true;
            }
            "table" => {
                if let Some(outer) = self.tables.last_mut() {
                    outer.layout = true;
                }
                self.tables.push(Table { head: true, from: self.open.len(), layout: matches!(sides.role.as_str(), "presentation" | "none"), ..Default::default() });
            }
            "tr" => if let Some(table) = self.tables.last_mut() {
                table.rows.push(Vec::new());
            },
            "td" | "th" => if let Some(table) = self.tables.last_mut() {
                if table.rows.is_empty() {
                    table.rows.push(Vec::new());
                }
                table.head &= table.rows.len() > 1 || name == "th";
                let row = table.rows.last_mut().expect("there is one");
                row.push(Draft { blocks: Vec::new(), over: sides.over.clamp(1, 60), down: sides.down.clamp(1, 2000) });
                table.in_cell = true;
                now.side = style.side.unwrap_or_default();
            },
            _ => {}
        }
        self.open.push(now);
    }

    pub fn end(&mut self, name: &str) {
        // A cell is not left by the end of what is outside of it.
        let least = if matches!(name, "table" | "tr" | "td" | "th" | "tbody" | "thead" | "tfoot") { 0 } else { self.open.iter().rposition(|o| matches!(o.name.as_str(), "td" | "th")).map_or(0, |n| n + 1) };
        if let Some(at) = self.open.iter().rposition(|o| o.name == name).filter(|n| *n >= least) {
            while self.open.len() > at {
                self.pop();
            }
        }
    }

    fn pop(&mut self) {
        let Some(last) = self.open.last().cloned() else { return };
        match last.name.as_str() {
            "pre" => {
                let text = std::mem::take(&mut self.code);
                let text = text.trim_matches(['\n', '\r']).replace('\r', "");
                if !text.trim().is_empty() && !last.hidden {
                    let colours = Vec::new();
                    self.put(What::Code { text, language: String::new(), colours }, None, Side::Begin);
                }
            }
            "rt" => self.text(")"),
            _ if last.block => self.flush(),
            _ => {}
        }
        // One without words has its sign all the same, when there is more in it.
        if last.name == "li" {
            self.sign = None;
        }
        self.open.pop();
        if last.list {
            self.lists.pop();
        }
        match last.name.as_str() {
            "td" | "th" => if let Some(table) = self.tables.last_mut() { table.in_cell = false },
            "table" => self.table(),
            _ => {}
        }
    }

    /// Closes what an element ends without saying so.
    fn make_room(&mut self, name: &str) {
        let inner = self.tables.last().map_or(0, |t| t.from + 1);
        let inner = if matches!(name, "tr" | "td" | "th" | "tbody" | "thead" | "tfoot") { inner } else { self.open.iter().rposition(|o| matches!(o.name.as_str(), "td" | "th")).map_or(0, |n| n + 1) };
        let ends: &[&str] = match name {
            "li" => &["li"],
            "dt" | "dd" => &["dt", "dd"],
            "tr" | "tbody" | "thead" | "tfoot" => &["tr"],
            "td" | "th" => &["td", "th"],
            _ if is_block(name) => &["p"],
            _ => return,
        };
        // Not farther out than the list that it belongs to.
        let inner = if name == "li" { inner.max(self.open.iter().rposition(|o| o.list).unwrap_or(0)) } else { inner };
        if let Some(at) = self.open.iter().rposition(|o| ends.contains(&o.name.as_str())).filter(|n| *n >= inner) {
            while self.open.len() > at {
                self.pop();
            }
        }
    }

    fn table(&mut self) {
        let Some(table) = self.tables.pop() else { return };
        let columns = table.rows.iter().map(|r| r.iter().map(|c| c.over).sum::<usize>()).max().unwrap_or(0);
        // Pages and mails put all they have into tables to give it a place.
        let is_layout = || {
            let odd = |b: &Block| matches!(b.what, What::Pictures(_) | What::Head(..) | What::Table(_) | What::Code { .. });
            table.layout || table.rows.len() < 2 && !table.head || table.rows.iter().flatten().any(|c| c.blocks.len() > 6 || c.blocks.iter().any(odd))
        };
        // One column only holds something in its place, and the same goes for what stands in another table.
        if columns <= 1 || if self.site { is_layout() } else { !self.tables.is_empty() } {
            for draft in table.rows.into_iter().flatten() {
                for block in draft.blocks {
                    self.put(block.what, block.sign, block.side);
                }
            }
            return;
        }
        let mut pictures = Vec::new();
        let mut down = vec![0usize; columns + 60];
        let mut rows = Vec::new();
        for row in table.rows {
            let mut cells: Vec<Cell> = Vec::new();
            let mut at = 0;
            for draft in row {
                while down.get(at).is_some_and(|d| *d > 0) {
                    down[at] -= 1;
                    at += 1;
                    cells.push(Cell { joined: true, over: 1, ..Default::default() });
                }
                down.iter_mut().skip(at).take(draft.over).for_each(|d| *d = draft.down - 1);
                at += draft.over;
                cells.push(Cell { words: cell(draft.blocks, &mut pictures), over: draft.over, joined: false });
            }
            while down.get(at).is_some_and(|d| *d > 0) {
                down[at] -= 1;
                at += 1;
                cells.push(Cell { joined: true, over: 1, ..Default::default() });
            }
            if !cells.is_empty() {
                rows.push(cells);
            }
        }
        let deep = self.lists.len().min(12) as u8;
        if self.tables.is_empty() {
            self.maker.table(rows, table.head, deep);
            return self.maker.pictures(pictures, deep, Side::Begin);
        }
        // In a cell of one that only gives it its place.
        let mut own = Maker::default();
        own.table(rows, table.head, 0);
        for block in own.page.blocks {
            self.put(block.what, block.sign, block.side);
        }
    }

    /// Reads a text and puts what it has to the page.
    pub fn weave(&mut self, text: &str, ways: &mut Ways) {
        self.weave_on(text, &mut 0, ways, &mut |_| false);
    }

    /// Goes on from a place until there is `enough`. True when nothing is left.
    pub fn weave_on(&mut self, text: &str, at: &mut usize, ways: &mut Ways, enough: &mut dyn FnMut(&Self) -> bool) -> bool {
        let mut tokens = Tokens::from(text, *at);
        let mut count = 0u32;
        loop {
            count += 1;
            if count % 64 == 0 && tokens.is_between() && enough(self) {
                *at = tokens.at;
                return false;
            }
            let from = tokens.at;
            let Some(token) = tokens.next() else { break };
            if self.is_full() {
                break;
            }
            match token {
                Token::Text(text) => {
                    // Most have no signs in them.
                    if text.contains('&') { self.text(&unescaped(text)) } else { self.text(text) }
                }
                Token::Raw(text) => if !self.now().hidden { self.text(text) },
                Token::Close(name) => {
                    let name = plain_name(name);
                    match name.as_str() {
                        "br" => self.line_break(),
                        name => self.end(name),
                    }
                }
                Token::Open(name, sides, closed) => {
                    let name = plain_name(name);
                    if name == "svg" && !closed {
                        self.drawing(tokens.whole(from, "svg"), ways);
                        continue;
                    }
                    self.make_room(&name);
                    self.begin(&name, &Sides::read(sides), ways);
                    if closed && !VOID.contains(&name.as_str()) {
                        self.end(&name);
                    }
                }
            }
        }
        while !self.open.is_empty() {
            self.pop();
        }
        self.flush();
        self.lists.clear();
        self.sign = None;
        *at = text.len();
        true
    }

    /// How many blocks there are, and how many of them are of the text that the page is about.
    pub fn count(&self) -> (usize, usize) {
        let all = self.maker.page.blocks.len();
        (all, self.main.map_or(0, |m| all - m.0 as usize))
    }

    /// One that is drawn in the text itself. Most only hold a picture, such as that of the cover.
    fn drawing(&mut self, text: &str, ways: &mut Ways) {
        const LARGEST: usize = 4 << 20;
        const MANY: usize = 64 << 20;
        let mut size = None;
        let mut only = None;
        let mut others = false;
        for token in Tokens::new(text) {
            let Token::Open(name, sides, _) = token else { continue };
            match local(name).to_ascii_lowercase().as_str() {
                "svg" if size.is_none() => {
                    let read = Sides::read(sides);
                    let field = value(sides, "viewBox").map(|v| v.split([' ', ',']).filter_map(|n| n.parse::<f32>().ok()).collect::<Vec<_>>());
                    size = Some(match (read.size, field.as_deref()) {
                        ([Some(w), Some(h)], _) => Some([w / 16.0, h / 16.0]),
                        (_, Some([_, _, w, h])) => Some([w / 16.0, h / 16.0]),
                        _ => None,
                    });
                }
                "image" if only.is_none() => only = Sides::read(sides).link.and_then(|l| ways(Ask::Picture(&l))),
                "path" | "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon" | "text" | "use" | "image" => others = true,
                _ => {}
            }
        }
        if let Some(from) = only.filter(|_| !others) {
            return self.picture(Shown { from, about: String::new(), link: self.now().look.link, size: None });
        }
        // Those in pages are mostly the signs on buttons. Below the text they would say nothing.
        if self.site && (self.now().hidden || size.flatten().is_none_or(|[w, h]: [f32; 2]| w.max(h) < 5.0)) {
            return;
        }
        self.drawn += text.len();
        if !others || text.len() > LARGEST || self.drawn > MANY {
            return;
        }
        // Names that the page around it has told of are told again, as it stands alone now.
        let mut own = text.to_owned();
        if let Some(at) = text.find(|c: char| c.is_ascii_whitespace() || c == '>') {
            let head = &text[..text.find('>').unwrap_or(text.len())];
            if text.contains("xlink:") && !head.contains("xmlns:xlink") {
                own.insert_str(at, " xmlns:xlink=\"http://www.w3.org/1999/xlink\"");
            }
            if !head.contains("xmlns=") && !head[1..at.max(1)].contains(':') {
                own.insert_str(at, " xmlns=\"http://www.w3.org/2000/svg\"");
            }
        }
        self.drawings += 1;
        let from = format!("{}drawing {}.svg", if self.site { PART } else { "" }, self.drawings);
        self.loose.insert(from.clone(), own.into_bytes());
        self.picture(Shown { from, about: String::new(), link: self.now().look.link, size: size.flatten() });
    }

    /// The whole page. `chapters` are names, how deep they stand, and the keys of places. `front` comes before all else.
    pub fn done(mut self, chapters: Vec<(String, u8, String)>, front: Option<Shown>) -> (Page, HashMap<String, Vec<u8>>) {
        self.flush();
        let page = std::mem::take(&mut self.maker.page);
        (self.built(page, chapters, front), self.loose)
    }

    /// What there is of it by now, while it goes on.
    pub fn so_far(&self) -> Page {
        self.built(self.maker.page.clone(), Vec::new(), None)
    }

    fn built(&self, mut page: Page, chapters: Vec<(String, u8, String)>, front: Option<Shown>) -> Page {
        // Some books have an empty line between all paragraphs, which says nothing then.
        let is_gap = |b: &Block| matches!(&b.what, What::Words(w) if w.is_blank());
        let less = page.blocks.iter().filter(|b| is_gap(b)).count() * 4 > page.blocks.len();
        let front = front.filter(|_| !page.blocks.iter().take(4).any(|b| matches!(b.what, What::Pictures(_))));
        let mut now = Vec::with_capacity(page.blocks.len() + 1);
        let mut blocks = Vec::with_capacity(page.blocks.len() + 1);
        blocks.extend(front.map(|f| Block { what: What::Pictures(vec![f]), deep: 0, quoted: 0, sign: None, side: Side::Middle }));
        for block in page.blocks {
            now.push(blocks.len() as u32);
            if !(less && is_gap(&block)) {
                blocks.push(block);
            }
        }
        let last = (blocks.len() as u32).saturating_sub(1);
        now.push(last);
        page.blocks = blocks;
        let place = |key: &str| {
            let part = key.split_once('#').map_or(key, |k| k.0);
            let at = self.places.get(key).or_else(|| self.places.get(&format!("{part}#")))?;
            Some(now.get(*at as usize).copied().unwrap_or(last).min(last))
        };
        let mut known = HashSet::new();
        for link in &mut page.links {
            if let Some(key) = link.strip_prefix('#') {
                match place(key) {
                    Some(at) => {
                        *link = format!("#b{at}");
                        if known.insert(at) {
                            page.places.push((format!("b{at}"), at));
                        }
                    }
                    None => *link = "#nowhere".into(),
                }
            }
        }
        page.chapters = chapters.into_iter().filter_map(|(name, deep, key)| Some((name, deep, place(&key)?))).collect();
        // A few lines above it do not have to be passed over.
        const FEW: u32 = 10;
        page.start = self.main.and_then(|m| now.get(m.0 as usize).copied()).filter(|n| (FEW..last).contains(n));
        even(&mut page);
        page
    }
}

/// Small letters, and without the word before the colon that says that it is HTML.
fn plain_name(name: &str) -> String {
    let name = name.to_ascii_lowercase();
    match name.split_once(':') {
        Some((before, own)) if before != "mbp" => own.to_owned(),
        _ => name,
    }
}

/// The size that most letters have becomes the usual one, whatever the book made of it.
fn even(page: &mut Page) {
    let mut count: HashMap<u8, u64> = HashMap::new();
    let each = |blocks: &mut Vec<Block>, does: &mut dyn FnMut(&mut Words, bool)| {
        for block in blocks {
            match &mut block.what {
                What::Words(words) => does(words, false),
                What::Head(_, words) => does(words, true),
                What::Table(table) => table.rows.iter_mut().flatten().for_each(|w| does(w, false)),
                _ => {}
            }
        }
    };
    each(&mut page.blocks, &mut |words, head| if !head {
        words.looks.iter().for_each(|(long, look)| *count.entry(look.size).or_default() += u64::from(*long));
    });
    count.remove(&0);
    let usual = count.into_iter().max_by_key(|c| (c.1, c.0)).map_or(100, |c| c.0);
    each(&mut page.blocks, &mut |words, head| {
        let mut looks: Vec<(u32, Look)> = Vec::with_capacity(words.looks.len());
        for (long, mut look) in std::mem::take(&mut words.looks) {
            let share = f32::from(look.size) * 100.0 / if head { 100.0 } else { f32::from(usual) };
            look.size = if look.size == 0 || (share - 100.0).abs() < 6.0 { 0 } else { share.round().clamp(40.0, 220.0) as u8 };
            match looks.last_mut() {
                Some(last) if last.1 == look => last.0 += long,
                _ => looks.push((long, look)),
            }
        }
        words.looks = looks;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn page(text: &str, css: &str) -> Page {
        let mut weaver = Weaver { sheets: vec![Rc::new(Sheet::read(css))], ..Default::default() };
        weaver.weave(text, &mut |ask| match ask {
            Ask::Link(to) if to.starts_with('#') => Some(format!("#{to}")),
            Ask::Link(to) => Some(to.to_owned()),
            Ask::Picture(from) => Some(from.to_owned()),
        });
        weaver.done(Vec::new(), None).0
    }

    fn text(b: &Block) -> &str {
        match &b.what { What::Words(w) | What::Head(_, w) => &w.text, What::Code { text, .. } => text, _ => "" }
    }

    fn whole(page: &Page) {
        let fits = |w: &Words| assert_eq!(w.looks.iter().map(|l| l.0).sum::<u32>() as usize, w.text.chars().count(), "{w:?}");
        for b in &page.blocks {
            match &b.what { What::Words(w) | What::Head(_, w) => fits(w), What::Table(t) => t.rows.iter().flatten().for_each(fits), _ => {} }
        }
    }

    #[test]
    fn text_is_taken_apart() {
        let all: Vec<_> = Tokens::new("<?xml version='1.0'?><!DOCTYPE html [<!ENTITY a \"b\">]><p class=\"a>b\">1 < 2<br/><!-- <b> --></p><style>a > b {}</style><![CDATA[<x>]]>").collect();
        assert_eq!(all[..4], [Token::Open("p", " class=\"a>b\"", false), Token::Text("1 "), Token::Text("< 2"), Token::Open("br", "", true)]);
        assert_eq!(all[4..], [Token::Close("p"), Token::Open("style", "", false), Token::Raw("a > b {}"), Token::Close("style"), Token::Raw("<x>")]);
        let given: Vec<_> = sides(" id=a  class='b c' xlink:href = \"d&amp;e\" checked x").collect();
        assert_eq!(given, [("id", "a"), ("class", "b c"), ("xlink:href", "d&amp;e"), ("checked", ""), ("x", "")]);
        assert_eq!(value(" xlink:href='a&amp;b'", "href").as_deref(), Some("a&b"));
        assert_eq!(unescaped("&eacute;&rsquo;&#1575;&#x6CC;&#150;&zwnj;&nothing; & &yuml;"), "é’ای–\u{200C}&nothing; & ÿ");
        assert_eq!(decoded(b"<?xml version=\"1.0\" encoding=\"windows-1251\"?>\xCF", encoding_rs::WINDOWS_1252).chars().last(), Some('П'));
        assert_eq!(decoded(b"caf\xE9", encoding_rs::WINDOWS_1252), "café");
    }

    #[test]
    fn paragraphs_and_how_they_look() {
        let css = "/* a */ @import 'b.css'; .it { font-style: italic } p.big{font-size:2em} .mid, h2 {text-align:center} .no{display:none} div p {font-weight:bold} @media print { p { display: none } } #own { font-weight: 700 } body { font-size: 0.8em }";
        let page = page("<html><head><title>No</title></head><body><h1 id='a'>One <br/> two</h1><p>Some <span class='it'>leaning</span>\n words.</p><p class='big mid'>Large</p><p class=no>hidden</p><p>x<sup>2</sup> <a href='#a'>up</a></p><p id=own>strong</p><p>And more words that are of the usual size, as most are.</p></body></html>", css);
        whole(&page);
        assert_eq!(page.blocks.iter().map(text).collect::<Vec<_>>(), ["One \ntwo", "Some leaning words.", "Large", "x2 up", "strong", "And more words that are of the usual size, as most are."]);
        let looks = |n: usize| match &page.blocks[n].what { What::Words(w) => w.looks.clone(), _ => panic!() };
        assert_eq!(looks(1), [(5, Look::default()), (7, Look { leaning: true, ..Default::default() }), (7, Look::default())]);
        assert_eq!((looks(2)[0].1.size, page.blocks[2].side), (200, Side::Middle));
        assert!(looks(3)[1].1.raised == 1 && looks(3).last().unwrap().1.link == Some(0) && looks(4)[0].1.strong);
        assert_eq!((page.links.clone(), page.places.clone()), (vec!["#b0".to_owned()], vec![("b0".to_owned(), 0)]));
    }

    #[test]
    fn lists_tables_and_pictures() {
        let page = page("<ol start=3><li>three<ul><li><p>in it</p></li></ul></li><li>four</li></ol><ul style='list-style:none'><li>bare</li></ul><p>before <img src='a.png' alt='About'> after</p><p><img src=b.png></p><table><tr><th>a</th><th>b</th></tr><tr><td rowspan=2>1<td>2<tr><td><p>3</p><p>4</p></table><table><tr><td><p>alone</p></td></tr></table><pre>x\n  y</pre><blockquote>said</blockquote><p>&nbsp;</p><p>on</p>", "");
        whole(&page);
        let signs: Vec<_> = page.blocks.iter().filter_map(|b| Some((b.sign.clone()?, b.deep, text(b)))).collect();
        assert_eq!(signs, [(Sign::Number(3), 1, "three"), (Sign::Dot, 2, "in it"), (Sign::Number(4), 1, "four")]);
        assert_eq!(page.blocks[3..5].iter().map(text).collect::<Vec<_>>(), ["bare", "before after"]);
        assert!(matches!(&page.blocks[5].what, What::Pictures(p) if p[0].from == "a.png" && p[0].about == "About"));
        let What::Table(table) = &page.blocks[7].what else { panic!("{:?}", page.blocks[7]) };
        assert_eq!((table.head, table.rows.len(), table.joined.clone(), &table.rows[2][1].text[..]), (true, 3, vec![(2, 0, true)], "3\n4"));
        assert_eq!(page.blocks[8..].iter().map(text).collect::<Vec<_>>(), ["alone", "x\n  y", "said", "\u{A0}", "on"]);
        assert_eq!(page.blocks[10].deep, 1);
    }

    #[test]
    fn drawings_in_the_text_are_kept() {
        let mut weaver = Weaver::default();
        weaver.weave("<p>a</p><svg viewBox='0 0 160 80'><path d='M0 0h9'/><use xlink:href='#x'/></svg><svg><image xlink:href='cover.jpg'/></svg><p>b</p>", &mut |ask| if let Ask::Picture(p) = ask { Some(p.into()) } else { None });
        let (page, loose) = weaver.done(Vec::new(), None);
        let What::Pictures(all) = &page.blocks[1].what else { panic!("{:?}", page.blocks) };
        assert_eq!((all.len(), all[0].size, &all[1].from[..]), (2, Some([10.0, 5.0]), "cover.jpg"));
        assert!(String::from_utf8_lossy(&loose[&all[0].from]).starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink="));
    }

    #[test]
    fn odd_ones_do_no_harm() {
        let deep = "<div>".repeat(5000) + "x";
        let tables = "<table><tr><td>".repeat(300) + "y";
        for text in ["", "<", "</", "<p", "<a href=", "<img>", "</li></ul></table></td>x", "<td>x", "<tr><td>x</table>y", "<svg", "<svg><path", "<style>x", "<p a='>x", "&#xFFFFFFFF;", "<table><tr><td colspan=99999 rowspan=99999>a<td>b<tr><td>c</table>", "<ol start=18446744073709551615><li>a<li>b", "<![CDATA[", "<!x[", "é<é>é", &deep, &tables] {
            whole(&page(text, "a{b{c}"));
        }
    }
}
