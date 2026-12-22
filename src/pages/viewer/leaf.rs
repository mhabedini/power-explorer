//! The parts of a page, as they are drawn: headings, lists, tables, code and pictures.

use super::flow::{Builder, Item};
use super::setting::{Bit, Laid, Place, Way, begins_right, set};
use crate::i18n::{self, tr};
use crate::ui;
use crate::viewer::colour::{Class, Colours};
use crate::viewer::page::{Block, Look, Named, Page, Rows, Side, Sign, What, Words};
use eframe::egui::{Color32, CornerRadius, FontId, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2, pos2, vec2};
use std::ops::Range;

/// What is known of a picture in a page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shot {
    Coming,
    /// Its number, and how large it is.
    Here(usize, Vec2),
    Missing,
    /// It is on the web, and is only fetched when the user wants it.
    Web,
}

pub struct Leaf<'a> {
    pub painter: &'a Painter,
    pub page: &'a Page,
    /// How wide the view is, and how large its letters are.
    pub width: f32,
    pub size: f32,
    /// Books have shorter lines, and no line under their headings.
    pub book: bool,
    pub picture: &'a mut dyn FnMut(&str) -> Shot,
}

const LEAD: f32 = 1.55;

/// The colours of the letters of code.
pub fn color(class: Class) -> Color32 {
    let p = ui::c();
    let of = |dark: [u8; 3], light: [u8; 3]| {
        let [r, g, b] = if p.dark { dark } else { light };
        Color32::from_rgb(r, g, b)
    };
    match class {
        Class::Plain => p.ink,
        Class::Note => of([125, 160, 118], [62, 118, 54]),
        Class::Text => of([222, 158, 128], [163, 58, 28]),
        Class::Number => of([184, 208, 160], [18, 118, 88]),
        Class::Word => of([112, 172, 236], [28, 76, 190]),
        Class::Kind => of([92, 204, 180], [28, 118, 138]),
        Class::Deed => of([224, 216, 158], [122, 88, 28]),
        Class::Name => of([156, 214, 252], [20, 88, 148]),
        Class::Side => of([200, 152, 210], [148, 42, 158]),
        Class::Head => of([112, 172, 236], [28, 76, 190]),
        Class::Added => of([128, 206, 128], [28, 120, 48]),
        Class::Removed => of([240, 134, 128], [178, 38, 38]),
    }
}

/// The colours of a line, as bits of its text.
pub fn colored(chars: usize, colours: &Colours, font: &FontId) -> Vec<Bit> {
    let mut left = chars as u32;
    let mut bits: Vec<Bit> = Vec::with_capacity(colours.len() + 1);
    for (long, class) in colours {
        let long = (*long).min(left);
        if long > 0 {
            bits.push(Bit::new(long, font.clone(), color(*class)));
        }
        left -= long;
    }
    bits.push(Bit::new(left, font.clone(), ui::c().ink));
    bits
}

/// It is read from the right: it begins so, or most of its letters are of that kind.
fn is_right(chars: &[char]) -> bool {
    if begins_right(chars.iter().copied()) {
        return true;
    }
    let mut count = 0i64;
    for c in chars {
        count += if begins_right([*c]) { 1 } else if c.is_alphabetic() { -1 } else { 0 };
    }
    count > 0
}

/// Its letters in the order in which they are read, as they are also in the item of it.
pub fn plain(block: &Block) -> Vec<char> {
    match &block.what {
        What::Words(words) | What::Head(_, words) => words.text.chars().collect(),
        What::Code { text, .. } => text.trim_end_matches('\n').chars().collect(),
        What::Slide(number, hidden, title) => slide(*number, *hidden, title).text.chars().collect(),
        What::Named(name) => named(*name).chars().collect(),
        What::Fields(all) => {
            let mut out = Vec::new();
            for (n, (name, words)) in all.iter().enumerate() {
                if n > 0 {
                    out.push('\n');
                }
                out.extend(named(*name).chars());
                out.push('\t');
                out.extend(value(*name, words).text.chars());
            }
            out
        }
        What::Table(Rows { rows, .. }) => {
            let mut out = Vec::new();
            for (n, row) in rows.iter().enumerate() {
                if n > 0 {
                    out.push('\n');
                }
                for (n, cell) in row.iter().enumerate() {
                    if n > 0 {
                        out.push('\t');
                    }
                    out.extend(cell.text.chars());
                }
            }
            out
        }
        What::Pictures(_) | What::Line => Vec::new(),
    }
}

