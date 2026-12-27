//! Letters of Word: DOCX and DOCM.

use super::make::{Cell, Maker, cell};
use super::number::number as written;
use super::pack::{Link, Pack, at, color, deep, is_on, kid, kids, leads, name, number, parse};
use super::{chart, slides};
use crate::viewer::page::{Block, Look, Page, Shown, Side, Sign, What, Words};
use crate::viewer::{Result, Trouble};
use roxmltree::Node;
use std::collections::{HashMap, HashSet};

/// Things may lie in one another, but not without end.
const DEEPEST: usize = 40;
/// A cell with more is no cell of a table, but a part of the page.
const LONG: usize = 1500;

/// How letters look. What is not said comes from somewhere else.
#[derive(Clone, Copy, Debug, Default)]
pub struct Run {
    /// For the letters of most languages, and for those from right to left.
    pub strong: [Option<bool>; 2],
    pub leaning: [Option<bool>; 2],
    /// In points.
    pub size: [Option<f32>; 2],
    pub struck: Option<bool>,
    pub under: Option<bool>,
    pub hidden: Option<bool>,
    pub large: Option<bool>,
    pub code: Option<bool>,
    pub raised: Option<i8>,
    pub right: Option<bool>,
    pub color: Option<Option<[u8; 3]>>,
    pub mark: Option<Option<[u8; 3]>>,
}

#[derive(Clone, Debug, Default)]
pub struct Para {
    pub side: Option<Side>,
    /// As a heading, from 0 on. 9 is none.
    pub level: Option<u8>,
    pub list: Option<String>,
    pub step: Option<usize>,
}

#[derive(Clone, Debug, Default)]
struct Style {
    based: Option<String>,
    name: String,
    run: Run,
    para: Para,
}

impl Run {
    /// With what is said nearer to the letters.
    pub fn with(self, near: Self) -> Self {
        let both = |a: [Option<bool>; 2], b: [Option<bool>; 2]| [b[0].or(a[0]), b[1].or(a[1])];
        Self {
            strong: both(self.strong, near.strong),
            leaning: both(self.leaning, near.leaning),
            size: [near.size[0].or(self.size[0]), near.size[1].or(self.size[1])],
            struck: near.struck.or(self.struck),
            under: near.under.or(self.under),
            hidden: near.hidden.or(self.hidden),
            large: near.large.or(self.large),
            code: near.code.or(self.code),
            raised: near.raised.or(self.raised),
            right: near.right.or(self.right),
            color: near.color.or(self.color),
            mark: near.mark.or(self.mark),
        }
    }

    fn of(node: Option<Node>) -> Self {
        let mut run = Self::default();
        for n in node.into_iter().flat_map(kids) {
            let on = Some(is_on(n));
            let val = at(n, "val").unwrap_or_default();
            match name(n) {
                "b" => run.strong[0] = on,
                "bCs" => run.strong[1] = on,
                "i" => run.leaning[0] = on,
                "iCs" => run.leaning[1] = on,
                "sz" => run.size[0] = val.parse().ok().map(|n: f32| n / 2.0),
                "szCs" => run.size[1] = val.parse().ok().map(|n: f32| n / 2.0),
                "strike" | "dstrike" => run.struck = on,
                "u" => run.under = on,
                "vanish" => run.hidden = on,
                "caps" => run.large = on,
                "rtl" => run.right = on,
                "vertAlign" => run.raised = Some(match val { "superscript" => 1, "subscript" => -1, _ => 0 }),
                "color" => run.color = Some(color(val)),
                "highlight" => run.mark = Some(marked(val)),
                "rFonts" => if let Some(font) = at(n, "ascii") { run.code = Some(is_for_code(font)) },
                _ => {}
            }
        }
        run
    }

    pub fn look(&self, usual: f32) -> Look {
        let n = usize::from(self.right == Some(true));
        let size = self.size[n].map_or(100.0, |s| s / usual * 100.0);
        Look {
            strong: self.strong[n] == Some(true),
            leaning: self.leaning[n] == Some(true),
            struck: self.struck == Some(true),
            under: self.under == Some(true),
            code: self.code == Some(true),
            raised: self.raised.unwrap_or(0),
            // Small differences would only look like mistakes.
            size: if (92.0..=109.0).contains(&size) { 0 } else { size.clamp(60.0, 250.0) as u8 },
            color: self.color.flatten(),
            mark: self.mark.flatten(),
            link: None,
        }
    }
}

