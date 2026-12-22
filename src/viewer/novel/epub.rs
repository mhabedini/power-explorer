//! EPUB: a ZIP with web pages, a list of them in the order in which they are read, and the names of the chapters.

use super::{about, done, weaver};
use crate::viewer::office::pack::{Pack, resolved};
use crate::viewer::office::{Office, Parts};
use crate::viewer::page::Shown;
use crate::viewer::web::{Ask, Sheet, Token, Tokens, decoded, from_address, local, unescaped, value};
use crate::viewer::{Result, Trouble};
use std::collections::HashMap;
use std::rc::Rc;

struct Item {
    part: String,
    media: String,
    does: String,
}

/// What the book says of itself.
#[derive(Default)]
struct Plan {
    title: String,
    authors: Vec<String>,
    items: HashMap<String, Item>,
    /// In the order in which they are read, by their names in the list.
    order: Vec<String>,
    /// The older list of chapters.
    ncx: Option<String>,
    cover: Option<String>,
}

fn text(pack: &mut Pack, part: &str) -> Result<Option<String>> {
    Ok(pack.part(part)?.map(|b| decoded(&b, encoding_rs::WINDOWS_1252)))
}

/// The name of a part that another one speaks of. Some write it as an address, and some as it is.
fn part_of(pack: &Pack, from: &str, link: &str) -> Option<String> {
    let link = link.split(['#', '?']).next()?;
    if link.is_empty() {
        return Some(from.to_owned());
    }
    [resolved(from, &from_address(link)), resolved(from, link)].into_iter().find(|p| pack.has(p))
}

