//! A page of our own: headings, paragraphs, lists, tables, code and pictures, whatever kind of file they came from.
//! Markdown is read here, and Office files in `office`.

use super::colour::{Colours, Language};
use pulldown_cmark::{Alignment, BlockQuoteKind, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use serde::{Deserialize, Serialize};

fn no<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

/// Most of it is not said, so that a long page does not become much longer on its way to the window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    #[serde(skip_serializing_if = "no")]
    pub strong: bool,
    #[serde(skip_serializing_if = "no")]
    pub leaning: bool,
    #[serde(skip_serializing_if = "no")]
    pub code: bool,
    #[serde(skip_serializing_if = "no")]
    pub struck: bool,
    #[serde(skip_serializing_if = "no")]
    pub under: bool,
    /// Above the line with 1, and below it with -1.
    #[serde(skip_serializing_if = "no")]
    pub raised: i8,
    /// How large the letters are, in hundredths of the usual size, or 0 for that.
    #[serde(skip_serializing_if = "no")]
    pub size: u8,
    #[serde(skip_serializing_if = "no")]
    pub color: Option<[u8; 3]>,
    /// The ground behind it.
    #[serde(skip_serializing_if = "no")]
    pub mark: Option<[u8; 3]>,
    /// Where it leads, by its number.
    #[serde(skip_serializing_if = "no")]
    pub link: Option<u32>,
}

/// Some text, and how its parts look: so many letters of each.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Words {
    pub text: String,
    pub looks: Vec<(u32, Look)>,
}

impl Words {
    pub fn add(&mut self, text: &str, look: Look) {
        let long = text.chars().count() as u32;
        self.text.push_str(text);
        match self.looks.last_mut() {
            _ if long == 0 => {}
            Some(last) if last.1 == look => last.0 += long,
            _ => self.looks.push((long, look)),
        }
    }

    /// With all of its looks.
    pub fn join(&mut self, other: &Self) {
        let mut chars = other.text.chars();
        for (long, look) in &other.looks {
            let part: String = chars.by_ref().take(*long as usize).collect();
            self.add(&part, *look);
        }
    }

    pub fn is_blank(&self) -> bool {
        self.text.trim().is_empty()
    }

    /// Without the blanks before the first word.
    pub fn from_first(mut self) -> Self {
        let bare = self.text.trim_start().len();
        let mut less = self.text[..self.text.len() - bare].chars().count() as u32;
        self.text.drain(..self.text.len() - bare);
        self.looks.retain_mut(|(long, _)| {
            let cut = less.min(*long);
            less -= cut;
            *long -= cut;
            *long > 0
        });
        self
    }

