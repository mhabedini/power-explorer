//! Letters and slides of LibreOffice and others: ODT and ODP.

use super::make::{Cell, Maker, cell};
use super::number::number as written;
use super::pack::{Pack, at, color, kid, kids, name, number, parse};
use super::word::is_for_code;
use super::{About, Sort};
use crate::i18n;
use crate::viewer::page::{Block, Look, Named, Page, Shown, Side, Sign, What, Words};
use crate::viewer::{Result, Trouble};
use roxmltree::Node;
use std::collections::HashMap;

const DEEPEST: usize = 40;
/// A cell with more is no cell of a table, but a part of the page.
const LONG: usize = 1500;

/// How letters look, for most languages and for those from right to left.
#[derive(Clone, Copy, Debug, Default)]
struct Run {
    strong: [Option<bool>; 2],
    leaning: [Option<bool>; 2],
    size: [Option<Size>; 2],
    struck: Option<bool>,
    under: Option<bool>,
    raised: Option<i8>,
    code: Option<bool>,
    hidden: Option<bool>,
    color: Option<Option<[u8; 3]>>,
    mark: Option<Option<[u8; 3]>>,
}

#[derive(Clone, Copy, Debug)]
enum Size {
    Points(f32),
    /// Of what it would be without this.
    Part(f32),
}

#[derive(Clone, Debug, Default)]
struct Style {
    based: Option<String>,
    run: Run,
    side: Option<Side>,
    list: Option<String>,
    level: Option<u8>,
    /// The slides with it are left out.
    is_hidden: bool,
}

#[derive(Clone, Debug, Default)]
struct Step {
    bullet: bool,
    kind: String,
    before: String,
    after: String,
    start: u32,
    /// So many numbers of the steps above stand before it.
    shown: usize,
}

/// `12pt`, `3.5cm` and the others, in points.
fn points(text: &str) -> Option<f32> {
    let text = text.trim();
    let end = text.find(|c: char| c.is_ascii_alphabetic() || c == '%')?;
    let value: f32 = text[..end].parse().ok()?;
    Some(value * match &text[end..] {
        "pt" => 1.0,
        "cm" => 28.346,
        "mm" => 2.8346,
        "in" | "inch" => 72.0,
        "pc" => 12.0,
        "px" => 0.75,
        _ => return None,
    })
}

impl Run {
    fn with(self, near: Self) -> Self {
        let both = |a: [Option<bool>; 2], b: [Option<bool>; 2]| [b[0].or(a[0]), b[1].or(a[1])];
        let size = |n: usize| match (self.size[n], near.size[n]) {
            (Some(Size::Points(all)), Some(Size::Part(part))) => Some(Size::Points(all * part)),
            (Some(Size::Part(all)), Some(Size::Part(part))) => Some(Size::Part(all * part)),
            (far, near) => near.or(far),
        };
        Self {
            strong: both(self.strong, near.strong),
            leaning: both(self.leaning, near.leaning),
            size: [size(0), size(1)],
            struck: near.struck.or(self.struck),
            under: near.under.or(self.under),
            raised: near.raised.or(self.raised),
            code: near.code.or(self.code),
            hidden: near.hidden.or(self.hidden),
            color: near.color.or(self.color),
            mark: near.mark.or(self.mark),
        }
    }

    fn of(node: Option<Node>) -> Self {
        let mut run = Self::default();
        let Some(n) = node else { return run };
        let size = |text: &str| match text.strip_suffix('%') {
            Some(part) => part.parse().ok().map(|p: f32| Size::Part(p / 100.0)),
            None => points(text).map(Size::Points),
        };
        let strong = |w: &str| w == "bold" || w.parse().is_ok_and(|n: u32| n >= 600);
        run.strong = [at(n, "font-weight").map(strong), at(n, "font-weight-complex").map(strong)];
        run.leaning = [at(n, "font-style").map(|s| s != "normal"), at(n, "font-style-complex").map(|s| s != "normal")];
        run.size = [at(n, "font-size").and_then(size), at(n, "font-size-complex").and_then(size)];
        run.under = at(n, "text-underline-style").map(|u| u != "none");
        run.struck = at(n, "text-line-through-style").map(|u| u != "none");
        run.hidden = at(n, "display").map(|d| d == "none");
        run.color = at(n, "color").map(color);
        run.mark = at(n, "background-color").map(color);
        run.code = at(n, "font-name").or(at(n, "font-family")).map(is_for_code);
        run.raised = at(n, "text-position").map(|p| {
            let first = p.split_whitespace().next().unwrap_or_default();
            match first {
                "super" => 1,
                "sub" => -1,
                p => p.trim_end_matches('%').parse::<f32>().map_or(0, |n| if n > 0.0 { 1 } else if n < 0.0 { -1 } else { 0 }),
            }
        });
        run
    }

