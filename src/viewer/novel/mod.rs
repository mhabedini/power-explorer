//! Books as people read them on phones and readers: EPUB, FB2, MOBI and AZW3. They become a page of our own, with chapters.
//! One with copy protection is only told of, and nothing here looks for a way around that.

pub mod epub;
pub mod fiction;
pub mod mobi;

use super::office::pack::Pack;
use super::office::{About, Office, Parts, Sort};
use super::page::Page;
use super::web::{Sides, Weaver};
use super::{Result, Trouble, kind};

/// So many letters of a book are read. The longest novels have a tenth of it.
pub const MOST: usize = 64 << 20;
/// So many paragraphs.
const PARTS: usize = 200_000;

fn weaver() -> Weaver {
    let mut weaver = Weaver::default();
    weaver.maker.most = PARTS;
    weaver
}

fn about(format: &str) -> About {
    About { sort: Sort::Novel, format: format.into(), ..Default::default() }
}

/// A container with a book in it, and not with something of Office.
pub fn is_pack(pack: &Pack) -> bool {
    pack.mime().is_some_and(|m| m.contains("epub")) || pack.has("META-INF/container.xml") || pack.only(".fb2").is_some()
}

pub fn of_pack(mut pack: Pack) -> Result<Office> {
    if let Some(name) = pack.only(".fb2") {
        let bytes = pack.part(&name)?.ok_or(Trouble::Damaged)?;
        return fiction::read(&bytes);
    }
    epub::read(pack)
}

/// One that is no container. `None` when it is no book.
pub fn open(bytes: Vec<u8>, name: &str) -> Option<Result<Office>> {
    if mobi::is_one(&bytes) {
        return Some(mobi::read(bytes));
    }
    let is_fiction = fiction::is_one(&bytes[..bytes.len().min(4096)]);
    (is_fiction || kind::ending(name) == "fb2").then(|| if is_fiction { fiction::read(&bytes) } else { Err(Trouble::Damaged) })
}

/// By the first letters of a file, before all of it is read.
pub fn is_one(head: &[u8], name: &str) -> bool {
    mobi::is_one(head) || fiction::is_one(head) || kind::ending(name) == "fb2"
}

/// The picture on its front.
pub fn cover(bytes: Vec<u8>, name: &str) -> Result<Vec<u8>> {
    if bytes.starts_with(b"PK\x03\x04") {
        let mut pack = Pack::open(bytes)?;
        if pack.only(".fb2").is_none() {
            return epub::cover(&mut pack);
        }
        return first_picture(of_pack(pack)?);
    }
    first_picture(open(bytes, name).unwrap_or(Err(Trouble::Unknown))?)
}

fn first_picture(book: Office) -> Result<Vec<u8>> {
    use super::page::What;
    let Office::Page(page, mut parts, _) = book else { return Err(Trouble::Unknown) };
    let first = page.blocks.iter().take(12).find_map(|b| if let What::Pictures(all) = &b.what { all.first() } else { None });
    parts.read(&first.ok_or(Trouble::Unknown)?.from)
}

/// A book of plain text, with a line for each paragraph or an empty one between them.
fn plain(weaver: &mut Weaver, text: &str) {
    for line in text.lines() {
        weaver.begin("p", &Sides::styled(""), &mut |_| None);
        weaver.text(line);
        weaver.end("p");
    }
}

fn is_empty(page: &Page) -> bool {
    page.blocks.is_empty()
}

fn done(page: Page, parts: Parts, about: About) -> Result<Office> {
    if is_empty(&page) { Err(Trouble::Damaged) } else { Ok(Office::Page(page, parts, about)) }
}

#[cfg(test)]
pub mod tests;