    /// Without the breaks and spaces at its end.
    pub fn trimmed(mut self) -> Self {
        let bare = self.text.trim_end().len();
        let mut less = self.text[bare..].chars().count() as u32;
        self.text.truncate(bare);
        while let Some(last) = self.looks.last_mut().filter(|_| less > 0) {
            let cut = last.0.min(less);
            last.0 -= cut;
            less -= cut;
            if last.0 == 0 {
                self.looks.pop();
            }
        }
        self
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Side {
    /// Where one begins to read.
    #[default]
    Begin,
    Middle,
    End,
    Left,
    Right,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shown {
    /// As it is written in the page: beside the file, or on the web. In an Office file it is the name of a part of that.
    pub from: String,
    pub about: String,
    pub link: Option<u32>,
    /// How large it is to be, as so many times the size of the letters.
    #[serde(default, skip_serializing_if = "no")]
    pub size: Option<[f32; 2]>,
}

/// Rows and columns. Large ones are cut into several, one below the other.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rows {
    pub sides: Vec<Side>,
    pub rows: Vec<Vec<Words>>,
    /// The first row has the names.
    pub head: bool,
    /// Cells that are one with the cell before them, or with `true` with the one above: their row and column.
    pub joined: Vec<(u32, u32, bool)>,
    /// How wide the columns are beside each other, when that is known.
    pub shares: Vec<f32>,
    /// It goes on in the next block.
    pub more: bool,
}

/// Names that the page has and not the file, so that they come in the language of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Named {
    /// What the speaker of a slide wrote for themself.
    Notes,
    /// The end was left out.
    Cut,
    /// Of a mail: who wrote it, to whom, and so on.
    From,
    To,
    Copy,
    Date,
    Files,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum What {
    Words(Words),
    /// From 1, the largest, to 6.
    Head(u8, Words),
    Code { text: String, language: String, colours: Vec<Colours> },
    Table(Rows),
    /// Its number, whether it is left out when the slides are shown, and what it is called.
    Slide(u32, bool, Words),
    Named(Named),
    /// Names and values, as they stand above a mail.
    Fields(Vec<(Named, Words)>),
    /// One or several beside each other.
    Pictures(Vec<Shown>),
    Line,
}

/// What stands before a part of a list.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Sign {
    Dot,
    Number(u64),
    Task(bool),
    /// The number of a note.
    Note(String),
    /// Any other sign, as it is written.
    Text(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Block {
    pub what: What,
    /// How many lists and how many quotes it lies in.
    pub deep: u8,
    pub quoted: u8,
    pub sign: Option<Sign>,
    #[serde(default, skip_serializing_if = "no")]
    pub side: Side,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Page {
    pub blocks: Vec<Block>,
    pub links: Vec<String>,
    /// What a link to a part of the page is called, and the block that it leads to.
    pub places: Vec<(String, u32)>,
    /// Those that a book names itself: how deep they stand, and where they begin.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chapters: Vec<(String, u8, u32)>,
    /// This is only its beginning, and all of it comes when it is asked for again.
    #[serde(default, skip_serializing_if = "no")]
    pub more: bool,
    /// Where the text itself begins, when there is much above it.
    #[serde(default, skip_serializing_if = "no")]
    pub start: Option<u32>,
}

/// More are left out.
pub const MOST: usize = 50_000;

/// As the web pages of others name the headings: small letters, and lines for spaces.
pub fn place_name(text: &str) -> String {
    text.trim().chars().filter_map(|c| match c {
        c if c.is_alphanumeric() || c == '_' || c == '-' => Some(c.to_lowercase().collect::<String>()),
        c if c.is_whitespace() => Some("-".into()),
        // Marks belong to their letters.
        c if unicode_bidi::bidi_class(c) == unicode_bidi::BidiClass::NSM => Some(c.into()),
        _ => None,
    }).collect()
}

#[derive(Default)]
struct Writer {
    page: Page,
    words: Words,
    look: Look,
    /// How often each of them was begun.
    strong: u32,
    leaning: u32,
    struck: u32,
    keyed: u32,
    /// The lists around, each with its next number.
    lists: Vec<Option<u64>>,
    quoted: u8,
    sign: Option<Sign>,
    head: Option<u8>,
    pictures: Vec<Shown>,
    /// The picture whose words come now.
    picture: Option<Shown>,
    code: Option<(String, String)>,
    table: Option<(Vec<Side>, Vec<Vec<Words>>)>,
    /// Between `<script>` and its end, and the like.
    hidden: u32,
}

impl Writer {
    fn put(&mut self, what: What) {
        if self.page.blocks.len() < MOST {
            let deep = self.lists.len().min(20) as u8;
            self.page.blocks.push(Block { what, deep, quoted: self.quoted, sign: self.sign.take(), side: Side::Begin });
        }
    }

    /// Ends what was written so far.
    fn flush(&mut self) {
        let words = std::mem::take(&mut self.words).trimmed();
        if !words.is_blank() {
            match self.head {
                Some(size) => {
                    let mut name = place_name(&words.text);
                    let same = self.page.places.iter().filter(|p| p.0 == name || p.0.strip_prefix(&name).and_then(|r| r.strip_prefix('-')).is_some_and(|r| r.parse::<u32>().is_ok())).count();
                    if same > 0 {
                        name = format!("{name}-{same}");
                    }
                    self.page.places.push((name, self.page.blocks.len() as u32));
                    self.put(What::Head(size, words));
                }
                None => self.put(What::Words(words)),
            }
        }
        let pictures = std::mem::take(&mut self.pictures);
        if !pictures.is_empty() {
            self.put(What::Pictures(pictures));
        }
    }

    fn look(&self) -> Look {
        Look { strong: self.strong > 0, leaning: self.leaning > 0, struck: self.struck > 0, code: self.keyed > 0, ..self.look }
    }

    fn write(&mut self, text: &str) {
        if self.hidden > 0 {
            return;
        }
        if let Some(picture) = &mut self.picture {
            return picture.about.push_str(text);
        }
        if let Some((_, code)) = &mut self.code {
            return code.push_str(text);
        }
        // A line begins with its first word.
        let text = if self.words.text.is_empty() || self.words.text.ends_with('\n') { text.trim_start_matches([' ', '\n']) } else { text };
        let look = self.look();
        self.words.add(text, look);
    }

    fn link(&mut self, to: &str) {
        let known = self.page.links.iter().position(|l| l == to);
        let n = known.unwrap_or_else(|| {
            self.page.links.push(to.to_owned());
            self.page.links.len() - 1
        });
        self.look.link = Some(n as u32);
    }

    fn picture(&mut self, one: Shown) {
        // In a cell there is only room for its words.
        if self.table.is_some() || self.head.is_some() {
            let about = if one.about.is_empty() { "🖼" } else { &one.about };
            return self.write(about);
        }
        // Small ones in the middle of a sentence would tear it apart, so they come below it.
        self.pictures.push(one);
    }

    /// The few elements that people write in Markdown because it has no signs for them. Of all others only the text is kept.
    fn html(&mut self, html: &str) {
        let mut rest = html;
        while !rest.is_empty() {
            let Some(at) = rest.find('<') else { return self.html_text(rest) };
            self.html_text(&rest[..at]);
            rest = &rest[at..];
            if let Some(note) = rest.strip_prefix("<!--") {
                rest = note.find("-->").map_or("", |n| &note[n + 3..]);
                continue;
            }
            let Some(end) = tag_end(rest) else { return };
            let tag = &rest[1..end];
            rest = &rest[end + 1..];
            self.tag(tag);
        }
    }

    fn html_text(&mut self, text: &str) {
        // Breaks in it are only spaces.
        let mut out = String::new();
        for c in text.chars() {
            if !c.is_whitespace() { out.push(c) } else if !out.ends_with(' ') { out.push(' ') }
        }
        let out = if self.words.text.ends_with([' ', '\n']) { out.trim_start() } else { &out };
        let out = unescaped(out);
        self.write(&out);
    }

    fn tag(&mut self, tag: &str) {
        let (ends, tag) = tag.strip_prefix('/').map_or((false, tag), |t| (true, t));
        let name: String = tag.chars().take_while(char::is_ascii_alphanumeric).collect::<String>().to_lowercase();
        let count = |n: &mut u32| if ends { *n = n.saturating_sub(1) } else { *n += 1 };
        match &name[..] {
            "br" => self.words.add("\n", Look::default()),
            "b" | "strong" => count(&mut self.strong),
            "i" | "em" | "cite" => count(&mut self.leaning),
            "s" | "del" | "strike" => count(&mut self.struck),
            "code" | "kbd" | "samp" | "tt" => count(&mut self.keyed),
            "script" | "style" | "template" => count(&mut self.hidden),
            "summary" => {
                self.flush();
                count(&mut self.strong);
            }
            "a" if ends => self.look.link = None,
            "a" => if let Some(to) = side(tag, "href") { self.link(&to) },
            "img" => if let Some(from) = side(tag, "src") {
                let one = Shown { from, about: side(tag, "alt").unwrap_or_default(), link: self.look.link, size: None };
                self.picture(one);
            },
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.flush();
                self.head = (!ends).then(|| name.as_bytes()[1] - b'0');
            }
            "hr" => {
                self.flush();
                self.put(What::Line);
            }
            "li" => {
                self.flush();
                self.sign = (!ends).then_some(Sign::Dot);
            }
            "p" | "div" | "table" | "tr" | "ul" | "ol" | "dl" | "dt" | "dd" | "details" | "blockquote" | "section" | "center" | "picture" | "pre" => self.flush(),
            "td" | "th" if ends => self.write(" "),
            _ => {}
        }
    }
}

/// Where a tag ends, as its sign may also stand in quotes.
fn tag_end(tag: &str) -> Option<usize> {
    let mut quote = None;
    tag.char_indices().find(|(_, c)| {
        match quote {
            Some(q) if q == *c => quote = None,
            None if matches!(c, '"' | '\'') => quote = Some(*c),
            _ => {}
        }
        quote.is_none() && *c == '>'
    }).map(|f| f.0)
}

/// The value that an element gives to a name.
fn side(tag: &str, name: &str) -> Option<String> {
    let small = tag.to_ascii_lowercase();
    let mut from = 0;
    loop {
        let at = from + small[from..].find(name)?;
        from = at + name.len();
        let rest = tag[from..].trim_start();
        let alone = small[..at].ends_with(|c: char| c.is_whitespace() || matches!(c, '"' | '\''));
        let Some(value) = rest.strip_prefix('=').filter(|_| alone).map(str::trim_start) else { continue };
        let value = match value.chars().next()? {
            q @ ('"' | '\'') => value[1..].split(q).next()?,
            _ => value.split(|c: char| c.is_whitespace() || c == '>').next()?,
        };
        return Some(unescaped(value.trim()));
    }
}

fn unescaped(text: &str) -> String {
    if !text.contains('&') {
        return text.to_owned();
    }
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest.char_indices().take(12).find(|(_, c)| *c == ';').map(|f| f.0);
        let sign = end.and_then(|end| match &rest[1..end] {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some('\u{A0}'),
            "copy" => Some('©'),
            "mdash" => Some('—'),
            "ndash" => Some('–'),
            "hellip" => Some('…'),
            "zwnj" => Some('\u{200C}'),
            n => {
                let n = n.strip_prefix('#')?;
                let n = n.strip_prefix(['x', 'X']).map_or_else(|| n.parse().ok(), |x| u32::from_str_radix(x, 16).ok())?;
                char::from_u32(n).filter(|c| !c.is_control())
            }
        });
        match (sign, end) {
            (Some(c), Some(end)) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out + rest
}

impl Page {
    pub fn markdown(text: &str) -> Self {
        let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS | Options::ENABLE_FOOTNOTES | Options::ENABLE_GFM | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS;
        let mut w = Writer::default();
        for event in Parser::new_ext(text, options) {
            w.event(event);
        }
        w.flush();
        // With the marks of code, as it needs the whole of it.
        w.page
    }
}

impl Writer {
    fn event(&mut self, event: Event) {
        match event {
            Event::Text(text) => self.write(&text),
            Event::Code(text) => {
                self.keyed += 1;
                self.write(&text);
                self.keyed -= 1;
            }
            Event::InlineMath(text) | Event::DisplayMath(text) => self.write(&text),
            Event::Html(html) | Event::InlineHtml(html) => self.html(&html),
            Event::SoftBreak => self.write(" "),
            Event::HardBreak => self.words.add("\n", Look::default()),
            Event::Rule => {
                self.flush();
                self.put(What::Line);
            }
            Event::TaskListMarker(done) => self.sign = Some(Sign::Task(done)),
            Event::FootnoteReference(name) => {
                let before = self.look.link;
                self.link(&format!("#fn-{name}"));
                self.write(&format!("[{name}]"));
                self.look.link = before;
            }
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
        }
    }

    fn start(&mut self, tag: Tag) {
        match tag {
            Tag::Paragraph => {}
            Tag::Heading { level, .. } => {
                self.flush();
                self.head = Some(match level { HeadingLevel::H1 => 1, HeadingLevel::H2 => 2, HeadingLevel::H3 => 3, HeadingLevel::H4 => 4, HeadingLevel::H5 => 5, HeadingLevel::H6 => 6 });
            }
            Tag::BlockQuote(kind) => {
                self.flush();
                self.quoted = self.quoted.saturating_add(1).min(20);
                let name = match kind {
                    Some(BlockQuoteKind::Note) => "Note",
                    Some(BlockQuoteKind::Tip) => "Tip",
                    Some(BlockQuoteKind::Important) => "Important",
                    Some(BlockQuoteKind::Warning) => "Warning",
                    Some(BlockQuoteKind::Caution) => "Caution",
                    None => return,
                };
                let mut words = Words::default();
                words.add(name, Look { strong: true, ..Look::default() });
                self.put(What::Words(words));
            }
            Tag::CodeBlock(kind) => {
                self.flush();
                let language = match kind {
                    CodeBlockKind::Fenced(name) => name.split([' ', ',', '{']).next().unwrap_or_default().to_owned(),
                    CodeBlockKind::Indented => String::new(),
                };
                self.code = Some((language, String::new()));
            }
            Tag::List(first) => {
                self.flush();
                self.lists.push(first);
            }
            Tag::Item => {
                self.flush();
                self.sign = Some(match self.lists.last_mut() {
                    Some(Some(n)) => {
                        *n += 1;
                        Sign::Number(*n - 1)
                    }
                    _ => Sign::Dot,
                });
            }
            Tag::FootnoteDefinition(name) => {
                self.flush();
                self.page.places.push((format!("fn-{name}"), self.page.blocks.len() as u32));
                self.lists.push(None);
                self.sign = Some(Sign::Note(name.to_string()));
            }
            Tag::Table(sides) => {
                self.flush();
                let sides = sides.iter().map(|s| match s { Alignment::None => Side::Begin, Alignment::Left => Side::Left, Alignment::Center => Side::Middle, Alignment::Right => Side::Right });
                self.table = Some((sides.collect(), Vec::new()));
            }
            Tag::TableHead | Tag::TableRow => if let Some((_, rows)) = &mut self.table { rows.push(Vec::new()) },
            Tag::TableCell => self.words = Words::default(),
            Tag::Emphasis => self.leaning += 1,
            Tag::Strong => self.strong += 1,
            Tag::Strikethrough => self.struck += 1,
            Tag::Link { dest_url, .. } => self.link(&dest_url),
            Tag::Image { dest_url, .. } => self.picture = Some(Shown { from: dest_url.to_string(), about: String::new(), link: self.look.link, size: None }),
            Tag::MetadataBlock(_) => self.hidden += 1,
            Tag::HtmlBlock => self.flush(),
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph | TagEnd::HtmlBlock => self.flush(),
            TagEnd::Heading(_) => {
                self.flush();
                self.head = None;
            }
            TagEnd::BlockQuote(_) => {
                self.flush();
                self.quoted = self.quoted.saturating_sub(1);
            }
            TagEnd::CodeBlock => if let Some((language, text)) = self.code.take() {
                let text = text.trim_end_matches('\n').to_owned();
                let known = if language.is_empty() || text.len() > 200_000 { None } else { Language::find(&language) };
                let colours = known.map(|l| l.whole(&text)).unwrap_or_default();
                self.put(What::Code { text, language, colours });
            },
            TagEnd::List(_) | TagEnd::FootnoteDefinition => {
                self.flush();
                self.lists.pop();
                self.sign = None;
            }
            TagEnd::Item => {
                self.flush();
                // One without words still has its sign.
                if self.sign.is_some() {
                    self.put(What::Words(Words::default()));
                }
            }
            TagEnd::Table => if let Some((sides, rows)) = self.table.take().filter(|t| !t.1.is_empty()) {
                self.put(What::Table(Rows { sides, rows, head: true, ..Default::default() }));
            },
            TagEnd::TableCell => {
                let words = std::mem::take(&mut self.words).trimmed();
                if let Some(row) = self.table.as_mut().and_then(|t| t.1.last_mut()) {
                    row.push(words);
                }
            }
            TagEnd::Emphasis => self.leaning = self.leaning.saturating_sub(1),
            TagEnd::Strong => self.strong = self.strong.saturating_sub(1),
            TagEnd::Strikethrough => self.struck = self.struck.saturating_sub(1),
            TagEnd::Link => self.look.link = None,
            TagEnd::Image => if let Some(one) = self.picture.take() { self.picture(one) },
            TagEnd::MetadataBlock(_) => self.hidden = self.hidden.saturating_sub(1),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn paragraphs_headings_and_looks() {
        let page = Page::markdown("---\ntitle: x\n---\n# The *first* one\n\nSome **strong `code`** and [a link](b.md) in\ntwo lines.  \nA new line.\n\n---\n\n## متن فارسی\n");
        whole(&page);
        assert_eq!(page.blocks.len(), 4);
        assert_eq!(page.places, [("the-first-one".to_owned(), 0), ("متن-فارسی".to_owned(), 3)]);
        assert_eq!(text(&page.blocks[1]), "Some strong code and a link in two lines.\nA new line.");
        let What::Words(words) = &page.blocks[1].what else { panic!() };
        assert!(words.looks.iter().any(|(long, l)| *long == 4 && l.strong && l.code) && words.looks.iter().any(|(long, l)| *long == 6 && l.link == Some(0)));
        assert_eq!((page.links.clone(), &page.blocks[2].what), (vec!["b.md".to_owned()], &What::Line));
    }

    #[test]
    fn lists_quotes_tables_and_code() {
        let page = Page::markdown("3. one\n4. two\n   - [x] in it\n   - [ ] open\n\n> [!NOTE]\n> said\n\n| a | b |\n|:-:|--:|\n| 1 | **2** |\n\n```rust\nfn main() {}\n```\n\nSee[^1].\n\n[^1]: A note.\n");
        whole(&page);
        let signs: Vec<_> = page.blocks.iter().filter_map(|b| b.sign.clone().map(|s| (s, b.deep))).collect();
        assert_eq!(signs, [(Sign::Number(3), 1), (Sign::Number(4), 1), (Sign::Task(true), 2), (Sign::Task(false), 2), (Sign::Note("1".into()), 1)]);
        assert_eq!(page.blocks.iter().filter(|b| b.quoted == 1).map(text).collect::<Vec<_>>(), ["Note", "said"]);
        let (sides, rows) = page.blocks.iter().find_map(|b| if let What::Table(t) = &b.what { Some((&t.sides, &t.rows)) } else { None }).unwrap();
        assert_eq!((&sides[..], rows.len(), &rows[1][1].text[..], rows[1][1].looks[0].1.strong), (&[Side::Middle, Side::Right][..], 2, "2", true));
        assert!(page.blocks.iter().any(|b| matches!(&b.what, What::Code { text, colours, .. } if text == "fn main() {}" && colours.len() == 1 && colours[0].len() > 2)));
        assert!(page.places.iter().any(|p| p.0 == "fn-1"));
    }

    #[test]
    fn the_html_that_people_write_in_it() {
        let page = Page::markdown("<p align=\"center\">\n  <img src=\"logo.png\" alt=\"A &amp; B\">\n  <a href='https://a.b/?x=1&amp;y=2'><img src=https://c.d/e.svg></a>\n</p>\n\n<h1 align=center>The name</h1>\n\nPress <kbd>Ctrl</kbd> and<br>go &zwnj;on ![small](s.png).\n\n<script>alert(1)</script><!-- not > this -->\n\n<details><summary>More</summary>\n\nInside\n\n</details>");
        whole(&page);
        let What::Pictures(two) = &page.blocks[0].what else { panic!("{:?}", page.blocks) };
        assert_eq!((two.len(), &two[0].about[..], &two[1].from[..], two[1].link), (2, "A & B", "https://c.d/e.svg", Some(0)));
        assert_eq!(page.links[0], "https://a.b/?x=1&y=2");
        assert!(matches!(&page.blocks[1].what, What::Head(1, w) if w.text == "The name"));
        let words: Vec<_> = page.blocks.iter().map(text).filter(|t| !t.is_empty()).collect();
        assert_eq!(words, ["The name", "Press Ctrl and\ngo \u{200C}on .", "More", "Inside"]);
    }

    #[test]
    fn odd_ones_do_no_harm() {
        for text in ["<", "<a href=", "<img src>", "&#xFFFFFFFF;&", "[^x]", "|a|\n|-|", "```", "> ".repeat(500).as_str(), "- ".repeat(500).as_str(), "<b", "</li></ul></b></script>x"] {
            whole(&Page::markdown(text));
        }
    }
}
