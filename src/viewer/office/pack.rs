//! The container of an Office file: a ZIP with parts, most of them XML, that name each other.

use super::About;
use crate::viewer::{Result, Trouble};
use roxmltree::{Document, Node};
use std::collections::HashMap;
use std::io::{Cursor, Read};
use zip::ZipArchive;

/// A small file may grow without end when it is unpacked. No part may become larger than this.
const MOST: u64 = 512 << 20;

pub struct Pack {
    zip: ZipArchive<Cursor<Vec<u8>>>,
    /// By their names in small letters, as programs are not strict with these.
    names: HashMap<String, usize>,
    main: String,
    mime: Option<String>,
}

/// What a part leads to.
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub to: String,
    /// The last word of its kind, such as `image`.
    pub kind: String,
    /// It is not in the file.
    pub outside: bool,
}

pub fn parse(text: &str) -> Result<Document<'_>> {
    Document::parse(text).map_err(|_| Trouble::Damaged)
}

/// The elements in it.
pub fn kids<'a, 'i>(node: Node<'a, 'i>) -> impl Iterator<Item = Node<'a, 'i>> {
    node.children().filter(Node::is_element)
}

pub fn name<'a>(node: Node<'a, '_>) -> &'a str {
    node.tag_name().name()
}

pub fn kid<'a, 'i>(node: Node<'a, 'i>, wanted: &str) -> Option<Node<'a, 'i>> {
    kids(node).find(|n| name(*n) == wanted)
}

/// Along several names.
pub fn deep<'a, 'i>(node: Node<'a, 'i>, way: &[&str]) -> Option<Node<'a, 'i>> {
    way.iter().try_fold(node, |node, wanted| kid(node, wanted))
}

/// The value of an attribute. The spaces of names differ between the versions of the format, so they are not looked at.
pub fn at<'a>(node: Node<'a, '_>, wanted: &str) -> Option<&'a str> {
    node.attributes().filter(|a| a.name() == wanted).min_by_key(|a| a.namespace().is_some_and(is_link)).map(|a| a.value())
}

fn is_link(space: &str) -> bool {
    space.ends_with("/relationships")
}

/// The one that names another part, as some elements have two with the same name.
pub fn leads<'a>(node: Node<'a, '_>, wanted: &str) -> Option<&'a str> {
    node.attributes().find(|a| a.name() == wanted && a.namespace().is_some_and(is_link)).map(|a| a.value())
}

pub fn number<T: std::str::FromStr>(node: Node, wanted: &str) -> Option<T> {
    at(node, wanted)?.trim().parse().ok()
}

/// A switch without a value is on.
pub fn is_on(node: Node) -> bool {
    !matches!(at(node, "val"), Some("0" | "false" | "off" | "none"))
}

/// Six digits, with or without a sign before them.
pub fn color(text: &str) -> Option<[u8; 3]> {
    let text = text.trim_start_matches('#');
    if text.len() != 6 || !text.is_ascii() {
        return None;
    }
    let one = |n: usize| u8::from_str_radix(&text[n..n + 2], 16).ok();
    Some([one(0)?, one(2)?, one(4)?])
}

/// Where something leads that is written in a part: from the folder of that, or from the top.
pub fn resolved(part: &str, to: &str) -> String {
    let mut way: Vec<&str> = if to.starts_with('/') { Vec::new() } else { part.split('/').collect() };
    way.pop();
    for step in to.split(['/', '\\']) {
        match step {
            "" | "." => {}
            ".." => _ = way.pop(),
            step => way.push(step),
        }
    }
    way.join("/")
}

impl Pack {
    pub fn open(bytes: Vec<u8>) -> Result<Self> {
        let zip = ZipArchive::new(Cursor::new(bytes)).map_err(|_| Trouble::Damaged)?;
        let names = (0..zip.len()).filter_map(|n| Some((zip.name_for_index(n)?.ok()?.replace('\\', "/").trim_start_matches('/').to_lowercase(), n))).collect();
        let mut pack = Self { zip, names, main: String::new(), mime: None };
        pack.mime = pack.part("mimetype").ok().flatten().map(|b| String::from_utf8_lossy(&b).trim().to_owned());
        let main = pack.links("").unwrap_or_default().into_values().find(|l| l.kind == "officeDocument");
        pack.main = main.map(|m| m.to).unwrap_or_default();
        if pack.mime.is_none() && pack.has("content.xml") {
            pack.mime = pack.kind_of_manifest();
        }
        Ok(pack)
    }

    /// Some programs leave out the part that says what it is.
    fn kind_of_manifest(&mut self) -> Option<String> {
        let text = self.text("META-INF/manifest.xml").ok()??;
        let from = text.find("application/vnd.oasis.opendocument.")?;
        Some(text[from..].split('"').next()?.to_owned())
    }

