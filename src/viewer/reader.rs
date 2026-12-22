//! An open text, in the process that reads: what the window asks of it, and what it answers.

use super::colour::{Colours, Language};
use super::office::{self, About, Office, Parts};
use super::page::Page;
use super::table::Table;
use super::text::{Coding, Hit, Known, Row, Store, Text};
use super::site::{self, Site};
use super::font::{self, Drawn, Font};
use super::model::{Format, Model, Shape, Step};
use super::{Result, Trouble, arrange, base, fold, kind, mail, novel};
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// The ways to look at a text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum How {
    #[default]
    Lines,
    Grid,
    Page,
    /// The letters of a font.
    Signs,
    /// A thing that can be turned.
    Model,
}

/// How it is to be opened. What is not said is found out.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Wish {
    pub coding: Option<String>,
    pub how: Option<How>,
    /// With a line for each part, as programs write some without any.
    pub arranged: Option<bool>,
    /// Which table of several.
    pub sheet: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Facts {
    pub how: How,
    /// Beside the lines, which every text has.
    pub other: Option<How>,
    pub coding: String,
    pub ends: String,
    pub language: Option<String>,
    pub long: u64,
    pub arranged: bool,
    pub can_arrange: bool,
    /// The names of the columns.
    pub head: Option<Vec<String>>,
    /// Only of Office files.
    pub office: Option<Box<About>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Want {
    Rows { from: u32, count: u32 },
    Colours { from: u32, count: u32 },
    Cells { from: u32, count: u32 },
    /// To look further through it.
    Grow,
    Find { asked: String, from: u32 },
    /// Where what stands further in below a row ends.
    Fold(u32),
    /// The row of a line.
    Line(u32),
    Text { from: (u32, u32), to: (u32, u32) },
    Sort(Option<(u32, bool)>),
    Page,
    /// A picture that lies in the file.
    Part(String),
    /// What was asked for with `Needs`, in the same order.
    Given(Vec<String>),
    /// A text in the letters of a font, so large and on a line so wide, in points.
    Set { text: String, size: u32, wide: u32 },
    /// Some of its signs, in rows of so many, each in a field so wide and high.
    Signs { from: u32, count: u32, columns: u32, field: u32 },
    /// A model, ready to be drawn.
    Shape,
    /// All sides of its triangles.
    Edges,
    /// What was asked for with `Files`, in the same order: open files, by their numbers in the process that reads.
    Handed(Vec<Option<u64>>),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Answer {
    Rows(Vec<Row>),
    Colours(Vec<Colours>),
    /// The number of each in the file, and what is in it.
    Cells(Vec<(u32, Vec<String>)>),
    /// Also how many columns there are.
    Known(Known, u32),
    /// The first row that was not looked through, and whether that was the last.
    Found(Vec<Hit>, u32, bool),
    Fold(u32),
    Line(u32),
    Text(String),
    Sorted,
    Page(Page),
    /// Each letter is one byte, as the answers are texts.
    Part(String),
    /// Styles that lie beside the file, which only the window may open.
    Needs(Vec<String>),
    Drawn(Drawn),
    /// Files that lie beside a model and belong to it.
    Files(Vec<String>),
    /// What there is to be drawn comes behind it, as it is long.
    Shape(Box<Shape>),
    /// The same: two numbers of corners for each.
    Edges { long: u64, #[serde(skip)] bytes: Vec<u8> },
}

impl Answer {
    /// What comes behind the answer, and how long that has to be.
    pub fn behind(&mut self) -> Option<(u64, &mut Vec<u8>)> {
        match self {
            Self::Shape(shape) => Some((shape.long(), &mut shape.bytes)),
            Self::Edges { long, bytes } => Some((*long, bytes)),
            _ => None,
        }
    }
}

/// So many are given at once.
pub const MOST_ROWS: u32 = 1000;
/// What is copied may be so long.
pub const COPIED: usize = 64 << 20;
/// A longer Markdown is shown as lines.
const PAGE: u64 = 8 << 20;
/// All of a model is in memory while it is read.
const MODEL: u64 = 800 << 20;
/// The same of each file that belongs to it.
pub const BESIDE: u64 = 256 << 20;
/// A longer first line was written by a program.
const LONG: usize = 2000;
/// A window that waits for an answer should not wait longer.
const MOMENT: Duration = Duration::from_millis(60);

enum What {
    Text(Text),
    Table(Table),
    /// It is handed out once.
    Page(Option<Page>, Parts),
    /// This one in two steps, and its parts stay.
    Site(Box<Site>),
    Font(Box<Font>),
    Model(Box<Model>),
}

pub struct Reader {
    what: What,
    language: Option<Language>,
    /// The words of the last search, ready to be compared.
    asked: (String, Vec<char>),
}

impl Reader {
    #[cfg(test)]
    pub fn open(store: Store, name: &str, wish: &Wish) -> Result<(Self, Facts)> {
        Self::open_with(store, None, name, wish)
    }

    /// `near` is a second file that belongs to it.
    pub fn open_with(store: Store, near: Option<Store>, name: &str, wish: &Wish) -> Result<(Self, Facts)> {
        let long = store.long();
        if long == 0 {
            return Err(Trouble::Empty);
        }
        let mut name = name;
        let head = store.read(0, 4096)?;
        if base::is_one(&head) {
            let (table, about) = base::open(store, near, wish.sheet)?;
            let facts = Facts { how: How::Grid, long, head: table.head.clone(), office: Some(Box::new(about)), ..Default::default() };
            return Ok((Self { what: What::Table(table), language: None, asked: Default::default() }, facts));
        }
        if font::is_one(&head, name) {
            if long > super::picture::MOST_BYTES {
                return Err(Trouble::TooLarge);
            }
            let (font, about) = font::open(store.read(0, long as usize)?, name, wish.sheet)?;
            let facts = Facts { how: How::Signs, long, coding: "UTF-8".into(), office: Some(Box::new(about)), ..Default::default() };
            return Ok((Self { what: What::Font(Box::new(font)), language: None, asked: Default::default() }, facts));
        }
        let model = Format::of(&head, long, name).filter(|_| long <= MODEL);
        let is_told = model.is_some_and(|m| m.is_text(&head, long));
        if let Some(format) = model
            && !(is_told && wish.how == Some(How::Lines))
        {
            let facts = Facts { how: How::Model, other: is_told.then_some(How::Model), long, coding: "UTF-8".into(), ..Default::default() };
            let model = Model::new(format, store.read(0, long as usize)?);
            return Ok((Self { what: What::Model(Box::new(model)), language: None, asked: Default::default() }, facts));
        }
        // As lines one sees how it is written, which some want to know of a mail.
        let is_mail = long <= super::picture::MOST_BYTES && mail::is_one(&head, name);
        if is_mail && wish.how != Some(How::Lines) {
            let (reader, mut facts) = Self::office(mail::open(store.read(0, long as usize)?, name)?, long);
            facts.other = Some(How::Page);
            return Ok((reader, facts));
        }
        // One with another name may be there to be written in.
        let is_novel = novel::is_one(&head, name) && (kind::is_novel(name) || !kind::is_text(name));
        if is_novel || office::is_one(&head) {
            if long > super::picture::MOST_BYTES {
                return Err(Trouble::TooLarge);
            }
            let bytes = store.read(0, long as usize)?;
            let made = if is_novel && !office::is_one(&head) { novel::open(bytes, name).unwrap_or(Err(Trouble::Damaged)) } else { office::open(bytes, name, wish.sheet) };
            return match made {
                Ok(office) => Ok(Self::office(office, long)),
                // Other containers are nothing for this.
                Err(Trouble::Damaged) if !kind::is_office(name) && !kind::is_novel(name) => Err(Trouble::Unknown),
                Err(why) => Err(why),
            };
        }
        if kind::is_novel(name) {
            return Err(Trouble::Damaged);
        }
        // Some programs give this name to tables that are only text, or a page for a browser.
        if kind::is_book(name) {
            let head = store.read(0, 4096)?;
            name = if head.iter().find(|b| !b.is_ascii_whitespace() && !matches!(b, 0xEF | 0xBB | 0xBF)) == Some(&b'<') { "table.html" } else { "table.csv" };
        }
        let is_site = kind::is_site(name) && long <= site::MOST;
        let mut guess = Coding::guess(&store, name)?;
        // What a page says of its letters is right more often than a guess, unless they say it themselves.
        if is_site && guess.is_some_and(|g| g.0 != Coding::Known(encoding_rs::UTF_8) && g.1 == 0)
            && let Some(told) = super::web::told(&head)
        {
            guess = Some((Coding::Known(told), 0));
        }
        if is_site && wish.how != Some(How::Lines) {
            let (coding, start) = wish.coding.as_deref().and_then(Coding::named).map(|c| (c, guess.filter(|g| g.0 == c).map_or(0, |g| g.1))).or(guess).ok_or(Trouble::Unknown)?;
            let bytes = store.read(0, long as usize)?;
            let about = About { sort: office::Sort::Site, format: if head.starts_with(b"<?xml") { "XHTML" } else { "HTML" }.into(), ..Default::default() };
            let site = Site::new(coding.text(&bytes[start..]), Parts::default(), about);
            let (reader, mut facts) = Self::office(Office::Site(Box::new(site)), long);
            (facts.other, facts.coding) = (Some(How::Page), coding.name().into());
            return Ok((reader, facts));
        }
        let (coding, start) = match wish.coding.as_deref().and_then(Coding::named) {
            Some(coding) => (coding, guess.filter(|g| g.0 == coding).map_or(0, |g| g.1)),
            None => guess.ok_or(Trouble::Unknown)?,
        };
        let other = match () {
            _ if is_told => Some(How::Model),
            _ if kind::is_table(name) => Some(How::Grid),
            _ if kind::is_markdown(name) && long <= PAGE || is_site || is_mail => Some(How::Page),
            _ => None,
        };
        let how = wish.how.filter(|h| *h == How::Lines || Some(*h) == other).or(other).unwrap_or_default();
        let mut facts = Facts { how, other, coding: coding.name().into(), long, ..Default::default() };
        if how == How::Grid {
            facts.ends = Text::new(Store::Bytes(store.read(0, 64 << 10)?), coding, start)?.ends()?.into();
            let table = Table::new(store, coding, start, name)?;
            facts.head = table.head.clone();
            return Ok((Self { what: What::Table(table), language: None, asked: Default::default() }, facts));
        }
        let mut text = Text::new(store, coding, start)?;
        facts.ends = text.ends()?.into();
        let first = text.rows(0, 1)?.pop().unwrap_or_default();
        let ending = kind::ending(name);
        let json = matches!(ending.as_str(), "json" | "jsonl" | "ndjson" | "geojson" | "webmanifest" | "map" | "ipynb" | "gltf") || ending.is_empty() && first.text.starts_with(['{', '[']);
        let xml = first.text.trim_start().starts_with("<?xml") || matches!(ending.as_str(), "xml" | "xsd" | "xsl" | "xslt" | "xaml" | "resx" | "rss" | "atom" | "opml" | "gpx" | "kml" | "plist");
        facts.can_arrange = (json || xml) && long <= arrange::MOST;
        let is_one = !first.last || first.text.len() > LONG;
        if facts.can_arrange && wish.arranged.unwrap_or(is_one) {
            let bytes = coding.text(&text.store.read(start as u64, arrange::MOST as usize)?).into_bytes();
            if let Some(new) = if json { arrange::json(&bytes) } else { arrange::xml(&bytes) } {
                text = Text::new(Store::Bytes(new), Coding::Known(encoding_rs::UTF_8), 0)?;
                facts.arranged = true;
            }
        }
        let language = Language::of(name, &first.text);
        facts.language = language.as_ref().map(|l| l.name().to_owned());
        text.grow(Duration::from_millis(4))?;
        Ok((Self { what: What::Text(text), language, asked: Default::default() }, facts))
    }

    fn office(office: Office, long: u64) -> (Self, Facts) {
        let mut facts = Facts { long, coding: "UTF-8".into(), ..Default::default() };
        let what = match office {
            Office::Page(page, parts, about) => {
                (facts.how, facts.office) = (How::Page, Some(Box::new(about)));
                What::Page(Some(page), parts)
            }
            Office::Site(site) => {
                (facts.how, facts.office) = (How::Page, Some(Box::new(site.about.clone())));
                What::Site(site)
            }
            Office::Book(book) => {
                (facts.how, facts.office, facts.head) = (How::Grid, Some(Box::new(book.about)), book.table.head.clone());
                What::Table(book.table)
            }
        };
        (Self { what, language: None, asked: Default::default() }, facts)
    }

    /// After something went wrong in the middle of it.
    pub fn forget(&mut self) {
        self.language = None;
    }

    pub fn answer(&mut self, want: Want) -> Result<Answer> {
        if let Want::Find { asked, .. } = &want
            && self.asked.0 != *asked
        {
            self.asked = (asked.clone(), fold::asked(asked));
        }
        const HITS: usize = 2000;
        match (&mut self.what, want) {
            (What::Text(text), Want::Rows { from, count }) => text.rows(from, count.min(MOST_ROWS)).map(Answer::Rows),
            (What::Text(text), Want::Colours { from, count }) => match &mut self.language {
                Some(language) => language.rows(from, count.min(MOST_ROWS), |from, count| text.rows(from, count)).map(Answer::Colours),
                None => Ok(Answer::Colours(Vec::new())),
            },
            (What::Text(text), Want::Grow) => {
                text.grow(MOMENT)?;
                Ok(Answer::Known(text.known(), 0))
            }
            (What::Text(text), Want::Find { from, .. }) => {
                let (hits, next) = text.find(&self.asked.1, from, HITS, MOMENT)?;
                let done = text.done && next >= text.known().rows;
                Ok(Answer::Found(hits, next, done))
            }
            (What::Text(text), Want::Fold(row)) => text.fold_end(row).map(Answer::Fold),
            (What::Text(text), Want::Line(line)) => text.row_of(line).map(Answer::Line),
            (What::Text(text), Want::Text { from, to }) => text.between(from, to, COPIED).map(Answer::Text),
            (What::Text(text), Want::Page) => {
                let bytes = text.store.read(0, PAGE as usize)?;
                let whole = text.coding.text(&bytes);
                Ok(Answer::Page(Page::markdown(whole.trim_start_matches('\u{FEFF}'))))
            }
            (What::Table(table), Want::Cells { from, count }) => table.rows(from, count.min(MOST_ROWS)).map(Answer::Cells),
            (What::Table(table), Want::Grow) => {
                table.grow(MOMENT)?;
                Ok(Answer::Known(table.known(), table.columns))
            }
            (What::Table(table), Want::Find { from, .. }) => {
                let (hits, next) = table.find(&self.asked.1, from, HITS, MOMENT)?;
                let known = table.known();
                Ok(Answer::Found(hits, next, known.done && next >= known.rows))
            }
            (What::Table(table), Want::Sort(by)) => table.sort(by).map(|()| Answer::Sorted),
            // Rows, and the columns in them.
            (What::Table(table), Want::Text { from, to }) => {
                let mut out = String::new();
                let mut row = from.0;
                while row <= to.0 && out.len() < COPIED {
                    let some = table.rows(row, (to.0 - row).saturating_add(1).min(500))?;
                    if some.is_empty() {
                        break;
                    }
                    for (_, cells) in some {
                        let own: Vec<String> = cells.into_iter().take(to.1 as usize + 1).skip(from.1 as usize).map(|c| c.replace(['\t', '\n', '\r'], " ")).collect();
                        out += &own.join("\t");
                        if row < to.0 {
                            out += "\r\n";
                        }
                        row += 1;
                    }
                }
                Ok(Answer::Text(out))
            }
            (What::Page(page, _), Want::Page) => page.take().map(Answer::Page).ok_or(Trouble::Unknown),
            (What::Page(_, parts), Want::Part(name)) => parts.read(&name).map(|bytes| Answer::Part(bytes.into_iter().map(char::from).collect())),
            (What::Site(site), Want::Page) => {
                site.look_for_sheets();
                Ok(if site.wanted.is_empty() { Answer::Page(site.page()) } else { Answer::Needs(site.wanted.clone()) })
            }
            (What::Site(site), Want::Given(sheets)) => {
                site.given(&sheets);
                Ok(Answer::Page(site.page()))
            }
            (What::Site(site), Want::Part(name)) => site.parts.read(&name).map(|bytes| Answer::Part(bytes.into_iter().map(char::from).collect())),
            (What::Model(model), Want::Shape) => model.shape().map(Answer::from),
            (What::Model(model), Want::Handed(files)) => {
                model.given(files.into_iter().map(|f| f.and_then(read_handed)).collect());
                model.shape().map(Answer::from)
            }
            (What::Model(model), Want::Edges) => model.edges().map(|bytes| Answer::Edges { long: bytes.len() as u64, bytes }),
            (What::Font(font), Want::Set { text, size, wide }) => font.text(&text, size, wide).map(Answer::Drawn),
            (What::Font(font), Want::Signs { from, count, columns, field }) => font.signs(from, count, columns, field).map(Answer::Drawn),
            _ => Err(Trouble::Unknown),
        }
    }
}

impl From<Step> for Answer {
    fn from(step: Step) -> Self {
        match step {
            Step::Needs(names) => Self::Files(names),
            Step::Shape(shape) => Self::Shape(Box::new(shape)),
        }
    }
}

/// A file that the window has opened for this process.
fn read_handed(handle: u64) -> Option<Vec<u8>> {
    use std::io::Read;
    use std::os::windows::io::FromRawHandle;
    let file = unsafe { std::fs::File::from_raw_handle(handle as _) };
    let mut bytes = Vec::new();
    file.take(BESIDE).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(text: &str, name: &str, wish: &Wish) -> (Reader, Facts) {
        Reader::open(Store::Bytes(text.as_bytes().to_vec()), name, wish).unwrap()
    }

    fn rows(reader: &mut Reader) -> Vec<String> {
        let Answer::Rows(rows) = reader.answer(Want::Rows { from: 0, count: 99 }).unwrap() else { panic!() };
        rows.into_iter().map(|r| r.text).collect()
    }

    #[test]
    fn each_kind_is_looked_at_in_its_way() {
        let usual = Wish::default();
        let how = |text: &str, name: &str| open(text, name, &usual).1.how;
        assert_eq!([how("a", "a.txt"), how("a,b", "a.csv"), how("# a", "a.md"), how("fn a() {}", "a.rs")], [How::Lines, How::Grid, How::Page, How::Lines]);
        let plain = Wish { how: Some(How::Lines), ..usual.clone() };
        let (mut reader, facts) = open("a,b\n1,2", "a.csv", &plain);
        assert_eq!((facts.how, facts.other, rows(&mut reader)), (How::Lines, Some(How::Grid), vec!["a,b".into(), "1,2".into()]));
        assert_eq!(open("a", "a.txt", &Wish { how: Some(How::Grid), ..usual.clone() }).1.how, How::Lines);
        assert_eq!(Reader::open(Store::Bytes(Vec::new()), "a.txt", &usual).err(), Some(Trouble::Empty));
        assert_eq!(Reader::open(Store::Bytes(b"MZ\0\0\0\x01\0\0".to_vec()), "a.txt", &usual).err(), Some(Trouble::Unknown));
        let (mut reader, _) = open("# Hello", "a.md", &usual);
        assert!(matches!(reader.answer(Want::Page).unwrap(), Answer::Page(p) if p.blocks.len() == 1));
    }

    #[test]
    fn one_long_line_of_json_is_arranged_by_itself() {
        let long = format!("[{}1]", "{\"a\":1},".repeat(400));
        let (mut reader, facts) = open(&long, "a.json", &Wish::default());
        assert!(facts.arranged && facts.can_arrange);
        assert_eq!(rows(&mut reader)[..3], ["[", "  {", "    \"a\": 1"]);
        let (mut reader, facts) = open(&long, "a.json", &Wish { arranged: Some(false), ..Default::default() });
        assert!(!facts.arranged && rows(&mut reader).len() == 1);
        let (_, facts) = open("{\n\"a\":1}", "a.json", &Wish::default());
        assert!(!facts.arranged && facts.can_arrange && facts.language.as_deref() == Some("JSON"));
    }

    #[test]
    fn cells_are_copied_as_other_programs_take_them() {
        let (mut reader, _) = open("a,b,c\n1,\"2\n2\",3\n4,5,6\n", "a.csv", &Wish::default());
        assert_eq!(reader.answer(Want::Text { from: (0, 1), to: (1, 2) }).unwrap(), Answer::Text("2 2\t3\r\n5\t6".into()));
        assert!(matches!(reader.answer(Want::Find { asked: "5".into(), from: 0 }).unwrap(), Answer::Found(hits, 2, true) if hits == [(1, 1, 2)]));
        assert!(reader.answer(Want::Fold(0)).is_err());
    }
}
