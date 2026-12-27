//! Puts a page together from what the readers of the formats find.

use crate::viewer::page::{Block, Look, MOST, Named, Page, Rows, Shown, Side, Sign, What, Words, place_name};
use std::collections::HashMap;

/// So many rows of a table are drawn as one. More would hold up the window.
const ROWS: usize = 60;
/// More columns are left out, as nobody could read them.
const COLUMNS: usize = 60;

pub struct Maker {
    pub page: Page,
    links: HashMap<String, u32>,
    pub quoted: u8,
    /// So many parts may the page have.
    pub most: usize,
}

impl Default for Maker {
    fn default() -> Self {
        Self { page: Page::default(), links: HashMap::new(), quoted: 0, most: MOST }
    }
}

/// A cell of a table, and how many columns it goes over.
#[derive(Clone, Debug, Default)]
pub struct Cell {
    pub words: Words,
    pub over: usize,
    /// It is one with the cell above.
    pub joined: bool,
}

impl Maker {
    /// The number of a link.
    pub fn link(&mut self, to: &str) -> u32 {
        if let Some(n) = self.links.get(to) {
            return *n;
        }
        let n = self.page.links.len() as u32;
        self.page.links.push(to.to_owned());
        self.links.insert(to.to_owned(), n);
        n
    }

    /// One within the file, by any name.
    pub fn link_within(&mut self, name: &str) -> u32 {
        self.link(&format!("#{name}"))
    }

    /// The next block can be reached by this name.
    pub fn place(&mut self, name: &str) {
        let at = self.page.blocks.len() as u32;
        self.page.places.push((place_name(name), at));
    }

    pub fn is_full(&self) -> bool {
        self.page.blocks.len() > self.most
    }

    /// Says that the rest was left out.
    pub fn cut(&mut self) {
        self.page.blocks.push(Block { what: What::Named(Named::Cut), deep: 0, quoted: 0, sign: None, side: Side::Begin });
        self.most = self.page.blocks.len() - 1;
    }

    pub fn put(&mut self, what: What, deep: u8, sign: Option<Sign>, side: Side) {
        if self.page.blocks.len() == self.most {
            self.cut();
        }
        if self.page.blocks.len() < self.most {
            self.page.blocks.push(Block { what, deep: deep.min(12), quoted: self.quoted, sign, side });
        }
    }

    /// Pictures do not stand in a line of text here, but below it.
    pub fn pictures(&mut self, all: Vec<Shown>, deep: u8, side: Side) {
        if !all.is_empty() {
            self.put(What::Pictures(all), deep, None, side);
        }
    }

    pub fn table(&mut self, rows: Vec<Vec<Cell>>, head: bool, deep: u8) {
        let columns = rows.iter().map(|r| r.iter().map(|c| c.over.max(1)).sum::<usize>()).max().unwrap_or(0).min(COLUMNS);
        if columns == 0 || rows.iter().flatten().all(|c| c.words.is_blank()) {
            return;
        }
        let mut long = vec![2.0f32; columns];
        let mut parts: Vec<Rows> = Vec::new();
        let many = rows.len() > ROWS + ROWS / 2;
        for (n, row) in rows.into_iter().enumerate() {
            if n == 0 || many && n % ROWS == 0 {
                parts.push(Rows { head: head && n == 0, more: true, ..Default::default() });
            }
            let Some(part) = parts.last_mut() else { return };
            let at = part.rows.len() as u32;
            let mut out: Vec<Words> = Vec::with_capacity(columns);
            for cell in row {
                let first = out.len();
                if first >= columns {
                    break;
                }
                let over = cell.over.clamp(1, columns - first);
                if over == 1 {
                    let line = cell.words.text.lines().map(|l| l.chars().count()).max().unwrap_or(0);
                    long[first] = long[first].max(line.min(60) as f32 + 1.0);
                }
                for column in first..first + over {
                    if column > first {
                        part.joined.push((at, column as u32, false));
                    }
                    if cell.joined && at > 0 {
                        part.joined.push((at, column as u32, true));
                    }
                }
                out.push(cell.words);
                out.resize_with(first + over, Words::default);
            }
            out.resize_with(columns, Words::default);
            part.rows.push(out);
        }
        if let Some(last) = parts.last_mut() {
            last.more = false;
        }
        for mut part in parts {
            if many {
                part.shares = long.clone();
            }
            self.put(What::Table(part), deep, None, Side::Begin);
        }
    }

