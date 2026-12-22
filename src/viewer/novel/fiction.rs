//! FB2: one XML file with the text, what is known of the book, and its pictures written as letters.

use super::{about, done, weaver};
use crate::viewer::Result;
use crate::viewer::office::{Office, Parts};
use crate::viewer::page::Shown;
use crate::viewer::web::{Ask, Sides, Token, Tokens, decoded, local, unescaped, value};
use std::collections::HashMap;

pub fn is_one(head: &[u8]) -> bool {
    // Two bytes for each letter are as good.
    let plain: Vec<u8> = head.iter().copied().filter(|b| *b != 0).collect();
    memchr::memmem::find(&plain, b"<FictionBook").is_some()
}

fn from_base64(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut bits, mut count) = (0u32, 0);
    for b in text.bytes() {
        let n = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => continue,
        };
        bits = bits << 6 | u32::from(n);
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
        }
    }
    out
}

fn picture(sides: &str) -> Option<String> {
    Some(value(sides, "href")?.trim_start_matches('#').to_owned()).filter(|p| !p.is_empty())
}

pub fn read(bytes: &[u8]) -> Result<Office> {
    let text = decoded(bytes, encoding_rs::WINDOWS_1251);
    let mut weaver = weaver();
    let mut about = about("FB2");
    let mut loose = HashMap::new();
    let mut chapters: Vec<(String, u8, String)> = Vec::new();
    let mut ways = |ask: Ask| match ask {
        Ask::Link(to) if to.starts_with('#') => Some(format!("#{to}")),
        Ask::Link(to) => ["http://", "https://", "mailto:"].iter().any(|s| to.starts_with(s)).then(|| to.to_owned()),
        Ask::Picture(from) => Some(from.to_owned()),
    };
    // What is open now, from the outside to the inside.
    let mut open: Vec<&str> = Vec::new();
    let (mut sections, mut in_body, mut front, mut left) = (0u8, false, None, super::MOST);
    let (mut title, mut binary, mut author): (Option<String>, Option<String>, Vec<String>) = (None, None, Vec::new());
    for token in Tokens::new(&text) {
        if weaver.is_full() {
            break;
        }
        match token {
            Token::Open(name, sides, closed) => {
                let name = local(name);
                let id = Sides::id(&value(sides, "id").unwrap_or_default());
                let around = open.last().copied().unwrap_or_default();
                if !closed {
                    open.push(name);
                }
                let in_book = open.contains(&"title-info");
                match name {
                    "body" => {
                        in_body = true;
                        sections = 0;
                    }
                    "binary" => binary = value(sides, "id"),
                    "image" if in_book => front = picture(sides).map(|from| Shown { from, about: String::new(), link: None, size: None }).or(front),
                    "author" if in_book => author.clear(),
                    "annotation" if in_book && !closed => weaver.begin("blockquote", &id, &mut ways),
                    _ if !in_body && !open.contains(&"annotation") => {}
                    "section" if !closed => {
                        weaver.flush();
                        if !id.id.is_empty() {
                            weaver.place(&id.id);
                        }
                        sections = sections.saturating_add(1);
                    }
                    "title" if !closed => {
                        let level = format!("h{}", (sections.max(1)).min(6));
                        weaver.flush();
                        weaver.place(&format!("chapter {}", chapters.len()));
                        weaver.begin(&level, &id, &mut ways);
                        title = Some(String::new());
                    }
                    // The lines of a title are one.
                    "p" | "v" if title.is_some() => if title.as_ref().is_some_and(|t| !t.is_empty()) {
                        weaver.line_break();
                        title.iter_mut().for_each(|t| t.push(' '));
                    },
                    "empty-line" => weaver.gap(),
                    "image" => {
                        let one = picture(sides).map(|from| Shown { from, about: value(sides, "alt").or_else(|| value(sides, "title")).unwrap_or_default(), link: None, size: None });
                        if let Some(one) = one {
                            // Between two paragraphs it stands alone.
                            if !matches!(around, "p" | "v" | "td" | "th" | "emphasis" | "strong") {
                                weaver.flush();
                            }
                            weaver.picture(one);
                        }
                    }
                    _ if closed => {}
                    "p" => weaver.begin("p", &id, &mut ways),
                    "v" => weaver.begin("p", &id, &mut ways),
                    "subtitle" => weaver.begin("h5", &Sides { style: "text-align:center".into(), ..id }, &mut ways),
                    "text-author" | "date" => weaver.begin("p", &Sides { style: "text-align:right;font-style:italic".into(), ..id }, &mut ways),
                    "epigraph" | "cite" | "poem" | "annotation" => weaver.begin("blockquote", &id, &mut ways),
                    "stanza" => weaver.gap(),
                    "a" => weaver.begin("a", &Sides { link: value(sides, "href"), ..id }, &mut ways),
                    "table" | "tr" | "th" | "td" | "sup" | "sub" | "code" | "strong" => weaver.begin(name, &Sides { id: id.id, ..Sides::read(sides) }, &mut ways),
                    "emphasis" => weaver.begin("em", &id, &mut ways),
                    "strikethrough" => weaver.begin("s", &id, &mut ways),
                    _ => {}
                }
            }
            Token::Close(name) => {
                let name = local(name);
                match name {
                    "body" => in_body = false,
                    "section" => {
                        weaver.flush();
                        sections = sections.saturating_sub(1);
                    }
                    "title" => if let Some(text) = title.take() {
                        for n in 1..=6 {
                            weaver.end(&format!("h{n}"));
                        }
                        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
                        chapters.push((text.chars().take(300).collect(), sections.saturating_sub(1), format!("#chapter {}", chapters.len())));
                    },
                    "author" if !author.is_empty() && open.contains(&"title-info") && !in_body => {
                        let own = std::mem::take(&mut author).join(" ");
                        if about.author.len() < 200 {
                            about.author = if about.author.is_empty() { own } else { format!("{}, {own}", about.author) };
                        }
                    }
                    "p" | "v" if title.is_some() => {}
                    "p" | "v" | "text-author" | "date" => weaver.end("p"),
                    "subtitle" => weaver.end("h5"),
                    "epigraph" | "cite" | "poem" | "annotation" => weaver.end("blockquote"),
                    "emphasis" => weaver.end("em"),
                    "strikethrough" => weaver.end("s"),
                    "a" | "table" | "tr" | "th" | "td" | "sup" | "sub" | "code" | "strong" => weaver.end(name),
                    "binary" => binary = None,
                    _ => {}
                }
                if let Some(at) = open.iter().rposition(|n| *n == name) {
                    open.truncate(at);
                }
            }
            Token::Text(words) | Token::Raw(words) => {
                if let Some(id) = &binary {
                    if loose.len() < 20_000 {
                        loose.insert(id.clone(), from_base64(words));
                    }
                    continue;
                }
                left = left.saturating_sub(words.len());
                if left == 0 {
                    weaver.maker.cut();
                    break;
                }
                let words = unescaped(words);
                match open.last().copied().unwrap_or_default() {
                    "book-title" if about.title.is_empty() => about.title = words.trim().chars().take(300).collect(),
                    "first-name" | "middle-name" | "last-name" | "nickname" if open.contains(&"title-info") && open.contains(&"author") => author.extend(Some(words.trim().to_owned()).filter(|w| !w.is_empty())),
                    // Between the elements is nothing but room.
                    "section" | "body" | "poem" | "stanza" | "epigraph" | "cite" | "annotation" | "table" | "tr" => {}
                    _ if in_body || open.contains(&"annotation") => {
                        if let Some(title) = &mut title {
                            title.push_str(&words);
                        }
                        weaver.text(&words);
                    }
                    _ => {}
                }
            }
        }
    }
    chapters.retain(|c| !c.0.is_empty());
    let (page, drawn) = weaver.done(chapters, front);
    loose.extend(drawn);
    done(page, Parts { loose, ..Default::default() }, about)
}