    fn look(&self, rtl: bool, usual: f32) -> Look {
        let n = usize::from(rtl);
        let size = match self.size[n] {
            Some(Size::Points(points)) => points / usual * 100.0,
            Some(Size::Part(part)) => part * 100.0,
            None => 100.0,
        };
        Look {
            strong: self.strong[n] == Some(true),
            leaning: self.leaning[n] == Some(true),
            struck: self.struck == Some(true),
            under: self.under == Some(true),
            code: self.code == Some(true),
            raised: self.raised.unwrap_or(0),
            size: if (92.0..=109.0).contains(&size) || usual == 0.0 { 0 } else { size.clamp(60.0, 250.0) as u8 },
            color: self.color.flatten(),
            mark: self.mark.flatten(),
            link: None,
        }
    }
}

struct Reader {
    maker: Maker,
    /// By their family and name.
    styles: HashMap<(String, String), Style>,
    lists: HashMap<String, Vec<Step>>,
    outline: Vec<Step>,
    heads: [u32; 10],
    usual: Run,
    size: f32,
    /// In slides all text is in frames, and its size says little.
    is_slides: bool,
    notes: Vec<(String, Vec<Block>)>,
    /// How far each list came, for those that go on.
    counts: HashMap<String, u32>,
    last: u32,
}

#[derive(Default)]
struct Found<'a, 'i> {
    words: Words,
    pictures: Vec<Shown>,
    boxes: Vec<Node<'a, 'i>>,
}

/// Where a paragraph stands in a list.
#[derive(Clone, Default)]
struct Place {
    deep: u8,
    sign: Option<Sign>,
}

pub fn read(pack: &mut Pack, about: &mut About) -> Result<Page> {
    let content = pack.text("content.xml")?.ok_or(Trouble::Damaged)?;
    let tree = parse(&content)?;
    let styles = pack.text("styles.xml").ok().flatten();
    let is_slides = about.sort == Sort::Slides;
    let mut reader = Reader {
        maker: Maker::default(), styles: HashMap::new(), lists: HashMap::new(), outline: Vec::new(), heads: [0; 10], usual: Run::default(), size: 0.0,
        is_slides, notes: Vec::new(), counts: HashMap::new(), last: 0,
    };
    if let Some(tree) = styles.as_deref().and_then(|t| parse(t).ok()) {
        reader.styles(tree.root_element());
    }
    reader.styles(tree.root_element());
    let usual = reader.usual.with(reader.whole("paragraph", "Standard").run);
    reader.size = if let (false, Some(Size::Points(points))) = (is_slides, usual.size[0]) { points } else { 0.0 };
    let body = kid(tree.root_element(), "body").ok_or(Trouble::Damaged)?;
    if is_slides {
        let slides: Vec<Node> = kid(body, "presentation").into_iter().flat_map(kids).filter(|n| name(*n) == "page").collect();
        about.slides = slides.len() as u32;
        for (n, slide) in slides.into_iter().enumerate() {
            if reader.maker.is_full() {
                break;
            }
            reader.slide(n as u32 + 1, slide);
        }
    } else {
        let text = kid(body, "text").ok_or(Trouble::Damaged)?;
        reader.blocks(text, &Place::default(), 0);
        let notes = std::mem::take(&mut reader.notes);
        reader.maker.notes(notes);
    }
    Ok(reader.maker.page)
}

impl Reader {
    fn styles(&mut self, root: Node) {
        for group in kids(root).filter(|n| matches!(name(*n), "styles" | "automatic-styles")) {
            for n in kids(group) {
                let run = || Run::of(kid(n, "text-properties"));
                let family = at(n, "family").unwrap_or_default().to_owned();
                match name(n) {
                    "default-style" if family == "paragraph" => self.usual = self.usual.with(run()),
                    "style" => {
                        let para = kid(n, "paragraph-properties");
                        let side = para.and_then(|n| at(n, "text-align")).map(|a| match a { "center" => Side::Middle, "end" => Side::End, "right" => Side::Right, "left" => Side::Left, _ => Side::Begin });
                        let style = Style {
                            based: at(n, "parent-style-name").map(str::to_owned),
                            run: run(),
                            side,
                            list: at(n, "list-style-name").map(str::to_owned),
                            level: number(n, "default-outline-level"),
                            is_hidden: kid(n, "drawing-page-properties").and_then(|n| at(n, "visibility")) == Some("hidden"),
                        };
                        self.styles.insert((family, at(n, "name").unwrap_or_default().to_owned()), style);
                    }
                    "list-style" => _ = self.lists.insert(at(n, "name").unwrap_or_default().to_owned(), steps(n)),
                    "outline-style" => self.outline = steps(n),
                    _ => {}
                }
            }
        }
    }

