//! Slides of PowerPoint: PPTX, PPTM and PPSX. They come one below the other, with the text of each in its order.

use super::make::{Cell, Maker, cell};
use super::pack::{Link, Pack, at, color, deep, kid, kids, leads, name, number, parse};
use super::word::is_for_code;
use super::{About, chart};
use crate::viewer::page::{Block, Look, Named, Page, Shown, Side, Sign, What, Words};
use crate::viewer::{Result, Trouble};
use roxmltree::Node;
use std::collections::HashMap;

const DEEPEST: usize = 40;
/// So many points of Office are the size of one letter here.
const LETTER: f32 = 16.0 * 12700.0;

/// Which steps of the text of a place have no sign before them.
type Bare = [bool; 9];

/// The places that a layout has, with their kind and number.
type Places = Vec<(String, String, Bare)>;

struct Reader<'p> {
    pack: &'p mut Pack,
    maker: Maker,
    links: HashMap<String, Link>,
    layouts: HashMap<String, Places>,
    layout: Places,
    /// The names of the slides, for links between them.
    slides: HashMap<String, usize>,
}

/// The steps that a part of a layout or a master says something about.
fn bare(node: Option<Node>, mut before: Bare) -> Bare {
    for n in node.into_iter().flat_map(kids) {
        if let Some(step) = name(n).strip_prefix("lvl").and_then(|n| n.strip_suffix("pPr")).and_then(|n| n.parse::<usize>().ok()).filter(|n| (1..=9).contains(n)) {
            if kid(n, "buNone").is_some() {
                before[step - 1] = true;
            } else if kid(n, "buChar").or_else(|| kid(n, "buAutoNum")).or_else(|| kid(n, "buBlip")).is_some() {
                before[step - 1] = false;
            }
        }
    }
    before
}

/// Its kind and its number, when it stands in a place that the layout has.
fn place(shape: Node) -> Option<(String, String)> {
    let about = kids(shape).find(|n| name(*n).starts_with("nv")).and_then(|n| deep(n, &["nvPr", "ph"]))?;
    Some((at(about, "type").unwrap_or("obj").to_owned(), at(about, "idx").unwrap_or("0").to_owned()))
}

fn is_title(kind: &str) -> bool {
    matches!(kind, "title" | "ctrTitle")
}

pub fn read(pack: &mut Pack, about: &mut About) -> Result<Page> {
    let main = if pack.main().is_empty() { "ppt/presentation.xml".to_owned() } else { pack.main().to_owned() };
    let text = pack.text(&main)?.ok_or(Trouble::Damaged)?;
    let tree = parse(&text)?;
    let links = pack.links(&main)?;
    let all: Vec<String> = kid(tree.root_element(), "sldIdLst").into_iter().flat_map(kids).filter_map(|n| Some(links.get(leads(n, "id")?)?.to.clone())).collect();
    about.slides = all.len() as u32;
    let slides = all.iter().enumerate().map(|(n, part)| (part.clone(), n + 1)).collect();
    let mut reader = Reader { pack, maker: Maker::default(), links: HashMap::new(), layouts: HashMap::new(), layout: Vec::new(), slides };
    for (n, part) in all.iter().enumerate() {
        if reader.maker.is_full() {
            break;
        }
        reader.slide(n as u32 + 1, part);
    }
    Ok(reader.maker.page)
}

/// The words of a drawing that Office lays out by itself, as a list.
pub fn points(pack: &mut Pack, part: &str) -> Vec<Block> {
    let Ok(Some(text)) = pack.text(part) else { return Vec::new() };
    let Ok(tree) = parse(&text) else { return Vec::new() };
    let mut maker = Maker::default();
    for n in tree.descendants().filter(|n| n.is_element() && name(*n) == "pt").take(500) {
        let said: Vec<String> = kid(n, "t").into_iter().flat_map(kids).filter(|n| name(*n) == "p").map(chart::plain).filter(|t| !t.trim().is_empty()).collect();
        if !said.is_empty() {
            let mut words = Words::default();
            words.add(&said.join("\n"), Look::default());
            maker.put(What::Words(words), 1, Some(Sign::Dot), Side::Begin);
        }
    }
    maker.page.blocks
}