fn marked(name: &str) -> Option<[u8; 3]> {
    Some(match name {
        "yellow" => [255, 255, 0],
        "green" => [0, 255, 0],
        "cyan" => [0, 255, 255],
        "magenta" => [255, 0, 255],
        "blue" => [0, 0, 255],
        "red" => [255, 0, 0],
        "darkBlue" => [0, 0, 128],
        "darkCyan" => [0, 128, 128],
        "darkGreen" => [0, 128, 0],
        "darkMagenta" => [128, 0, 128],
        "darkRed" => [128, 0, 0],
        "darkYellow" => [128, 128, 0],
        "darkGray" => [128, 128, 128],
        "lightGray" => [192, 192, 192],
        "black" => [0, 0, 0],
        _ => return None,
    })
}

/// All of its letters are as wide as one another.
pub fn is_for_code(font: &str) -> bool {
    let font = font.to_lowercase();
    ["consolas", "courier", "mono", "menlo", "cascadia", "lucida console", "source code"].iter().any(|f| font.contains(f))
}

impl Para {
    fn with(self, near: Self) -> Self {
        Self { side: near.side.or(self.side), level: near.level.or(self.level), list: near.list.or(self.list), step: near.step.or(self.step) }
    }

    fn of(node: Option<Node>) -> Self {
        let mut para = Self::default();
        for n in node.into_iter().flat_map(kids) {
            match name(n) {
                // "Left" means the side where one begins to read, as in Word itself.
                "jc" => para.side = Some(match at(n, "val") { Some("center") => Side::Middle, Some("right" | "end") => Side::End, _ => Side::Begin }),
                "outlineLvl" => para.level = number(n, "val"),
                "numPr" => {
                    para.list = kid(n, "numId").and_then(|n| at(n, "val")).map(str::to_owned);
                    para.step = kid(n, "ilvl").and_then(|n| number(n, "val"));
                }
                _ => {}
            }
        }
        para
    }
}

pub struct Step {
    pub kind: String,
    pub text: String,
    pub start: u32,
    pub style: Option<String>,
}

#[derive(Default)]
pub struct Lists {
    /// Which list each number means, and where it begins anew.
    pub of: HashMap<String, (String, HashMap<usize, u32>)>,
    pub steps: HashMap<String, Vec<Step>>,
    counts: HashMap<String, Vec<Option<u32>>>,
    begun: HashSet<String>,
}

impl Lists {
    fn new(text: Option<String>) -> Self {
        let mut lists = Self::default();
        let Some(text) = text else { return lists };
        let Ok(tree) = parse(&text) else { return lists };
        for n in kids(tree.root_element()) {
            match name(n) {
                "abstractNum" => {
                    let step = |n: Node| {
                        let val = |name| kid(n, name).and_then(|n| at(n, "val")).map(str::to_owned);
                        Step { kind: val("numFmt").unwrap_or_else(|| "decimal".into()), text: val("lvlText").unwrap_or_default(), start: val("start").and_then(|s| s.parse().ok()).unwrap_or(1), style: val("pStyle") }
                    };
                    let steps = kids(n).filter(|n| name(*n) == "lvl").take(9).map(step).collect();
                    lists.steps.insert(at(n, "abstractNumId").unwrap_or_default().into(), steps);
                }
                "num" => {
                    let of = kid(n, "abstractNumId").and_then(|n| at(n, "val")).unwrap_or_default().to_owned();
                    let anew = kids(n).filter(|n| name(*n) == "lvlOverride").filter_map(|n| Some((number(n, "ilvl")?, number(kid(n, "startOverride")?, "val")?))).collect();
                    lists.of.insert(at(n, "numId").unwrap_or_default().into(), (of, anew));
                }
                _ => {}
            }
        }
        lists
    }

    /// The step of a list that belongs to a style.
    fn step_of(&self, list: &str, style: &str) -> Option<usize> {
        self.steps.get(&self.of.get(list)?.0)?.iter().position(|s| s.style.as_deref() == Some(style))
    }