    fn whole(&self, family: &str, id: &str) -> Style {
        let mut chain = Vec::new();
        let mut next = Some(id.to_owned());
        while let Some(style) = next.and_then(|id| self.styles.get(&(family.to_owned(), id))) {
            chain.push(style);
            next = style.based.clone().filter(|_| chain.len() < 20);
        }
        let mut out = Style::default();
        for style in chain.iter().rev() {
            out.run = out.run.with(style.run);
            out.side = style.side.or(out.side);
            out.list = style.list.clone().or(out.list);
            out.level = style.level.or(out.level);
        }
        out.is_hidden = chain.first().is_some_and(|s| s.is_hidden);
        out
    }

    fn blocks(&mut self, node: Node, place: &Place, depth: usize) {
        let mut place = place.clone();
        for n in kids(node) {
            if self.maker.is_full() || depth > DEEPEST {
                return;
            }
            match name(n) {
                "p" | "h" => {
                    self.paragraph(n, &mut place, depth);
                }
                "list" => self.list(n, None, &place, depth),
                "table" => self.table(n, depth),
                "tracked-changes" | "annotation" | "sequence-decls" | "variable-decls" | "user-field-decls" | "forms" | "table-of-content-source" | "alphabetical-index-source" => {}
                "bookmark" | "bookmark-start" => self.maker.place(at(n, "name").unwrap_or_default()),
                // Frames may stand between paragraphs, too.
                "frame" | "g" | "custom-shape" | "rect" | "ellipse" | "line" | "a" => {
                    let mut found = Found::default();
                    self.drawing(n, None, &mut found, depth);
                    self.rest(found, place.deep, Side::Begin, depth);
                }
                _ => self.blocks(n, &place, depth + 1),
            }
        }
    }

    fn list(&mut self, node: Node, above: Option<&str>, place: &Place, depth: usize) {
        if depth > DEEPEST {
            return;
        }
        let style = at(node, "style-name").or(above).map(str::to_owned);
        let level = usize::from(place.deep);
        let step = style.as_ref().and_then(|s| self.lists.get(s)).and_then(|s| s.get(level).or(s.last())).cloned();
        let id = at(node, "id").unwrap_or_default().to_owned();
        let goes_on = at(node, "continue-list").and_then(|id| self.counts.get(id)).copied().or((at(node, "continue-numbering") == Some("true")).then_some(self.last));
        let mut count = goes_on.unwrap_or(0);
        for n in kids(node) {
            if self.maker.is_full() {
                break;
            }
            let mut own = Place { deep: place.deep.saturating_add(1).min(12), sign: None };
            if name(n) == "list-item" {
                count = match number(n, "start-value") {
                    Some(start) => start,
                    None if count == 0 && goes_on.is_none() => step.as_ref().map_or(1, |s| s.start),
                    None => count.saturating_add(1),
                };
                own.sign = Some(match &step {
                    Some(step) if !step.bullet => {
                        let number = written(count, &step.kind);
                        // The numbers of the steps above are in front of it.
                        let above = match &place.sign {
                            Some(Sign::Text(above)) if step.shown > 1 => format!("{}.", above.trim_end_matches(['.', ')'])),
                            Some(Sign::Number(above)) if step.shown > 1 => format!("{above}."),
                            _ => String::new(),
                        };
                        if above.is_empty() && step.before.is_empty() && step.after == "." && step.kind == "decimal" { Sign::Number(count.into()) } else { Sign::Text(format!("{}{above}{number}{}", step.before, step.after)) }
                    }
                    _ => Sign::Dot,
                });
                if step.as_ref().is_some_and(|s| !s.bullet && s.kind == "none") {
                    own.sign = None;
                }
            }
            self.item(n, style.as_deref(), own, depth);
        }
        self.last = count;
        if !id.is_empty() {
            self.counts.insert(id, count);
        }
    }