impl Reader<'_> {
    fn slide(&mut self, number: u32, part: &str) {
        self.maker.place(&format!("slide-{number}"));
        self.links = self.pack.links(part).unwrap_or_default();
        let text = self.pack.text(part).ok().flatten();
        let tree = text.as_deref().and_then(|t| parse(t).ok());
        let Some(tree) = tree else {
            // One that is damaged does not keep the others from being seen.
            return self.maker.put(What::Slide(number, false, Words::default()), 0, None, Side::Begin);
        };
        let layout = self.links.values().find(|l| l.kind == "slideLayout").map(|l| l.to.clone());
        self.layout = layout.map(|l| self.layout_of(&l)).unwrap_or_default();
        let root = tree.root_element();
        let mut shapes = Vec::new();
        if let Some(tree) = deep(root, &["cSld", "spTree"]) {
            flat(tree, &mut shapes, 0);
        }
        let title = shapes.iter().position(|s| place(*s).is_some_and(|p| is_title(&p.0)) && kid(*s, "txBody").is_some());
        let title = title.map(|n| shapes.remove(n));
        let mut words = Words::default();
        for n in title.and_then(|s| kid(s, "txBody")).into_iter().flat_map(kids).filter(|n| name(*n) == "p") {
            if !words.is_blank() {
                words.add(" ", Look::default());
            }
            let line = self.line(n);
            words.join(&line);
        }
        // Its breaks were made for the width of the slide.
        words.text = words.text.replace('\n', " ");
        self.maker.put(What::Slide(number, at(root, "show") == Some("0"), words.trimmed()), 0, None, Side::Begin);
        for shape in shapes {
            self.shape(shape);
        }
        if let Some(notes) = self.links.values().find(|l| l.kind == "notesSlide").map(|l| l.to.clone()) {
            self.notes(&notes);
        }
    }

    fn notes(&mut self, part: &str) {
        let Ok(Some(text)) = self.pack.text(part) else { return };
        let Ok(tree) = parse(&text) else { return };
        self.links = self.pack.links(part).unwrap_or_default();
        let mut shapes = Vec::new();
        if let Some(tree) = deep(tree.root_element(), &["cSld", "spTree"]) {
            flat(tree, &mut shapes, 0);
        }
        let body = shapes.into_iter().find(|s| place(*s).is_some_and(|p| p.0 == "body")).and_then(|s| kid(s, "txBody"));
        let Some(body) = body.filter(|b| b.descendants().any(|n| n.is_text() && n.text().is_some_and(|t| !t.trim().is_empty()))) else { return };
        self.maker.quoted = 1;
        self.maker.put(What::Named(Named::Notes), 0, None, Side::Begin);
        self.text(body, None);
        self.maker.quoted = 0;
    }

    fn layout_of(&mut self, part: &str) -> Places {
        if let Some(known) = self.layouts.get(part) {
            return known.clone();
        }
        let mut read = || -> Option<Places> {
            let links = self.pack.links(part).ok()?;
            let above = links.values().find(|l| l.kind == "slideMaster").and_then(|l| self.pack.text(&l.to).ok().flatten());
            let above = above.as_deref().and_then(|t| parse(t).ok());
            let usual = bare(above.as_ref().and_then(|t| deep(t.root_element(), &["txStyles", "bodyStyle"])), [false; 9]);
            let text = self.pack.text(part).ok()??;
            let tree = parse(&text).ok()?;
            let shapes = deep(tree.root_element(), &["cSld", "spTree"])?;
            Some(kids(shapes).filter_map(|s| {
                let (kind, number) = place(s)?;
                Some((kind, number, bare(kid(s, "txBody").and_then(|n| kid(n, "lstStyle")), usual)))
            }).collect())
        };
        let made = read().unwrap_or_default();
        self.layouts.insert(part.to_owned(), made.clone());
        made
    }

    fn shape(&mut self, node: Node) {
        match name(node) {
            "sp" => {
                let place = place(node);
                // These are the same on each slide.
                if place.as_ref().is_some_and(|p| matches!(p.0.as_str(), "sldNum" | "dt" | "ftr" | "hdr")) {
                    return;
                }
                if let Some(body) = kid(node, "txBody") {
                    let steps = place.filter(|p| matches!(p.0.as_str(), "body" | "obj" | "subTitle" | "tbl" | "chart" | "pic")).map(|(kind, number)| {
                        let found = self.layout.iter().find(|l| l.1 == number && number != "0").or_else(|| self.layout.iter().find(|l| l.0 == kind));
                        found.map_or([kind == "subTitle"; 9], |l| l.2)
                    });
                    self.text(body, steps);
                }
            }
            "pic" => {
                let about = kids(node).find(|n| name(*n) == "nvPicPr").and_then(|n| kid(n, "cNvPr")).and_then(|n| at(n, "descr")).unwrap_or_default().to_owned();
                let size = deep(node, &["spPr", "xfrm", "ext"]).and_then(|n| Some([number::<f32>(n, "cx")? / LETTER, number::<f32>(n, "cy")? / LETTER])).filter(|s| s.iter().all(|n| *n > 0.0));
                let from = deep(node, &["blipFill", "blip"]).and_then(|n| leads(n, "embed").or(leads(n, "link"))).and_then(|id| self.links.get(id)).map(|l| l.to.clone());
                if let Some(from) = from {
                    self.maker.pictures(vec![Shown { from, about, link: None, size }], 0, Side::Begin);
                }
            }
            "graphicFrame" => {
                let Some(data) = deep(node, &["graphic", "graphicData"]) else { return };
                for n in kids(data) {
                    let part = |id: &str| leads(n, id).and_then(|id| self.links.get(id)).map(|l| l.to.clone());
                    let blocks = match name(n) {
                        "tbl" => {
                            self.table(n);
                            continue;
                        }
                        "chart" => part("id").map(|p| chart::read(self.pack, &p)),
                        "relIds" => part("dm").map(|p| points(self.pack, &p)),
                        _ => None,
                    };
                    for block in blocks.unwrap_or_default() {
                        self.maker.put(block.what, block.deep, block.sign, block.side);
                    }
                }
            }
            _ => {}
        }
    }

    /// `steps` for text in a place of the layout: there each paragraph has a sign, unless it says that it has none.
    fn text(&mut self, body: Node, steps: Option<Bare>) {
        let mut counts = [0u32; 9];
        for n in kids(body).filter(|n| name(*n) == "p") {
            let words = self.line(n).trimmed();
            let about = kid(n, "pPr");
            let step = about.and_then(|n| number::<usize>(n, "lvl")).unwrap_or(0).min(8);
            if words.is_blank() {
                continue;
            }
            let auto = about.and_then(|n| kid(n, "buAutoNum"));
            let sign = match () {
                _ if about.is_some_and(|n| kid(n, "buNone").is_some()) => None,
                _ if auto.is_some() => {
                    let start = auto.and_then(|n| number(n, "startAt")).unwrap_or(1u32);
                    counts[step] = if counts[step] == 0 { start } else { counts[step].saturating_add(1) };
                    Some(Sign::Text(chart::numbered(auto.and_then(|n| at(n, "type")).unwrap_or_default(), counts[step])))
                }
                _ if about.is_some_and(|n| kid(n, "buChar").or_else(|| kid(n, "buBlip")).is_some()) => Some(Sign::Dot),
                _ => steps.filter(|s| !s[step]).map(|_| Sign::Dot),
            };
            let from = if auto.is_some() { step + 1 } else { step };
            counts[from..].iter_mut().for_each(|c| *c = 0);
            let side = match about.and_then(|n| at(n, "algn")) {
                Some("ctr") => Side::Middle,
                Some("r") if about.and_then(|n| at(n, "rtl")) != Some("1") => Side::End,
                _ => Side::Begin,
            };
            let deep = step as u8 + u8::from(sign.is_some());
            self.maker.put(What::Words(words), deep, sign, side);
        }
    }

    fn line(&mut self, node: Node) -> Words {
        let mut words = Words::default();
        for n in kids(node) {
            match name(n) {
                "r" | "fld" => {
                    let about = kid(n, "rPr");
                    let mut look = Look::default();
                    if let Some(about) = about {
                        let on = |name| matches!(at(about, name), Some("1" | "true"));
                        (look.strong, look.leaning) = (on("b"), on("i"));
                        look.under = at(about, "u").is_some_and(|u| u != "none");
                        look.struck = at(about, "strike").is_some_and(|s| s != "noStrike");
                        look.raised = number::<i32>(about, "baseline").unwrap_or(0).signum() as i8;
                        look.color = deep(about, &["solidFill", "srgbClr"]).and_then(|n| color(at(n, "val")?));
                        look.mark = deep(about, &["highlight", "srgbClr"]).and_then(|n| color(at(n, "val")?));
                        look.code = kid(about, "latin").and_then(|n| at(n, "typeface")).is_some_and(is_for_code);
                        if let Some(to) = kid(about, "hlinkClick").and_then(|n| leads(n, "id")).and_then(|id| self.links.get(id)).cloned() {
                            look.link = match self.slides.get(&to.to) {
                                Some(slide) => Some(self.maker.link_within(&format!("slide-{slide}"))),
                                None if to.outside => Some(self.maker.link(&to.to)),
                                None => None,
                            };
                        }
                    }
                    words.add(kid(n, "t").and_then(|n| n.text()).unwrap_or_default().replace('\t', "\u{2003}").replace('\u{B}', "\n").as_str(), look);
                }
                "br" => words.add("\n", Look::default()),
                _ if n.descendants().any(|n| n.is_element() && name(n) == "oMath") => {
                    let text: String = n.descendants().filter(|n| n.is_element() && name(*n) == "t").filter_map(|n| n.text()).collect();
                    words.add(&text, Look { leaning: true, ..Look::default() });
                }
                _ => {}
            }
        }
        words
    }

    fn table(&mut self, node: Node) {
        let head = kid(node, "tblPr").and_then(|n| at(n, "firstRow")).is_some_and(|v| v == "1" || v == "true");
        let mut rows = Vec::new();
        for row in kids(node).filter(|n| name(*n) == "tr") {
            let mut cells = Vec::new();
            for one in kids(row).filter(|n| name(*n) == "tc" && at(*n, "hMerge") != Some("1")) {
                let from = self.maker.page.blocks.len();
                if let Some(body) = kid(one, "txBody") {
                    self.text(body, None);
                }
                let blocks = self.maker.page.blocks.split_off(from.min(self.maker.page.blocks.len()));
                cells.push(Cell { words: cell(blocks, &mut Vec::new()), over: number(one, "gridSpan").unwrap_or(1), joined: at(one, "vMerge") == Some("1") });
            }
            rows.push(cells);
        }
        self.maker.table(rows, head, 0);
    }
}

/// All shapes, also those in groups.
fn flat<'a, 'i>(node: Node<'a, 'i>, out: &mut Vec<Node<'a, 'i>>, depth: usize) {
    if depth > DEEPEST {
        return;
    }
    for n in kids(node) {
        match name(n) {
            "grpSp" => flat(n, out, depth + 1),
            "AlternateContent" => if let Some(n) = kid(n, "Choice").or_else(|| kid(n, "Fallback")) { flat(n, out, depth + 1) },
            "sp" | "pic" | "graphicFrame" => out.push(n),
            _ => {}
        }
    }
}