    /// What stands before the next one.
    pub fn next(&mut self, list: &str, step: usize) -> Option<Sign> {
        let (of, anew) = self.of.get(list)?;
        let steps = self.steps.get(of)?;
        let own = steps.get(step)?;
        let counts = self.counts.entry(of.clone()).or_insert_with(|| vec![None; 9]);
        if !anew.is_empty() && self.begun.insert(list.to_owned()) {
            for (step, start) in anew {
                if let Some(count) = counts.get_mut(*step) {
                    *count = start.checked_sub(1);
                }
            }
        }
        let now = counts[step].map_or(own.start, |n| n.saturating_add(1));
        counts[step] = Some(now);
        counts[step + 1..].iter_mut().for_each(|c| *c = None);
        if own.kind == "bullet" {
            return Some(Sign::Dot);
        }
        if own.text == "%1." && own.kind == "decimal" && step == 0 {
            return Some(Sign::Number(now.into()));
        }
        let mut text = own.text.clone();
        for (n, one) in steps.iter().enumerate().take(step + 1) {
            text = text.replace(&format!("%{}", n + 1), &written(counts[n].unwrap_or(one.start), &one.kind));
        }
        Some(Sign::Text(text)).filter(|_| !own.text.trim().is_empty())
    }
}

/// What Word puts in by itself, such as the number of a page. Its name comes first, and then what it was the last time.
#[derive(Default)]
struct Field {
    says: String,
    shows: bool,
    link: Option<u32>,
}

struct Reader<'p> {
    pack: &'p mut Pack,
    maker: Maker,
    links: HashMap<String, Link>,
    styles: HashMap<String, Style>,
    usual: Run,
    /// The style of paragraphs that name none.
    first: String,
    size: f32,
    lists: Lists,
    fields: Vec<Field>,
    /// The notes that were named so far, in their order.
    notes: Vec<(bool, String)>,
}

/// What is found in one paragraph.
#[derive(Default)]
struct Found<'a, 'i> {
    words: Words,
    pictures: Vec<Shown>,
    /// Frames with text in them, and other things that have no place in a line.
    boxes: Vec<Node<'a, 'i>>,
    blocks: Vec<Block>,
}

pub fn read(pack: &mut Pack) -> Result<Page> {
    let main = if pack.main().is_empty() { "word/document.xml".to_owned() } else { pack.main().to_owned() };
    let text = pack.text(&main)?.ok_or(Trouble::Damaged)?;
    let tree = parse(&text)?;
    let links = pack.links(&main)?;
    let mut other = |kind: &str| {
        let part = links.values().find(|l| l.kind == kind && !l.outside).map(|l| l.to.clone());
        part.and_then(|p| pack.text(&p).ok().flatten().map(|t| (p, t)))
    };
    let (styles, lists, foot, end) = (other("styles"), other("numbering"), other("footnotes"), other("endnotes"));
    let mut reader = Reader {
        pack, maker: Maker::default(), links, styles: HashMap::new(), usual: Run::default(), first: String::new(), size: 11.0,
        lists: Lists::new(lists.map(|l| l.1)), fields: Vec::new(), notes: Vec::new(),
    };
    reader.styles(styles.map(|s| s.1));
    let body = kid(tree.root_element(), "body").ok_or(Trouble::Damaged)?;
    reader.blocks(body, 0);
    reader.notes([foot, end]);
    Ok(reader.maker.page)
}

/// Puts one on the page. `level` is that of a heading, from 1 on.
pub fn paragraph(maker: &mut Maker, words: Words, level: Option<u8>, sign: Option<Sign>, deep: u8, side: Side) {
    if words.is_blank() {
        return;
    }
    let Some(level) = level else { return maker.put(What::Words(words), deep, sign, side) };
    let mut all = Words::default();
    match &sign {
        Some(Sign::Number(n)) => all.add(&format!("{n}. "), Look::default()),
        Some(Sign::Text(text)) => all.add(&format!("{text} "), Look::default()),
        _ => {}
    }
    // Headings have the size of their level, and not one of their own.
    let mut bare = words;
    bare.looks.iter_mut().for_each(|l| (l.1.size, l.1.strong) = (0, false));
    all.join(&bare);
    maker.put(What::Head(level.min(6), all), 0, None, side);
}