    pub fn has(&self, name: &str) -> bool {
        self.names.contains_key(&name.to_lowercase())
    }

    /// All parts whose names end so, in small letters and in their order.
    pub fn names(&self, ending: &str) -> Vec<String> {
        let mut all: Vec<String> = self.names.keys().filter(|n| n.ends_with(ending)).cloned().collect();
        all.sort();
        all
    }

    /// The part with such an ending, when there is nothing else.
    pub fn only(&self, ending: &str) -> Option<String> {
        self.names(ending).pop().filter(|_| self.names.len() == 1)
    }

    pub fn main(&self) -> &str {
        &self.main
    }

    pub fn mime(&self) -> Option<&str> {
        self.mime.as_deref()
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.zip.into_inner().into_inner()
    }

    pub fn part(&mut self, name: &str) -> Result<Option<Vec<u8>>> {
        let Some(&n) = self.names.get(&name.trim_start_matches('/').to_lowercase()) else { return Ok(None) };
        let part = self.zip.by_index(n).map_err(|_| Trouble::Damaged)?;
        let mut bytes = Vec::new();
        let mut part = part.take(MOST + 1);
        // What came before a broken place may still be of use, but not in XML, which is then told as damaged.
        let read = part.read_to_end(&mut bytes);
        match read {
            _ if bytes.len() as u64 > MOST => Err(Trouble::TooLarge),
            Err(_) if bytes.is_empty() => Err(Trouble::Damaged),
            _ => Ok(Some(bytes)),
        }
    }

    /// Only the beginning of it.
    pub fn head(&mut self, name: &str, most: u64) -> Option<Vec<u8>> {
        let part = self.zip.by_index(*self.names.get(&name.trim_start_matches('/').to_lowercase())?).ok()?;
        let mut bytes = Vec::new();
        part.take(most).read_to_end(&mut bytes).ok()?;
        Some(bytes)
    }

    pub fn text(&mut self, name: &str) -> Result<Option<String>> {
        // A few are written with two bytes for each letter, and say so with a mark.
        Ok(self.part(name)?.map(|bytes| encoding_rs::UTF_8.decode(&bytes).0.into_owned()))
    }

    /// What a part leads to, by the names that it has for these.
    pub fn links(&mut self, part: &str) -> Result<HashMap<String, Link>> {
        let (folder, file) = part.rsplit_once('/').map_or(("", part), |(a, b)| (a, b));
        let from = if folder.is_empty() { format!("_rels/{file}.rels") } else { format!("{folder}/_rels/{file}.rels") };
        let Some(text) = self.text(&from)? else { return Ok(HashMap::new()) };
        let Ok(tree) = parse(&text) else { return Ok(HashMap::new()) };
        Ok(kids(tree.root_element()).filter_map(|n| {
            let outside = at(n, "TargetMode") == Some("External");
            let to = at(n, "Target")?;
            let to = if outside { to.to_owned() } else { resolved(part, to) };
            Some((at(n, "Id")?.to_owned(), Link { to, kind: at(n, "Type")?.rsplit('/').next()?.to_owned(), outside }))
        }).collect())
    }

    /// Those of LibreOffice have a password for each part.
    pub fn is_locked(&mut self) -> Result<bool> {
        Ok(self.mime.is_some() && self.text("META-INF/manifest.xml")?.is_some_and(|t| t.contains(":encryption-data")))
    }

    /// Who made it, and what it is called.
    pub fn about(&mut self, about: &mut About) {
        for part in ["docProps/core.xml", "meta.xml"] {
            let Ok(Some(text)) = self.text(part) else { continue };
            let Ok(tree) = parse(&text) else { continue };
            for node in tree.descendants().filter(Node::is_element) {
                let own = || node.text().unwrap_or_default().trim().chars().take(300).collect::<String>();
                match name(node) {
                    "title" if about.title.is_empty() => about.title = own(),
                    "creator" | "initial-creator" if about.author.is_empty() => about.author = own(),
                    _ => {}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_find_each_other() {
        assert_eq!(resolved("word/document.xml", "media/a.png"), "word/media/a.png");
        assert_eq!(resolved("ppt/slides/slide1.xml", "../media/a.png"), "ppt/media/a.png");
        assert_eq!(resolved("ppt/slides/slide1.xml", "/ppt/media/a.png"), "ppt/media/a.png");
        assert_eq!(resolved("", "word/document.xml"), "word/document.xml");
        assert_eq!(resolved("a", "../../../../x"), "x", "nothing lies above the top");
        assert_eq!((color("#FF8000"), color("auto"), color("ffé0")), (Some([255, 128, 0]), None, None));
    }
}