/// Letters may be mixed up so that nobody takes them out. That is no lock on the book.
fn check_lock(pack: &mut Pack) -> Result<()> {
    let Some(text) = text(pack, "META-INF/encryption.xml")? else { return Ok(()) };
    let mut fonts = false;
    for token in Tokens::new(&text) {
        let Token::Open(name, sides, _) = token else { continue };
        match local(name) {
            "EncryptedData" => fonts = false,
            "EncryptionMethod" => fonts = value(sides, "Algorithm").is_some_and(|a| a.contains("idpf.org/2008/embedding") || a.contains("ns.adobe.com/pdf/enc")),
            "CipherReference" if !fonts => {
                let name = value(sides, "URI").unwrap_or_default().to_lowercase();
                if ![".ttf", ".otf", ".woff", ".woff2"].iter().any(|e| name.ends_with(e)) {
                    return Err(Trouble::Protected);
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn plan(pack: &mut Pack) -> Result<Plan> {
    let mut main = None;
    if let Some(text) = text(pack, "META-INF/container.xml")? {
        main = Tokens::new(&text).find_map(|t| match t {
            Token::Open(name, sides, _) if local(name) == "rootfile" => value(sides, "full-path").map(|p| from_address(&p)).filter(|p| pack.has(p)),
            _ => None,
        });
    }
    let main = main.or_else(|| pack.names(".opf").into_iter().next()).ok_or(Trouble::Damaged)?;
    let text = text(pack, &main)?.ok_or(Trouble::Damaged)?;
    let mut plan = Plan::default();
    let (mut now, mut ncx, mut cover) = (String::new(), None, None);
    for token in Tokens::new(&text) {
        match token {
            Token::Open(name, sides, closed) => {
                let get = |wanted| value(sides, wanted);
                match local(name) {
                    "item" => if let (Some(id), Some(part)) = (get("id"), get("href").and_then(|h| part_of(pack, &main, &h))) {
                        plan.items.insert(id, Item { part, media: get("media-type").unwrap_or_default(), does: get("properties").unwrap_or_default() });
                    },
                    "itemref" => plan.order.extend(get("idref")),
                    "spine" => ncx = get("toc"),
                    "meta" if get("name").as_deref() == Some("cover") => cover = get("content"),
                    _ => {}
                }
                now = if closed { String::new() } else { local(name).to_owned() };
            }
            Token::Close(_) => now.clear(),
            Token::Text(words) | Token::Raw(words) => {
                let words: String = unescaped(words).trim().chars().take(300).collect();
                match now.as_str() {
                    _ if words.is_empty() => {}
                    "title" if plan.title.is_empty() => plan.title = words,
                    "creator" if plan.authors.len() < 3 => plan.authors.push(words),
                    _ => {}
                }
            }
        }
    }
    let of = |id: Option<String>| id.and_then(|id| plan.items.get(&id)).map(|i| i.part.clone());
    let with = |test: &dyn Fn(&Item) -> bool| plan.items.values().find(|i| test(i)).map(|i| i.part.clone());
    let is_picture = |part: &String| crate::viewer::is_picture(part);
    plan.ncx = of(ncx).or_else(|| with(&|i| i.media.contains("dtbncx")));
    plan.cover = with(&|i| i.does.split(' ').any(|d| d == "cover-image")).or_else(|| of(cover)).filter(is_picture);
    Ok(plan)
}

/// The chapters, as names, how deep they stand, and where they lead.
fn chapters(pack: &mut Pack, plan: &Plan) -> Vec<(String, u8, String)> {
    let nav = plan.items.values().find(|i| i.does.split(' ').any(|d| d == "nav")).map(|i| i.part.clone());
    for (part, is_nav) in [(nav, true), (plan.ncx.clone(), false)] {
        let Some(part) = part else { continue };
        let Ok(Some(text)) = text(pack, &part) else { continue };
        let all = if is_nav { of_nav(pack, &part, &text) } else { of_ncx(pack, &part, &text) };
        if !all.is_empty() {
            return all;
        }
    }
    Vec::new()
}

fn key(pack: &Pack, from: &str, link: &str) -> Option<String> {
    let id = link.split_once('#').map_or("", |l| l.1);
    Some(format!("{}#{}", part_of(pack, from, link)?.to_lowercase(), from_address(id)))
}

fn tidy(name: &str) -> String {
    unescaped(name).split_whitespace().collect::<Vec<_>>().join(" ").chars().take(300).collect()
}

fn of_nav(pack: &Pack, part: &str, text: &str) -> Vec<(String, u8, String)> {
    let (mut all, mut within, mut deep) = (Vec::new(), false, 0u8);
    let mut now: Option<(String, Option<String>)> = None;
    for token in Tokens::new(text) {
        match token {
            Token::Open("nav", sides, _) => within = value(sides, "type").is_none_or(|t| t.split(' ').any(|t| t == "toc")),
            Token::Close("nav") => within = false,
            _ if !within => {}
            Token::Open("ol", ..) => deep = deep.saturating_add(1),
            Token::Close("ol") => deep = deep.saturating_sub(1),
            Token::Open("a", sides, _) => now = Some((String::new(), value(sides, "href").and_then(|h| key(pack, part, &h)))),
            Token::Text(words) | Token::Raw(words) => if let Some(now) = &mut now { now.0.push_str(words) },
            Token::Close("a") => if let Some((name, Some(to))) = now.take() {
                all.push((tidy(&name), deep.saturating_sub(1), to));
            },
            _ => {}
        }
    }
    all.retain(|a| !a.0.is_empty());
    all
}

fn of_ncx(pack: &Pack, part: &str, text: &str) -> Vec<(String, u8, String)> {
    let (mut all, mut deep, mut within) = (Vec::new(), 0u8, false);
    let mut name = String::new();
    for token in Tokens::new(text) {
        match token {
            Token::Open(n, sides, _) => match local(n) {
                "navPoint" => {
                    deep = deep.saturating_add(1);
                    name.clear();
                }
                "text" => within = deep > 0,
                "content" if deep > 0 => if let Some(to) = value(sides, "src").and_then(|s| key(pack, part, &s)) {
                    all.push((tidy(&name), deep - 1, to));
                },
                _ => {}
            },
            Token::Close(n) => match local(n) {
                "navPoint" => deep = deep.saturating_sub(1),
                "text" => within = false,
                _ => {}
            },
            Token::Text(words) | Token::Raw(words) => if within { name.push_str(words) },
        }
    }
    all.retain(|a| !a.0.is_empty());
    all
}

/// The styles that a page asks for.
fn sheets(pack: &mut Pack, part: &str, text: &str, known: &mut HashMap<String, Rc<Sheet>>) -> Vec<Rc<Sheet>> {
    let mut all = Vec::new();
    let mut own = false;
    for token in Tokens::new(text) {
        match token {
            Token::Open(name, ..) if local(name) == "body" => break,
            Token::Open(name, sides, _) => {
                own = local(name) == "style";
                if local(name) == "link"
                    && let Some(link) = value(sides, "href").filter(|h| h.split('?').next().is_some_and(|h| h.to_ascii_lowercase().ends_with(".css")))
                    && let Some(css) = part_of(pack, part, &link)
                {
                    if !known.contains_key(&css) {
                        let read = pack.head(&css, 4 << 20).map(|b| Sheet::read(&String::from_utf8_lossy(&b))).unwrap_or_default();
                        known.insert(css.clone(), Rc::new(read));
                    }
                    all.extend(known.get(&css).cloned());
                }
            }
            Token::Raw(css) if own => all.push(Rc::new(Sheet::read(css))),
            _ => {}
        }
    }
    all
}

pub fn read(mut pack: Pack) -> Result<Office> {
    check_lock(&mut pack)?;
    let plan = plan(&mut pack)?;
    let mut order: Vec<&Item> = plan.order.iter().filter_map(|id| plan.items.get(id)).collect();
    if order.is_empty() {
        order = plan.items.values().filter(|i| i.media.contains("html")).collect();
        order.sort_by(|a, b| crate::media::library::natural(&a.part, &b.part));
    }
    let chapters = chapters(&mut pack, &plan);
    let mut weaver = weaver();
    let mut known = HashMap::new();
    let (mut left, mut wrong) = (super::MOST, None);
    for item in order {
        weaver.part = item.part.to_lowercase();
        weaver.place("");
        if item.media.starts_with("image/") {
            weaver.picture(Shown { from: item.part.clone(), about: String::new(), link: None, size: None });
            weaver.flush();
            continue;
        }
        // What is broken in one of them does not take the others along.
        let bytes = match pack.head(&item.part, left as u64 + 1) {
            Some(bytes) if bytes.len() <= left => bytes,
            Some(_) => {
                weaver.maker.cut();
                break;
            }
            None => {
                wrong = Some(Trouble::Damaged);
                continue;
            }
        };
        left -= bytes.len();
        let text = decoded(&bytes, encoding_rs::WINDOWS_1252);
        weaver.sheets = sheets(&mut pack, &item.part, &text, &mut known);
        let (own, pack) = (item.part.as_str(), &pack);
        weaver.weave(&text, &mut |ask| match ask {
            Ask::Link(to) => {
                let small = to.trim().to_ascii_lowercase();
                if ["http://", "https://", "mailto:"].iter().any(|s| small.starts_with(s)) {
                    return Some(to.trim().to_owned());
                }
                key(pack, own, to.trim()).map(|k| format!("#{k}"))
            }
            Ask::Picture(from) => part_of(pack, own, from.trim()).filter(|p| crate::viewer::is_picture(p)),
        });
        if weaver.is_full() {
            break;
        }
    }
    let front = plan.cover.map(|from| Shown { from, about: String::new(), link: None, size: None });
    let (page, loose) = weaver.done(chapters, front);
    if page.blocks.is_empty() {
        return Err(wrong.unwrap_or(Trouble::Damaged));
    }
    let mut about = about("EPUB");
    (about.title, about.author) = (plan.title, plan.authors.join(", "));
    done(page, Parts { pack: Some(pack), loose, ..Default::default() }, about)
}

/// Without reading the text, as lists show many of them.
pub fn cover(pack: &mut Pack) -> Result<Vec<u8>> {
    check_lock(pack)?;
    let plan = plan(pack)?;
    let mut found = plan.cover.clone();
    // Those that do not say which one it is have it on their first page.
    for item in plan.order.iter().take(3).filter_map(|id| plan.items.get(id)) {
        if found.is_some() {
            break;
        }
        if item.media.starts_with("image/") {
            found = Some(item.part.clone());
        } else if let Some(bytes) = pack.head(&item.part, 64 << 10) {
            let text = decoded(&bytes, encoding_rs::WINDOWS_1252);
            found = Tokens::new(&text).find_map(|t| match t {
                Token::Open(name, sides, _) if matches!(local(name), "img" | "image") => value(sides, "src").or_else(|| value(sides, "href")).and_then(|f| part_of(pack, &item.part, &f)),
                _ => None,
            }).filter(|p| crate::viewer::is_picture(p));
        }
    }
    pack.part(&found.ok_or(Trouble::Unknown)?)?.ok_or(Trouble::Unknown)
}