    /// Only the first of its paragraphs has the sign, but the lists in it know that one.
    fn item(&mut self, node: Node, style: Option<&str>, place: Place, depth: usize) {
        let mut now = place.clone();
        for n in kids(node) {
            match name(n) {
                "p" | "h" => self.paragraph(n, &mut now, depth),
                "list" => self.list(n, style, &place, depth + 1),
                "table" => self.table(n, depth),
                _ => self.blocks(n, &Place { deep: place.deep, sign: None }, depth + 1),
            }
        }
    }

    fn paragraph(&mut self, node: Node, place: &mut Place, depth: usize) {
        let style = self.whole("paragraph", at(node, "style-name").unwrap_or_default());
        let run = self.usual.with(style.run);
        let mut found = Found::default();
        self.inline(node, run, None, &mut found, depth);
        let mut words = std::mem::take(&mut found.words).trimmed();
        let side = style.side.unwrap_or_default();
        if !words.is_blank() {
            if name(node) == "h" && !self.is_slides {
                let level = number(node, "outline-level").or(style.level).unwrap_or(1u8).clamp(1, 10);
                words.looks.iter_mut().for_each(|l| (l.1.size, l.1.strong) = (0, false));
                let mut all = Words::default();
                if at(node, "is-list-header") != Some("true") {
                    let number = self.head_number(usize::from(level) - 1);
                    all.add(&number, Look::default());
                }
                all.join(&words);
                self.maker.put(What::Head(level.min(6), all), 0, None, side);
            } else {
                self.maker.put(What::Words(words), place.deep, place.sign.take(), side);
            }
        }
        self.rest(found, place.deep, side, depth);
    }

    fn rest(&mut self, found: Found, deep: u8, side: Side, depth: usize) {
        self.maker.pictures(found.pictures, deep, side);
        for one in found.boxes {
            self.blocks(one, &Place::default(), depth + 1);
        }
    }

    fn head_number(&mut self, level: usize) -> String {
        let Some(step) = self.outline.get(level).cloned() else { return String::new() };
        self.heads[level] = if self.heads[level] == 0 { step.start } else { self.heads[level].saturating_add(1) };
        self.heads[level + 1..].iter_mut().for_each(|n| *n = 0);
        if step.kind == "none" || step.bullet {
            return String::new();
        }
        let from = (level + 1).saturating_sub(step.shown.max(1));
        let all: Vec<String> = (from..=level).filter_map(|n| Some(written(self.heads[n].max(1), &self.outline.get(n)?.kind)).filter(|s| !s.is_empty())).collect();
        format!("{}{}{} ", step.before, all.join("."), step.after)
    }

    fn inline<'a, 'i>(&mut self, node: Node<'a, 'i>, run: Run, link: Option<u32>, found: &mut Found<'a, 'i>, depth: usize) {
        if depth > DEEPEST {
            return;
        }
        let usual = self.size;
        let look = |text: &str| Look { link, ..run.look(i18n::is_rtl(text), usual) };
        for n in node.children() {
            if n.is_text() {
                if run.hidden != Some(true) {
                    // Breaks and rows of spaces in the file are only there for its looks.
                    let mut text = String::new();
                    for c in n.text().unwrap_or_default().chars() {
                        let c = if matches!(c, '\n' | '\r' | '\t') { ' ' } else { c };
                        if c != ' ' || !text.ends_with(' ') && !(text.is_empty() && (found.words.text.is_empty() || found.words.text.ends_with([' ', '\n']))) {
                            text.push(c);
                        }
                    }
                    found.words.add(&text, look(&text));
                }
                continue;
            }
            if !n.is_element() {
                continue;
            }
            match name(n) {
                "span" => {
                    let own = self.whole("text", at(n, "style-name").unwrap_or_default());
                    self.inline(n, run.with(own.run), link, found, depth + 1);
                }
                "a" => {
                    let to = at(n, "href").unwrap_or_default();
                    // Links to headings have their kind after the name.
                    let to = to.split_once('|').map_or(to, |t| t.0);
                    let link = (!to.is_empty()).then(|| self.maker.link(to)).or(link);
                    self.inline(n, run, link, found, depth + 1);
                }
                "s" => {
                    let count: usize = number(n, "c").unwrap_or(1);
                    found.words.add(&"\u{A0}".repeat(count.min(200)), look(""));
                }
                "tab" => found.words.add("\u{2003}", look("")),
                "line-break" => found.words.add("\n", look("")),
                "bookmark" | "bookmark-start" => self.maker.place(at(n, "name").unwrap_or_default()),
                "note" => {
                    // They get numbers of their own, as those of the file may come from two rows of them.
                    let which = (self.notes.len() + 1).to_string();
                    let link = self.maker.link_within(&format!("fn-{which}"));
                    found.words.add(&which, Look { raised: 1, link: Some(link), ..Look::default() });
                    self.notes.push((which, Vec::new()));
                    let at = self.notes.len() - 1;
                    if let Some(body) = kid(n, "note-body") {
                        let blocks = self.apart(body, depth + 1);
                        self.notes[at].1 = blocks;
                    }
                }
                "annotation" | "annotation-end" | "tracked-changes" | "ruby-text" => {}
                "frame" | "g" | "custom-shape" | "rect" | "ellipse" | "line" => self.drawing(n, link, found, depth + 1),
                _ => self.inline(n, run, link, found, depth + 1),
            }
        }
    }