/// The things in it. Some elements only stand around others.
fn inner<'a, 'i>(node: Node<'a, 'i>, out: &mut Vec<Node<'a, 'i>>, depth: usize) {
    if depth > DEEPEST {
        return;
    }
    for n in kids(node) {
        match name(n) {
            "sdt" => if let Some(n) = kid(n, "sdtContent") { inner(n, out, depth + 1) },
            "ins" | "moveTo" | "smartTag" | "customXml" => inner(n, out, depth + 1),
            // The same twice: for newer programs, and for those that do not know it.
            "AlternateContent" => if let Some(n) = kid(n, "Choice").or_else(|| kid(n, "Fallback")) { inner(n, out, depth + 1) },
            "del" | "moveFrom" => {}
            _ => out.push(n),
        }
    }
}

fn within<'a, 'i>(node: Node<'a, 'i>) -> Vec<Node<'a, 'i>> {
    let mut out = Vec::new();
    inner(node, &mut out, 0);
    out
}

impl Reader<'_> {
    fn styles(&mut self, text: Option<String>) {
        let Some(text) = text else { return };
        let Ok(tree) = parse(&text) else { return };
        let root = tree.root_element();
        self.usual = Run::of(deep(root, &["docDefaults", "rPrDefault", "rPr"]));
        for n in kids(root).filter(|n| name(*n) == "style") {
            let id = at(n, "styleId").unwrap_or_default().to_owned();
            if at(n, "type") == Some("paragraph") && at(n, "default").is_some_and(|d| d != "0" && d != "false") {
                self.first = id.clone();
            }
            let val = |name| kid(n, name).and_then(|n| at(n, "val")).map(str::to_owned);
            self.styles.insert(id, Style { based: val("basedOn"), name: val("name").unwrap_or_default().to_lowercase(), run: Run::of(kid(n, "rPr")), para: Para::of(kid(n, "pPr")) });
        }
        self.size = self.usual.with(self.whole(&self.first).run).size[0].filter(|s| *s >= 4.0).unwrap_or(10.0);
    }

    /// With all that it is based on.
    fn whole(&self, id: &str) -> Style {
        let mut chain = Vec::new();
        let mut next = Some(id);
        while let Some(style) = next.and_then(|id| self.styles.get(id)) {
            chain.push(style);
            next = style.based.as_deref().filter(|_| chain.len() < 20);
        }
        let mut out = Style::default();
        for style in chain.iter().rev() {
            (out.run, out.para) = (out.run.with(style.run), out.para.with(style.para.clone()));
        }
        out.name = chain.first().map(|s| s.name.clone()).unwrap_or_default();
        out
    }

    fn blocks(&mut self, node: Node, depth: usize) {
        for n in within(node) {
            if self.maker.is_full() || depth > DEEPEST {
                return;
            }
            match name(n) {
                "p" => self.paragraph(n, depth),
                "tbl" => self.table(n, depth),
                "bookmarkStart" => self.bookmark(n),
                _ => {}
            }
        }
    }

    /// The same, but by themselves.
    fn apart(&mut self, node: Node, depth: usize) -> Vec<Block> {
        let from = self.maker.page.blocks.len();
        self.blocks(node, depth);
        self.maker.page.blocks.split_off(from.min(self.maker.page.blocks.len()))
    }

    fn bookmark(&mut self, node: Node) {
        // Word marks the place of the pointer with one, too.
        if let Some(name) = at(node, "name").filter(|n| *n != "_GoBack") {
            self.maker.place(name);
        }
    }

    fn paragraph(&mut self, node: Node, depth: usize) {
        let own = kid(node, "pPr");
        let id = own.and_then(|n| kid(n, "pStyle")).and_then(|n| at(n, "val")).unwrap_or(&self.first).to_owned();
        let style = self.whole(&id);
        let para = style.para.clone().with(Para::of(own));
        let run = self.usual.with(style.run);
        let mut found = Found::default();
        self.runs(node, run, None, &mut found, 0);
        let level = match para.level {
            Some(level) if level < 9 => Some(level + 1),
            Some(_) => None,
            None => style.name.strip_prefix("heading ").and_then(|n| n.trim().parse().ok()).or((style.name == "title").then_some(1)),
        };
        let mut sign = None;
        let mut deep = style.name.strip_prefix("toc ").and_then(|n| n.trim().parse::<u8>().ok()).map_or(0, |n| n.saturating_sub(1));
        if let Some(list) = para.list.filter(|l| l != "0") {
            let step = para.step.or_else(|| self.lists.step_of(&list, &id)).unwrap_or(0).min(8);
            // Lines without words have no number in most programs, but Word counts them.
            sign = self.lists.next(&list, step);
            if sign.is_some() {
                deep = step as u8 + 1;
            }
        }
        let side = para.side.unwrap_or_default();
        paragraph(&mut self.maker, found.words.trimmed(), level, sign, deep, side);
        self.maker.pictures(found.pictures, if level.is_some() { 0 } else { deep }, side);
        for block in found.blocks {
            self.maker.put(block.what, block.deep, block.sign, block.side);
        }
        for one in found.boxes {
            self.blocks(one, depth + 1);
        }
    }

    fn runs<'a, 'i>(&mut self, node: Node<'a, 'i>, base: Run, link: Option<u32>, found: &mut Found<'a, 'i>, depth: usize) {
        if depth > DEEPEST {
            return;
        }
        for n in within(node) {
            match name(n) {
                "r" => self.run(n, base, link, found),
                "hyperlink" => {
                    let to = leads(n, "id").and_then(|id| self.links.get(id)).map(|l| l.to.clone());
                    let link = match (to, at(n, "anchor")) {
                        (Some(to), _) => Some(self.maker.link(&to)),
                        (None, Some(name)) => Some(self.maker.link_within(name)),
                        _ => link,
                    };
                    self.runs(n, base, link, found, depth + 1);
                }
                "fldSimple" => {
                    let link = self.link_of(at(n, "instr").unwrap_or_default()).or(link);
                    self.runs(n, base, link, found, depth + 1);
                }
                "bookmarkStart" => self.bookmark(n),
                "oMath" | "oMathPara" => {
                    let text: String = n.descendants().filter(|n| n.is_element() && name(*n) == "t").filter_map(|n| n.text()).collect();
                    found.words.add(&text, Look { leaning: true, ..base.look(self.size) });
                }
                _ => {}
            }
        }
    }

    /// What a field of Word leads to.
    fn link_of(&mut self, says: &str) -> Option<u32> {
        let says = says.trim();
        let rest = says.strip_prefix("HYPERLINK")?;
        let mut parts = rest.split('"');
        let (before, first) = (parts.next()?, parts.next()?);
        if before.contains("\\l") { Some(self.maker.link_within(first)) } else { Some(self.maker.link(first)) }
    }

    fn run<'a, 'i>(&mut self, node: Node<'a, 'i>, base: Run, link: Option<u32>, found: &mut Found<'a, 'i>) {
        let own = kid(node, "rPr");
        let style = own.and_then(|n| kid(n, "rStyle")).and_then(|n| at(n, "val")).map(|id| self.whole(id).run).unwrap_or_default();
        let run = base.with(style).with(Run::of(own));
        let mut look = run.look(self.size);
        for n in within(node) {
            let is_seen = self.fields.iter().all(|f| f.shows) && run.hidden != Some(true);
            look.link = self.fields.iter().rev().find_map(|f| f.link).or(link);
            match name(n) {
                "fldChar" => match at(n, "fldCharType") {
                    Some("begin") => self.fields.push(Field::default()),
                    Some("separate") => {
                        let says = self.fields.last().map(|f| f.says.clone()).unwrap_or_default();
                        let link = self.link_of(&says);
                        if let Some(field) = self.fields.last_mut() {
                            (field.shows, field.link) = (true, link);
                        }
                    }
                    Some("end") => _ = self.fields.pop(),
                    _ => {}
                },
                "instrText" => if let Some(field) = self.fields.last_mut() { field.says += n.text().unwrap_or_default() },
                _ if !is_seen => {}
                "t" => {
                    let text = n.text().unwrap_or_default();
                    if run.large == Some(true) { found.words.add(&text.to_uppercase(), look) } else { found.words.add(text, look) }
                }
                "tab" | "ptab" => found.words.add("\u{2003}", look),
                "br" if matches!(at(n, "type"), Some("page" | "column")) => {}
                "br" | "cr" => found.words.add("\n", look),
                "noBreakHyphen" => found.words.add("\u{2011}", look),
                "sym" => found.words.add(symbol(at(n, "char").unwrap_or_default(), at(n, "font").unwrap_or_default()), look),
                "footnoteReference" | "endnoteReference" => if let Some(id) = at(n, "id") {
                    let note = (name(n) == "endnoteReference", id.to_owned());
                    let which = self.notes.iter().position(|n| *n == note).unwrap_or_else(|| {
                        self.notes.push(note);
                        self.notes.len() - 1
                    }) + 1;
                    let link = self.maker.link_within(&format!("fn-{which}"));
                    found.words.add(&which.to_string(), Look { raised: 1, link: Some(link), ..Look::default() });
                },
                "ruby" => if let Some(n) = kid(n, "rubyBase") { self.runs(n, base, link, found, 1) },
                "drawing" | "pict" | "object" => self.drawing(n, look.link, found, (None, String::new()), 0),
                _ => {}
            }
        }
    }

    /// Pictures, frames with text, and charts. `about` is what is known of it from further out: its size and its name.
    fn drawing<'a, 'i>(&mut self, node: Node<'a, 'i>, link: Option<u32>, found: &mut Found<'a, 'i>, mut about: (Option<[f32; 2]>, String), depth: usize) {
        if depth > DEEPEST {
            return;
        }
        /// Of English Metric Units, which Office counts in.
        const POINT: f32 = 12700.0;
        let mut all = Vec::new();
        inner(node, &mut all, 0);
        for n in all {
            let points = |n: Node| Some([number::<f32>(n, "cx")? / POINT, number::<f32>(n, "cy")? / POINT]);
            match name(n) {
                "extent" => about.0 = points(n),
                "docPr" => about.1 = at(n, "descr").or(at(n, "title")).unwrap_or_default().to_owned(),
                "txbxContent" => found.boxes.push(n),
                "pic" => {
                    let own = deep(n, &["spPr", "xfrm", "ext"]).and_then(points).or(about.0);
                    let id = n.descendants().find(|n| n.is_element() && name(*n) == "blip").and_then(|n| leads(n, "embed").or(leads(n, "link")));
                    self.picture(id, own, about.1.clone(), link, found);
                }
                // As older programs wrote it.
                "shape" => {
                    let style = at(n, "style").unwrap_or_default();
                    let side = |name: &str| style.split(';').find_map(|s| s.trim().strip_prefix(name)?.trim().strip_prefix(':')?.trim().strip_suffix("pt")?.parse::<f32>().ok());
                    let own = side("width").zip(side("height")).map(|(w, h)| [w, h]);
                    self.drawing(n, link, found, (own, at(n, "alt").unwrap_or_default().into()), depth + 1);
                }
                "imagedata" => self.picture(leads(n, "id"), about.0, about.1.clone(), link, found),
                "chart" => if let Some(part) = leads(n, "id").and_then(|id| self.links.get(id)).map(|l| l.to.clone()) {
                    found.blocks.extend(chart::read(self.pack, &part));
                },
                "relIds" => if let Some(part) = leads(n, "dm").and_then(|id| self.links.get(id)).map(|l| l.to.clone()) {
                    found.blocks.extend(slides::points(self.pack, &part));
                },
                _ => self.drawing(n, link, found, about.clone(), depth + 1),
            }
        }
    }

    fn picture(&mut self, id: Option<&str>, size: Option<[f32; 2]>, about: String, link: Option<u32>, found: &mut Found) {
        let Some(to) = id.and_then(|id| self.links.get(id)) else { return };
        let size = size.map(|s| s.map(|n| n / self.size)).filter(|s| s.iter().all(|n| *n > 0.0));
        found.pictures.push(Shown { from: to.to.clone(), about, link, size });
    }

    fn table(&mut self, node: Node, depth: usize) {
        let rows: Vec<Vec<Node>> = within(node).into_iter().filter(|n| name(*n) == "tr").map(|r| within(r).into_iter().filter(|n| name(*n) == "tc").collect()).collect();
        let widest = rows.iter().map(Vec::len).max().unwrap_or(0);
        // Some put a whole page into a table, or a frame around a part of it.
        let is_long = |n: &Node| n.descendants().filter(|n| n.is_text()).map(|n| n.text().map_or(0, str::len)).sum::<usize>() > LONG;
        let has_table = |n: &Node| n.descendants().any(|n| n.is_element() && name(n) == "tbl");
        if widest <= 1 || rows.len() <= 4 && rows.iter().flatten().any(|c| is_long(c) || has_table(c)) {
            for one in rows.iter().flatten() {
                self.blocks(*one, depth + 1);
            }
            return;
        }
        let about = kid(node, "tblPr");
        let look = about.and_then(|n| kid(n, "tblLook"));
        let has_first = look.is_some_and(|n| {
            at(n, "firstRow").map_or_else(|| at(n, "val").and_then(|v| u32::from_str_radix(v, 16).ok()).is_some_and(|v| v & 0x20 != 0), |v| v == "1" || v == "true")
        });
        let style = about.and_then(|n| kid(n, "tblStyle")).and_then(|n| at(n, "val")).map(|id| self.whole(id).name);
        let is_named = kids(node).find(|n| name(*n) == "tr").and_then(|r| deep(r, &["trPr", "tblHeader"])).is_some_and(is_on);
        let head = is_named || has_first && style.is_some_and(|s| s != "table grid" && s != "normal table");
        let mut pictures = Vec::new();
        let mut out = Vec::new();
        for row in rows {
            let mut cells = Vec::new();
            for one in row {
                let about = kid(one, "tcPr");
                let over = about.and_then(|n| kid(n, "gridSpan")).and_then(|n| number(n, "val")).unwrap_or(1);
                let joined = about.and_then(|n| kid(n, "vMerge")).is_some_and(|n| at(n, "val") != Some("restart"));
                let blocks = self.apart(one, depth + 1);
                cells.push(Cell { words: cell(blocks, &mut pictures), over, joined });
            }
            out.push(cells);
            if self.maker.is_full() {
                break;
            }
        }
        self.maker.table(out, head, 0);
        self.maker.pictures(pictures, 0, Side::Begin);
    }

    /// What the notes say, at the end of all. They have pictures and links of their own.
    fn notes(&mut self, parts: [Option<(String, String)>; 2]) {
        self.fields.clear();
        let notes = std::mem::take(&mut self.notes);
        let mut said: HashMap<(bool, String), Vec<Block>> = HashMap::new();
        for (is_end, part) in [false, true].into_iter().zip(parts) {
            let Some((part, text)) = part else { continue };
            let Ok(tree) = parse(&text) else { continue };
            self.links = self.pack.links(&part).unwrap_or_default();
            for n in kids(tree.root_element()) {
                let key = (is_end, at(n, "id").unwrap_or_default().to_owned());
                if notes.contains(&key) {
                    let blocks = self.apart(n, 1);
                    said.insert(key, blocks);
                }
            }
        }
        let all = notes.into_iter().enumerate().filter_map(|(n, key)| Some(((n + 1).to_string(), said.remove(&key)?))).collect();
        self.maker.notes(all);
    }
}

/// Signs of the fonts that have pictures instead of letters.
pub fn symbol(code: &str, font: &str) -> &'static str {
    let code = u32::from_str_radix(code, 16).unwrap_or(0) & 0xFF;
    match (font.to_lowercase().as_str(), code) {
        ("wingdings", 0xFC) => "✓",
        ("wingdings", 0xFB) => "✗",
        ("wingdings", 0xFE) => "☑",
        ("wingdings", 0xFD) => "☒",
        ("wingdings", 0xA8 | 0x6F) => "☐",
        ("wingdings", 0xE0 | 0xE8) => "→",
        ("wingdings", 0xDF) => "←",
        ("wingdings", 0x4A) => "☺",
        ("symbol", 0xAE) => "→",
        ("symbol", 0xB0) => "°",
        ("symbol", 0xB1) => "±",
        ("symbol", 0xB4) => "×",
        ("symbol", 0xA3) => "≤",
        ("symbol", 0xB3) => "≥",
        ("symbol", 0xB9) => "≠",
        ("symbol", 0x61) => "α",
        ("symbol", 0x62) => "β",
        ("symbol", 0x6D) => "μ",
        ("symbol", 0x70) => "π",
        ("symbol", 0x57) => "Ω",
        _ => "•",
    }
}