    /// Notes and the like: their number, and what they say.
    pub fn notes(&mut self, notes: Vec<(String, Vec<Block>)>) {
        if notes.is_empty() {
            return;
        }
        self.put(What::Line, 0, None, Side::Begin);
        for (name, blocks) in notes {
            self.place(&format!("fn-{name}"));
            let mut sign = Some(Sign::Note(name));
            for mut block in blocks {
                // Between the number and the words there is a blank, and the number has a place of its own here.
                if let (Some(_), What::Words(words)) = (&sign, &mut block.what) {
                    *words = std::mem::take(words).from_first();
                }
                self.put(block.what, 1, sign.take().or(block.sign), block.side);
            }
        }
    }
}

/// All text of some blocks, for a cell. The pictures in it are handed out.
pub fn cell(blocks: Vec<Block>, pictures: &mut Vec<Shown>) -> Words {
    let mut out = Words::default();
    let plain = Look::default();
    for block in blocks {
        let words = match block.what {
            What::Words(words) | What::Head(_, words) | What::Slide(_, _, words) => words,
            What::Pictures(all) => {
                pictures.extend(all);
                continue;
            }
            What::Table(table) => {
                let mut words = Words::default();
                for (n, row) in table.rows.iter().enumerate() {
                    if n > 0 {
                        words.add("\n", plain);
                    }
                    for (n, one) in row.iter().enumerate() {
                        if n > 0 {
                            words.add("\u{2003}", plain);
                        }
                        words.join(one);
                    }
                }
                words
            }
            What::Code { text, .. } => {
                let mut words = Words::default();
                words.add(&text, Look { code: true, ..plain });
                words
            }
            _ => continue,
        };
        if !out.text.is_empty() {
            out.add("\n", plain);
        }
        match &block.sign {
            Some(Sign::Dot) => out.add("• ", plain),
            Some(Sign::Number(n)) => out.add(&format!("{n}. "), plain),
            Some(Sign::Text(sign)) => out.add(&format!("{sign} "), plain),
            _ => {}
        }
        out.join(&words);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str) -> Cell {
        let mut words = Words::default();
        words.add(text, Look::default());
        Cell { words, ..Default::default() }
    }

    #[test]
    fn long_tables_are_cut_and_wide_cells_joined() {
        let mut maker = Maker::default();
        let mut rows = vec![vec![Cell { over: 2, ..words("both") }, words("c")]];
        rows.push(vec![words("1"), words("2"), Cell { joined: true, ..Default::default() }]);
        maker.table(rows, true, 0);
        let What::Table(table) = &maker.page.blocks[0].what else { panic!() };
        assert_eq!((table.joined.clone(), table.rows[0].len(), table.head, table.more, table.shares.len()), (vec![(0, 1, false), (1, 2, true)], 3, true, false, 0));
        maker.table((0..200).map(|n| vec![words(&n.to_string()), words("some more words")]).collect(), true, 0);
        let parts: Vec<&Rows> = maker.page.blocks[1..].iter().filter_map(|b| if let What::Table(t) = &b.what { Some(t) } else { None }).collect();
        assert_eq!(parts.iter().map(|p| (p.rows.len(), p.head, p.more)).collect::<Vec<_>>(), [(60, true, true), (60, false, true), (60, false, true), (20, false, false)]);
        assert!(parts.iter().all(|p| p.shares == parts[0].shares && p.shares.len() == 2));
        maker.table(vec![vec![Cell::default()]], true, 0);
        assert_eq!(maker.page.blocks.len(), 5, "an empty one is left out");
    }

    #[test]
    fn no_page_is_without_end() {
        let mut maker = Maker::default();
        (0..MOST + 50).for_each(|_| maker.put(What::Line, 0, None, Side::Begin));
        assert_eq!((maker.page.blocks.len(), &maker.page.blocks[MOST].what, maker.is_full()), (MOST + 1, &What::Named(Named::Cut), true));
    }
}