    fn apart(&mut self, node: Node, depth: usize) -> Vec<Block> {
        let from = self.maker.page.blocks.len();
        self.blocks(node, &Place::default(), depth);
        self.maker.page.blocks.split_off(from.min(self.maker.page.blocks.len()))
    }

    fn drawing<'a, 'i>(&mut self, node: Node<'a, 'i>, link: Option<u32>, found: &mut Found<'a, 'i>, depth: usize) {
        if depth > DEEPEST {
            return;
        }
        match name(node) {
            "g" => kids(node).for_each(|n| self.drawing(n, link, found, depth + 1)),
            "a" => {
                let link = at(node, "href").map(|to| self.maker.link(to)).or(link);
                kids(node).for_each(|n| self.drawing(n, link, found, depth + 1));
            }
            "frame" => {
                let side = |name: &str| at(node, name).and_then(points);
                let letter = if self.size > 0.0 { self.size } else if self.is_slides { 16.0 } else { 12.0 };
                let size = side("width").zip(side("height")).map(|(w, h)| [w / letter, h / letter]).filter(|s| s.iter().all(|n| *n > 0.0));
                let about = kid(node, "desc").or_else(|| kid(node, "title")).and_then(|n| n.text()).unwrap_or_default().to_owned();
                // The same picture may be there in several ways, and the first is the best.
                let image = kids(node).filter(|n| name(*n) == "image").filter_map(|n| at(n, "href")).find(|h| !h.ends_with(".svm") && !h.is_empty());
                if let Some(text) = kid(node, "text-box") {
                    found.boxes.push(text);
                } else if kid(node, "table").is_some() {
                    found.boxes.push(node);
                } else if let Some(from) = image {
                    let from = from.trim_start_matches("./").to_owned();
                    found.pictures.push(Shown { from, about, link, size });
                }
            }
            // Shapes have their paragraphs right in them.
            _ => if kids(node).any(|n| matches!(name(n), "p" | "list")) { found.boxes.push(node) },
        }
    }

    fn table(&mut self, node: Node, depth: usize) {
        fn rows<'a, 'i>(node: Node<'a, 'i>, is_head: bool, out: &mut Vec<(bool, Node<'a, 'i>)>, depth: usize) {
            for n in kids(node).filter(|_| depth < 10) {
                match name(n) {
                    "table-row" => out.push((is_head, n)),
                    "table-header-rows" => rows(n, true, out, depth + 1),
                    "table-rows" | "table-row-group" => rows(n, is_head, out, depth + 1),
                    _ => {}
                }
            }
        }
        let mut all = Vec::new();
        rows(node, false, &mut all, 0);
        let cells = |row: Node<'_, '_>| kids(row).filter(|n| matches!(name(*n), "table-cell" | "covered-table-cell")).count();
        let widest = all.iter().map(|r| cells(r.1)).max().unwrap_or(0);
        let is_long = |row: Node| kids(row).any(|n| n.descendants().filter(|n| n.is_text()).map(|n| n.text().map_or(0, str::len)).sum::<usize>() > LONG || n.descendants().any(|n| n.is_element() && name(n) == "table"));
        if widest <= 1 || all.len() <= 4 && all.iter().any(|r| is_long(r.1)) {
            for one in all.iter().flat_map(|r| kids(r.1)) {
                self.blocks(one, &Place::default(), depth + 1);
            }
            return;
        }
        let head = all.first().is_some_and(|r| r.0);
        let mut pictures = Vec::new();
        let mut out = Vec::new();
        // How many rows each column is still covered by the cell above.
        let mut covered: Vec<u32> = Vec::new();
        for (_, row) in all {
            let mut line: Vec<Cell> = Vec::new();
            let mut wide = 0usize;
            // The cells below a wide one are written too, but only as places.
            let mut skip = 0;
            for one in kids(row).filter(|n| matches!(name(*n), "table-cell" | "covered-table-cell")) {
                let many = number(one, "number-columns-repeated").unwrap_or(1usize).clamp(1, 200);
                for _ in 0..many {
                    if skip > 0 {
                        skip -= 1;
                        continue;
                    }
                    let over = number(one, "number-columns-spanned").unwrap_or(1usize).clamp(1, 200);
                    let joined = name(one) == "covered-table-cell" && covered.get(wide).is_some_and(|n| *n > 0);
                    let words = if joined { Words::default() } else { cell(self.apart(one, depth + 1), &mut pictures) };
                    if covered.len() < wide + over {
                        covered.resize(wide + over, 0);
                    }
                    if joined {
                        covered[wide] -= 1;
                    } else {
                        let rows = number(one, "number-rows-spanned").unwrap_or(1u32).saturating_sub(1);
                        covered[wide..wide + over].fill(rows);
                    }
                    line.push(Cell { words, over, joined });
                    wide += over;
                    skip = over - 1;
                }
            }
            out.push(line);
            if self.maker.is_full() {
                break;
            }
        }
        self.maker.table(out, head, 0);
        self.maker.pictures(pictures, 0, Side::Begin);
    }