/// How many letters it has, for how much of a book is read. A picture takes a while too.
pub fn long(block: &Block) -> u64 {
    match &block.what {
        What::Words(words) | What::Head(_, words) => words.text.len() as u64,
        What::Pictures(all) => 200 * all.len() as u64,
        What::Code { text, .. } => text.len() as u64,
        What::Table(table) => table.rows.iter().flatten().map(|w| w.text.len() as u64).sum(),
        _ => 0,
    }
}

/// What stands above a slide.
fn slide(number: u32, hidden: bool, title: &Words) -> Words {
    let mut out = Words::default();
    let muted = Look { size: 80, ..Look::default() };
    if title.is_blank() {
        out.add(&tr(&format!("Slide {number}")), Look::default());
    } else {
        out.add(&format!("{number}\u{2003}"), muted);
        out.join(title);
    }
    if hidden {
        out.add("\u{2003}", muted);
        out.add(&tr("(hidden)"), muted);
    }
    out
}

/// What stands behind a name above a mail. A time is ours to write.
fn value(name: Named, words: &Words) -> Words {
    match name {
        Named::Date => Words { text: i18n::numerals(&words.text), looks: words.looks.clone() },
        _ => words.clone(),
    }
}

fn named(name: Named) -> String {
    tr(match name {
        Named::Notes => "Notes of the speaker",
        Named::Cut => "The rest of this file is too long to be shown.",
        Named::From => "From",
        Named::To => "To",
        Named::Copy => "Copy to",
        Named::Date => "Date",
        Named::Files => "Files",
    })
}

/// Colours of a file are made for white paper. On another ground some of them could not be read.
fn readable(color: [u8; 3], ground: Color32) -> Color32 {
    let bright = |c: Color32| {
        let one = |n: u8| (f32::from(n) / 255.0).powf(2.2);
        0.2126 * one(c.r()) + 0.7152 * one(c.g()) + 0.0722 * one(c.b())
    };
    let [r, g, b] = color;
    let own = Color32::from_rgb(r, g, b);
    let far = |c: Color32| {
        let (a, b) = (bright(c) + 0.05, bright(ground) + 0.05);
        a.max(b) / a.min(b)
    };
    let to = if bright(ground) > 0.25 { Color32::BLACK } else { Color32::WHITE };
    (0..=8).map(|n| ui::mix(own, to, n as f32 / 8.0)).find(|c| far(*c) >= 4.0).unwrap_or(to)
}

/// Black and grey letters have the colour of all others.
fn is_grey([r, g, b]: [u8; 3]) -> bool {
    r.max(g).max(b) - r.min(g).min(b) < 24
}

