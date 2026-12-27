//! Office files: letters, tables and slides, of Microsoft Office and of LibreOffice. They are shown to be read: with their
//! text, headings, lists, tables and pictures, but not with the exact places of these on paper.
//!
//! Nothing in a file is ever run or fetched here: macros, objects of other programs and links stay as they are.

pub mod book;
pub mod chart;
pub mod doc;
pub mod format;
pub mod make;
pub mod number;
pub mod old;
pub mod open;
pub mod pack;
pub mod ppt;
pub mod rtf;
pub mod slides;
pub mod word;

use super::page::Page;
use super::{Result, Trouble, kind};
use book::Book;
use pack::Pack;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Sort {
    #[default]
    Words,
    Tables,
    Slides,
    /// A book to read, which is no file of Office but shown in the same way.
    Novel,
    /// The same for a page of the web, a mail and the letters of a font.
    Site,
    Mail,
    Font,
    /// The tables of a database.
    Base,
}

/// What is known of one, beside its text.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct About {
    pub sort: Sort,
    /// Such as DOCX. It is what is in the file, whatever its name says.
    pub format: String,
    pub title: String,
    pub author: String,
    /// The names of the tables, and which of them is open.
    pub sheets: Vec<String>,
    pub sheet: u32,
    /// So many more are hidden by whoever made it.
    pub hidden: u32,
    pub slides: u32,
    /// The columns go from right to left, when the file says so.
    pub rtl: Option<bool>,
    /// Only of a font.
    pub letters: Option<super::font::Letters>,
}

/// Where the pictures of a page are.
#[derive(Default)]
pub struct Parts {
    pub pack: Option<Pack>,
    /// Those that do not lie in a container.
    pub loose: HashMap<String, Vec<u8>>,
    /// Of a MOBI.
    pub records: Option<super::novel::mobi::Records>,
    /// Of a mail, or of a web page in one file.
    pub mime: Option<super::mail::mime::Mime>,
}

impl Parts {
    pub fn read(&mut self, name: &str) -> Result<Vec<u8>> {
        /// Of a picture.
        const MOST: usize = 64 << 20;
        let bytes = match self.loose.get(name) {
            Some(bytes) => bytes.clone(),
            None if self.mime.is_some() => {
                // Its number, and then the name that somebody may save it with.
                let n = name.strip_prefix(super::web::PART).and_then(|n| n.split('/').next()?.parse().ok());
                self.mime.as_ref().zip(n).and_then(|(m, n): (_, usize)| m.read(n)).ok_or(Trouble::Missing)?
            }
            None if self.records.is_some() => self.records.as_ref().and_then(|r| r.part(name)).ok_or(Trouble::Missing)?,
            None => self.pack.as_mut().ok_or(Trouble::Missing)?.part(name)?.ok_or(Trouble::Missing)?,
        };
        if bytes.len() > MOST { Err(Trouble::TooLarge) } else { Ok(bytes) }
    }
}

pub enum Office {
    Page(Page, Parts, About),
    Book(Box<Book>),
    /// It is put together while it is looked at.
    Site(Box<super::site::Site>),
}

/// What Office shows: the names of its parts say which kind it is.
fn sort_of(pack: &Pack) -> Option<(Sort, &'static str)> {
    let main = pack.main();
    let has = |name: &str| main.eq_ignore_ascii_case(name) || pack.has(name);
    match pack.mime() {
        Some(m) if m.contains("opendocument.text") => return Some((Sort::Words, "ODT")),
        Some(m) if m.contains("opendocument.spreadsheet") => return Some((Sort::Tables, "ODS")),
        Some(m) if m.contains("opendocument.presentation") => return Some((Sort::Slides, "ODP")),
        _ => {}
    }
    match () {
        _ if has("word/document.xml") => Some((Sort::Words, "DOCX")),
        _ if has("ppt/presentation.xml") => Some((Sort::Slides, "PPTX")),
        _ if has("xl/workbook.bin") => Some((Sort::Tables, "XLSB")),
        _ if has("xl/workbook.xml") => Some((Sort::Tables, "XLSX")),
        // Some programs give the parts other names.
        _ if main.starts_with("word/") => Some((Sort::Words, "DOCX")),
        _ if main.starts_with("ppt/") => Some((Sort::Slides, "PPTX")),
        _ if main.starts_with("xl/") => Some((Sort::Tables, "XLSX")),
        _ => None,
    }
}

const OLD: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];

/// By the first eight bytes. What only has such a name is perhaps a text.
pub fn is_one(head: &[u8]) -> bool {
    head.starts_with(&OLD) || head.starts_with(b"{\\rtf") || head.starts_with(b"PK\x03\x04")
}

pub fn open(bytes: Vec<u8>, name: &str, sheet: Option<u32>) -> Result<Office> {
    if bytes.starts_with(&OLD) {
        // Those with a password lie in an old container, whatever they are.
        let locked: Vec<u8> = "EncryptedPackage".encode_utf16().flat_map(u16::to_le_bytes).collect();
        if memchr::memmem::find(&bytes, &locked).is_some() {
            return Err(Trouble::Locked);
        }
        if super::mail::msg::is_one(&bytes, name) {
            return super::mail::msg::read(bytes);
        }
        return old::open(bytes, sheet);
    }
    if bytes.starts_with(b"{\\rtf") {
        let (page, loose) = rtf::read(&bytes);
        return Ok(Office::Page(page.0, Parts { loose, ..Default::default() }, page.1));
    }
    let mut pack = Pack::open(bytes)?;
    if super::novel::is_pack(&pack) {
        return super::novel::of_pack(pack);
    }
    let (sort, format) = sort_of(&pack).ok_or(Trouble::Damaged)?;
    if pack.is_locked()? {
        return Err(Trouble::Locked);
    }
    let mut about = About { sort, format: format.into(), ..Default::default() };
    // With macros or not is all the same here, but people know them by these names.
    let end = kind::ending(name).to_uppercase();
    if end.len() == 4 && format.len() == 4 && end[..2] == format[..2] {
        about.format = end;
    }
    pack.about(&mut about);
    let page = match (sort, format) {
        (Sort::Tables, _) => return Book::new(pack, about, sheet).map(|b| Office::Book(Box::new(b))),
        (Sort::Words, "DOCX") => word::read(&mut pack)?,
        (Sort::Slides, "PPTX") => slides::read(&mut pack, &mut about)?,
        _ => open::read(&mut pack, &mut about)?,
    };
    Ok(Office::Page(page, Parts { pack: Some(pack), ..Default::default() }, about))
}

#[cfg(test)]
mod old_tests;
#[cfg(test)]
pub mod tests;