    fn slide(&mut self, number: u32, node: Node) {
        self.maker.place(&format!("slide-{number}"));
        // Links between slides use their names.
        if let Some(name) = at(node, "name") {
            self.maker.place(name);
        }
        let is_hidden = self.whole("drawing-page", at(node, "style-name").unwrap_or_default()).is_hidden;
        let mut shapes: Vec<Node> = kids(node).filter(|n| !matches!(name(*n), "notes" | "forms" | "animations" | "par" | "layer-set")).collect();
        let title = shapes.iter().position(|n| at(*n, "class") == Some("title")).map(|n| shapes.remove(n));
        let blocks = title.map(|n| {
            let mut found = Found::default();
            self.drawing(n, None, &mut found, 0);
            found.boxes.into_iter().flat_map(|b| self.apart(b, 1)).collect::<Vec<Block>>()
        }).unwrap_or_default();
        let mut words = cell(blocks, &mut Vec::new());
        words.text = words.text.replace('\n', " ");
        self.maker.put(What::Slide(number, is_hidden, words.trimmed()), 0, None, Side::Begin);
        for shape in shapes {
            let mut found = Found::default();
            self.drawing(shape, None, &mut found, 0);
            self.rest(found, 0, Side::Begin, 0);
        }
        let notes = kid(node, "notes").into_iter().flat_map(kids).find(|n| at(*n, "class") == Some("notes")).and_then(|n| kid(n, "text-box"));
        if let Some(notes) = notes {
            self.maker.quoted = 1;
            let blocks = self.apart(notes, 1);
            if !blocks.is_empty() {
                self.maker.put(What::Named(Named::Notes), 0, None, Side::Begin);
                self.maker.page.blocks.extend(blocks);
            }
            self.maker.quoted = 0;
        }
    }
}

fn steps(node: Node) -> Vec<Step> {
    let mut out: Vec<Step> = Vec::new();
    for n in kids(node) {
        let Some(level) = number::<usize>(n, "level").filter(|n| (1..=10).contains(n)) else { continue };
        if out.len() < level {
            out.resize(level, Step { bullet: true, start: 1, ..Default::default() });
        }
        let kind = match at(n, "num-format") {
            Some("1") => "decimal",
            Some("a") => "lowerLetter",
            Some("A") => "upperLetter",
            Some("i") => "lowerRoman",
            Some("I") => "upperRoman",
            Some(f) if f.starts_with('۱') => "hindiNumbers",
            Some(f) if f.starts_with('أ') || f.starts_with('ا') => "arabicAlpha",
            Some("") | None => "none",
            Some(_) => "decimal",
        };
        out[level - 1] = Step {
            bullet: name(n) == "list-level-style-bullet" || name(n) == "list-level-style-image",
            kind: kind.into(),
            before: at(n, "num-prefix").unwrap_or_default().into(),
            after: at(n, "num-suffix").unwrap_or_default().into(),
            start: number(n, "start-value").unwrap_or(1),
            shown: number(n, "display-levels").unwrap_or(1),
        };
    }
    out
}