impl Leaf<'_> {
    fn words(&self, words: &Words, size: f32, strong: bool, quoted: bool) -> (Vec<char>, Vec<Bit>, Vec<(Range<u32>, &str)>) {
        let p = ui::c();
        let chars: Vec<char> = words.text.chars().collect();
        let mut links = Vec::new();
        let mut at = 0;
        let mut bits = Vec::new();
        for (long, look) in &words.looks {
            let long = (*long).min(chars.len() as u32 - at);
            let own = size * if look.size > 0 { f32::from(look.size) / 100.0 } else { 1.0 } * if look.raised != 0 { 0.68 } else { 1.0 };
            let font = if look.code { FontId::monospace(own * 0.92) } else { ui::font(own, strong || look.strong) };
            let mut bit = Bit::new(long, font, if quoted { ui::mix(p.ink, p.muted, 0.6) } else { p.ink });
            (bit.leaning, bit.struck, bit.under, bit.raised) = (look.leaning, look.struck, look.under, look.raised);
            if let Some([r, g, b]) = look.mark.filter(|m| *m != [255; 3]) {
                bit.ground = ui::mix(p.card, Color32::from_rgb(r, g, b), if p.dark { 0.45 } else { 0.8 });
            }
            if let Some(color) = look.color.filter(|c| !is_grey(*c)) {
                bit.color = readable(color, if bit.ground == Color32::TRANSPARENT { p.card } else { bit.ground });
            }
            if look.code {
                bit.ground = ui::mix(p.card, p.ink, 0.1);
            }
            if let Some(to) = look.link.and_then(|l| self.page.links.get(l as usize)) {
                (bit.color, bit.under) = (p.accent, true);
                links.push((at..at + long, to.as_str()));
            }
            bits.push(bit);
            at += long;
        }
        if bits.is_empty() || at < chars.len() as u32 {
            bits.push(Bit::new(chars.len() as u32 - at, ui::font(size, strong), p.ink));
        }
        (chars, bits, links)
    }

    /// A word or a sign that is not part of the text.
    fn sign(&self, text: &str, size: f32, color: Color32) -> Laid {
        let chars: Vec<char> = text.chars().collect();
        set(self.painter, &chars, &[Bit::new(chars.len() as u32, ui::font(size, false), color)], Way { width: f32::INFINITY, wraps: false, lead: LEAD, rtl: false, place: Place::Left })
    }

    pub fn item(&mut self, n: u32) -> Option<Item> {
        let page = self.page;
        let block = page.blocks.get(n as usize)?;
        let before = n.checked_sub(1).and_then(|n| page.blocks.get(n as usize));
        let p = ui::c();
        let size = self.size;
        let mut out = Builder::default();
        // As wide as is good to read, in the middle of the view.
        let edge = 26.0f32.min(self.width * 0.05);
        let column = (self.width - 2.0 * edge).min(size * if self.book { 42.0 } else { 58.0 }).max(80.0);
        let start = ((self.width - column) / 2.0).max(0.0).round();
        let letters = plain(block);
        let rtl = match &block.what {
            What::Code { .. } => false,
            What::Table(Rows { rows, .. }) => rows.iter().take(3).flatten().filter(|c| is_right(&c.text.chars().collect::<Vec<_>>())).count() * 2 > rows.iter().take(3).map(Vec::len).sum(),
            // Words of ours stand on the side of those that they belong to.
            What::Named(_) => self.around(n + 1).unwrap_or_else(|| is_right(&letters)),
            What::Fields(_) => i18n::farsi(),
            What::Slide(_, _, title) if title.is_blank() => self.around(n + 1).unwrap_or_else(|| is_right(&letters)),
            What::Slide(_, _, title) => is_right(&title.text.chars().collect::<Vec<_>>()),
            _ => is_right(&letters),
        };
        let each = size * 1.75;
        let deep = f32::from(block.deep.min(12)) * each + f32::from(block.quoted.min(8)) * size * 1.1;
        let deep = deep.min(column * 0.6);
        let wide = column - deep;
        let left = if rtl { start } else { start + deep };
        let mut top = if n == 0 { size * 1.3 } else { 0.0 };
        let mut below = size * 0.75;
        if let What::Head(level, _) = &block.what
            && n > 0
        {
            top += size * if *level < 3 { 1.1 } else { 0.7 };
        }
        if matches!(block.what, What::Slide(..)) && n > 0 {
            top += size * 2.2;
        }
        if matches!(&block.what, What::Table(t) if t.more) {
            below = 0.0;
        }
        let place = match block.side {
            Side::Begin => Place::Begin,
            Side::Middle => Place::Middle,
            Side::Left => Place::Left,
            Side::Right => Place::Right,
            Side::End => if rtl { Place::Left } else { Place::Right },
        };
        // The points of a list stand closer together.
        if block.sign.is_some() && block.deep > 0 {
            below = size * 0.35;
        }
        // Some room below a list or a quote.
        if before.is_some_and(|b| b.deep > block.deep || b.quoted != block.quoted && block.quoted == 0) {
            top += size * 0.45;
        }
        let begun = top;
        let bottom = match &block.what {
            What::Words(words) | What::Head(_, words) => {
                let level = if let What::Head(level, _) = &block.what { *level } else { 0 };
                let own = size * match level { 1 => 1.85, 2 => 1.5, 3 => 1.25, 4 => 1.1, _ => 1.0 };
                let (chars, bits, links) = self.words(words, own, level > 0, block.quoted > 0);
                let way = Way { width: wide, wraps: true, lead: if level > 0 { 1.35 } else { LEAD }, rtl, place };
                let laid = set(self.painter, &chars, &bits, way);
                let bottom = top + laid.high;
                out.put(pos2(left, top), &chars, laid, &links);
                if matches!(level, 1 | 2) && !self.book {
                    let y = (bottom + size * 0.3).round();
                    out.under(Shape::hline(start..=start + column, y, Stroke::new(1.0, p.line)));
                    y
                } else {
                    bottom
                }
            }
            What::Slide(number, hidden, title) => {
                let own = size * 1.45;
                let (chars, bits, links) = self.words(&slide(*number, *hidden, title), own, true, false);
                let laid = set(self.painter, &chars, &bits, Way { width: wide, wraps: true, lead: 1.35, rtl, place: Place::Begin });
                let bottom = top + laid.high;
                out.put(pos2(left, top), &chars, laid, &links);
                let y = (bottom + size * 0.35).round();
                out.under(Shape::hline(start..=start + column, y, Stroke::new(1.5, ui::mix(p.card, p.accent, 0.6))));
                y
            }
            What::Named(_) => {
                let bits = [Bit::new(letters.len() as u32, ui::font(size * 0.85, true), p.muted)];
                let laid = set(self.painter, &letters, &bits, Way { width: wide, wraps: true, lead: LEAD, rtl, place: Place::Begin });
                let bottom = top + laid.high;
                out.put(pos2(left, top), &letters, laid, &[]);
                bottom
            }
            What::Fields(all) => {
                let names: Vec<(Vec<char>, Laid)> = all.iter().map(|(name, _)| {
                    let chars: Vec<char> = named(*name).chars().collect();
                    let laid = set(self.painter, &chars, &[Bit::new(chars.len() as u32, ui::font(size * 0.92, false), p.muted)], Way { width: f32::INFINITY, wraps: false, lead: LEAD, rtl, place: Place::Left });
                    (chars, laid)
                }).collect();
                // The names are beside each other in a column of their own.
                let beside = names.iter().map(|n| n.1.wide).fold(0.0, f32::max) + size * 1.2;
                let mut y = top;
                for (n, ((name, words), (own, laid))) in all.iter().zip(names).enumerate() {
                    if n > 0 {
                        out.part('\n');
                    }
                    let x = if rtl { left + wide - laid.wide } else { left };
                    let mut high = laid.high;
                    out.put(pos2(x, y), &own, laid, &[]);
                    out.part('\t');
                    let words = value(*name, words);
                    let (chars, bits, links) = self.words(&words, size * 0.96, false, false);
                    // Each is written in its own direction, but all of them begin beside the names.
                    let own = is_right(&chars);
                    let laid = set(self.painter, &chars, &bits, Way { width: (wide - beside).max(size * 4.0), wraps: true, lead: LEAD, rtl: own, place: if rtl { Place::Right } else { Place::Left } });
                    high = high.max(laid.high);
                    out.put(pos2(if rtl { left } else { left + beside }, y), &chars, laid, &links);
                    y += high + size * 0.15;
                }
                y
            }
            What::Code { colours, .. } => {
                let pad = size * 0.8;
                let font = FontId::monospace(size * 0.92);
                let mut y = top + pad;
                let mut from = 0;
                for (n, line) in letters.split(|c| *c == '\n').enumerate() {
                    let bits = colored(line.len(), colours.get(n).unwrap_or(&Vec::new()), &font);
                    let laid = set(self.painter, line, &bits, Way { width: wide - 2.0 * pad, wraps: true, lead: 1.4, rtl: false, place: Place::Left });
                    if from > 0 {
                        out.part('\n');
                    }
                    let high = laid.high;
                    out.put(pos2(left + pad, y), line, laid, &[]);
                    y += high;
                    from += line.len() + 1;
                }
                let field = Rect::from_min_max(pos2(left, top), pos2(left + wide, y + pad));
                out.under(Shape::rect_filled(field, 6.0, ui::mix(p.card, p.ink, 0.06)));
                field.bottom()
            }
            What::Table(table) => self.table(&mut out, table, pos2(left, top), wide, rtl),
            What::Pictures(all) => {
                let (mut x, mut y, mut high) = (0.0f32, top, 0.0f32);
                for one in all {
                    let shot = (self.picture)(&one.from);
                    let link = one.link.and_then(|l| page.links.get(l as usize)).map(String::as_str);
                    // As large as the file wants it, but not wider than the page.
                    let told = one.size.map(|[w, h]| vec2(w, h) * size).filter(|s| s.x >= 1.0 && s.y >= 1.0 && s.is_finite()).map(|s| s * (wide / s.x).min(1.0));
                    let (field, laid) = match shot {
                        Shot::Here(..) if told.is_some() => (told.unwrap_or_default(), None),
                        Shot::Here(_, own) => {
                            let own = own * (size / 15.0);
                            (own * (wide / own.x.max(1.0)).min(1.0), None)
                        }
                        _ => {
                            let about = if one.about.trim().is_empty() { one.from.rsplit('/').next().unwrap_or_default() } else { &one.about };
                            let about: String = about.chars().take(60).collect();
                            let laid = self.sign(&about, size * 0.85, p.muted);
                            let least = vec2((laid.wide + size * 2.8).min(wide), laid.high + size * 0.8);
                            // Nothing moves when it has come.
                            (told.filter(|_| shot == Shot::Coming).unwrap_or(least), Some(laid).filter(|l| told.is_none_or(|t| t.x >= l.wide + size * 2.8 && t.y >= least.y) || shot != Shot::Coming))
                        }
                    };
                    if x > 0.0 && x + field.x > wide {
                        (x, y, high) = (0.0, y + high + 6.0, 0.0);
                    }
                    let middle = if place == Place::Middle && all.len() == 1 { ((wide - field.x) / 2.0).max(0.0) } else { 0.0 };
                    let corner = pos2(if rtl { left + wide - x - field.x - middle } else { left + x + middle }, y);
                    let at = Rect::from_min_size(corner, field);
                    match (shot, laid) {
                        (Shot::Here(which, _), _) => out.picture(at, which, link),
                        (_, Some(laid)) => {
                            out.under(Shape::Rect(eframe::egui::epaint::RectShape::stroke(at, 5.0, Stroke::new(1.0, p.line), StrokeKind::Inside)));
                            let icon = self.painter.layout_no_wrap('\u{E8B9}'.into(), FontId::new(size, ui::glyphs()), p.muted);
                            let place = pos2(corner.x + size * 0.7, at.center().y - icon.size().y / 2.0);
                            out.draw(place, Laid { pieces: vec![(Pos2::ZERO, icon)], ..Default::default() });
                            out.draw(corner + vec2(size * 2.1, size * 0.4), laid);
                            out.link(at, link);
                        }
                        _ => {}
                    }
                    x += field.x + 6.0;
                    high = high.max(field.y);
                }
                y + high
            }
            What::Line => {
                let y = (top + size * 0.6).round();
                out.under(Shape::hline(start..=start + column, y, Stroke::new(1.5, p.line)));
                y + size * 0.6
            }
        };
        if let Some(sign) = &block.sign {
            self.point(&mut out, sign, if rtl { left + wide } else { left }, top, rtl);
        }
        let high = (bottom + below).ceil();
        // The bars of quotes go through to the next part of the same one.
        let goes_on = |n: Option<&Block>, q: u8| n.is_some_and(|b| b.quoted > q);
        let after = page.blocks.get(n as usize + 1);
        for q in 0..block.quoted.min(8) {
            let x = start + size * 0.2 + f32::from(q) * size * 1.1;
            let x = if rtl { 2.0 * start + column - x } else { x };
            let from = if goes_on(before, q) { 0.0 } else { begun };
            let to = if goes_on(after, q) { high } else { bottom };
            out.under(Shape::rect_filled(Rect::from_min_max(pos2(x - 1.5, from), pos2(x + 1.5, to)), 0.0, ui::mix(p.card, p.accent, 0.55)));
        }
        Some(out.done(vec2(self.width, high)))
    }

    /// Whether the next words from here on go from right to left. Nothing when there are none on the same slide.
    fn around(&self, from: u32) -> Option<bool> {
        let next = self.page.blocks.iter().skip(from as usize).take(40).take_while(|b| !matches!(b.what, What::Slide(..)));
        next.filter_map(|b| match &b.what { What::Words(w) | What::Head(_, w) if !w.is_blank() => Some(is_right(&w.text.chars().collect::<Vec<_>>())), _ => None }).next()
    }

    /// What stands before a part of a list, on its side of the text.
    fn point(&self, out: &mut Builder, sign: &Sign, x: f32, top: f32, rtl: bool) {
        let p = ui::c();
        let size = self.size;
        let away = |by: f32| if rtl { x + by } else { x - by };
        let middle = top + size * LEAD / 2.0;
        match sign {
            Sign::Dot => out.under(Shape::circle_filled(pos2(away(size * 0.8), middle), size * 0.17, p.muted)),
            Sign::Task(done) => {
                let field = Rect::from_center_size(pos2(away(size * 0.85), middle), Vec2::splat(size * 0.95));
                if *done {
                    out.under(Shape::rect_filled(field, 3.0, p.accent));
                    let at = |x: f32, y: f32| field.min + vec2(x, y) * field.size();
                    out.under(Shape::line(vec![at(0.22, 0.52), at(0.42, 0.72), at(0.78, 0.3)], Stroke::new(1.6, p.on_accent)));
                } else {
                    out.under(Shape::Rect(eframe::egui::epaint::RectShape::stroke(field, 3.0, Stroke::new(1.2, p.muted), StrokeKind::Inside)));
                }
            }
            Sign::Number(_) | Sign::Note(_) | Sign::Text(_) => {
                let text = match sign {
                    Sign::Number(n) if rtl => format!("{}.", n.to_string().chars().map(|c| c.to_digit(10).and_then(|d| char::from_u32('۰' as u32 + d)).unwrap_or(c)).collect::<String>()),
                    Sign::Number(n) => format!("{n}."),
                    Sign::Note(name) => format!("[{}]", name.chars().take(6).collect::<String>()),
                    Sign::Text(text) => text.chars().take(14).collect(),
                    _ => String::new(),
                };
                let chars: Vec<char> = text.chars().collect();
                let laid = set(self.painter, &chars, &[Bit::new(chars.len() as u32, ui::font(size, false), p.muted)], Way { width: f32::INFINITY, wraps: false, lead: LEAD, rtl, place: Place::Left });
                let gap = size * 0.45;
                let left = if rtl { x + gap } else { x - gap - laid.wide };
                out.draw(pos2(left, top), laid);
            }
        }
    }

    /// Returns its lower edge.
    fn table(&self, out: &mut Builder, table: &Rows, corner: Pos2, wide: f32, rtl: bool) -> f32 {
        let Rows { sides, rows, head, joined, shares, .. } = table;
        let is_joined = |row: usize, column: usize, above: bool| joined.binary_search(&(row as u32, column as u32, above)).is_ok();
        let p = ui::c();
        let size = self.size * 0.95;
        let (padx, pady) = (size * 0.75, size * 0.38);
        let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
        if columns == 0 {
            return corner.y;
        }
        // First as wide as they like to be, and then the widest give way.
        let mut widths = vec![size * 1.5; columns];
        if shares.len() == columns {
            // Its parts are all as wide as one another.
            let whole = shares.iter().sum::<f32>().max(0.01);
            let room = (wide - columns as f32 * 2.0 * padx).max(columns as f32 * size * 2.0);
            widths = shares.iter().map(|s| (s / whole * room).floor().max(size)).collect();
        }
        for (n, row) in rows.iter().enumerate().take(if shares.len() == columns { 0 } else { 300 }) {
            for (c, (width, cell)) in widths.iter_mut().zip(row).enumerate() {
                // What goes over several columns does not make the first of them wide.
                if is_joined(n, c + 1, false) {
                    continue;
                }
                let (chars, bits, _) = self.words(cell, size, *head && n == 0, false);
                let laid = set(self.painter, &chars, &bits, Way { width: f32::INFINITY, wraps: false, lead: LEAD, rtl: is_right(&chars), place: Place::Left });
                *width = width.max(laid.wide.ceil() + 1.0);
            }
        }
        let room = (wide - columns as f32 * 2.0 * padx).max(columns as f32 * size * 2.0);
        let (mut low, mut high) = (0.0f32, widths.iter().copied().fold(0.0, f32::max));
        if widths.iter().sum::<f32>() > room {
            for _ in 0..24 {
                let middle = (low + high) / 2.0;
                if widths.iter().map(|w| w.min(middle)).sum::<f32>() > room { high = middle } else { low = middle }
            }
            widths.iter_mut().for_each(|w| *w = w.min(low).floor().max(size));
        }
        let whole: f32 = widths.iter().sum::<f32>() + columns as f32 * 2.0 * padx;
        let left = if rtl { corner.x + (wide - whole).max(0.0) } else { corner.x };
        let line = Stroke::new(1.0, p.line);
        let mut y = corner.y;
        let edge = |c: usize| {
            let x = widths[..c].iter().sum::<f32>() + c as f32 * 2.0 * padx;
            if rtl { left + whole - x } else { left + x }
        };
        for (n, row) in rows.iter().enumerate() {
            let is_head = *head && n == 0;
            let mut high = size * LEAD;
            let mut x = 0.0;
            if n > 0 {
                out.part('\n');
            }
            for (c, cell) in row.iter().enumerate() {
                if c > 0 {
                    out.part('\t');
                }
                let over = 1 + (c + 1..columns).take_while(|c| is_joined(n, *c, false)).count();
                let room = widths[c..c + over].iter().sum::<f32>() + (over - 1) as f32 * 2.0 * padx;
                let (chars, bits, links) = self.words(cell, size, is_head, false);
                let own = is_right(&chars);
                let place = match sides.get(c).copied().unwrap_or_default() {
                    Side::Middle => Place::Middle,
                    Side::Left => Place::Left,
                    Side::Right => Place::Right,
                    Side::End => if rtl { Place::Left } else { Place::Right },
                    Side::Begin => if rtl { Place::Right } else { Place::Left },
                };
                let laid = set(self.painter, &chars, &bits, Way { width: room, wraps: true, lead: LEAD, rtl: own, place });
                high = high.max(laid.high);
                let from = if rtl { left + whole - x - room - padx } else { left + x + padx };
                out.put(pos2(from, y + pady), &chars, laid, &links);
                x += widths[c] + 2.0 * padx;
            }
            let bottom = (y + high + 2.0 * pady).round();
            if is_head {
                let round = CornerRadius { nw: 5, ne: 5, sw: 0, se: 0 };
                out.under(Shape::rect_filled(Rect::from_min_max(pos2(left, y), pos2(left + whole, bottom)), round, ui::mix(p.card, p.ink, 0.06)));
            }
            for c in 0..columns {
                if n > 0 && !is_joined(n, c, true) {
                    let (a, b) = (edge(c), edge(c + 1));
                    out.under(Shape::hline(a.min(b)..=a.max(b), y, line));
                }
                if c > 0 && !is_joined(n, c, false) {
                    out.under(Shape::vline(edge(c), y..=bottom, line));
                }
            }
            y = bottom;
        }
        out.under(Shape::Rect(eframe::egui::epaint::RectShape::stroke(Rect::from_min_max(pos2(left, corner.y), pos2(left + whole, y)), 5.0, line, StrokeKind::Inside)));
        y
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Context, RawInput};

    fn items(text: &str, width: f32) -> (Page, Vec<Item>) {
        let ctx = Context::default();
        crate::ui::install(&ctx, false);
        let page = Page::markdown(text);
        let mut out = Vec::new();
        for _ in 0..2 {
            let mut one = ctx.run_ui(RawInput::default(), |ui| {
                let mut leaf = Leaf { painter: ui.painter(), page: &page, width, size: 15.0, book: false, picture: &mut |from| if from == "a.png" { Shot::Here(3, vec2(2000.0, 100.0)) } else { Shot::Web } };
                out = (0..page.blocks.len() as u32).map(|n| leaf.item(n).unwrap()).collect();
            });
            one.textures_delta.clear();
        }
        (page, out)
    }

    const TEXT: &str = "# A *title*\n\nSome **words** and a [link](#a-title) with `code`.\n\nیک نوشتهٔ فارسی با Windows در آن.\n\n- one\n  1. inner\n- [x] done\n\n> quoted\n>\n> on\n\n```rust\nfn main() {\n\n}\n```\n\n| a | b |\n|---|--:|\n| 1 | [2](https://example.org) |\n| a much longer cell that has to go on in the next line | 3 |\n\n![about](a.png) ![other](https://example.org/b.png)\n\n---\n";

    #[test]
    fn the_letters_of_an_item_are_those_that_are_searched() {
        for width in [320.0, 1200.0] {
            let (page, items) = items(TEXT, width);
            assert!(page.blocks.len() >= 11, "{}", page.blocks.len());
            for (block, item) in page.blocks.iter().zip(&items) {
                assert_eq!(item.written.chars, plain(block));
                assert!((item.size.x - width).abs() < 0.1 && item.size.y > 5.0);
            }
        }
    }

    #[test]
    fn nothing_stands_outside_the_view() {
        for width in [300.0, 1200.0] {
            let (page, items) = items(TEXT, width);
            for (block, item) in page.blocks.iter().zip(&items) {
                let all = item.written.fields(0, u32::MAX);
                assert!(all.iter().all(|r| r.left() >= 0.0 && r.right() <= 1.0 && r.bottom() <= 1.0), "{:?} {all:?}", block.what);
            }
            let pictures: Vec<_> = items.iter().flat_map(|i| &i.pictures).collect();
            assert!(matches!(pictures[..], [(at, 3)] if at.right() <= width && (at.width() / at.height() - 20.0).abs() < 0.1));
        }
        let (_, items) = items(TEXT, 900.0);
        assert_eq!(items.iter().map(|i| i.written.links.len()).sum::<usize>(), 2);
    }
}
