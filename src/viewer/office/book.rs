//! Tables of Excel and LibreOffice. The table that is asked for is written as text into the memory, and from there on it is
//! a table like all others: it can be sorted, searched and copied. The results that the file has are shown, and nothing
//! is calculated.

use super::format::{Format, plain};
use super::pack::{Pack, kid, kids, leads, name, parse};
use super::{About, Sort};
use crate::viewer::table::Table;
use crate::viewer::{Result, Trouble};
use calamine::{Data, DataRef, ExcelDateTime, Reader, SheetType, SheetVisible, Xls, XlsError, Xlsb, XlsbError, Xlsx, XlsxError};
use quick_xml::events::{BytesStart, Event};
use std::borrow::Cow;
use std::collections::HashMap;
use std::io::Cursor;

/// Between the cells. It does not come in texts.
const BY: u8 = 0x1F;
/// One table may be so long as text.
const MOST: usize = 512 << 20;
/// Excel has half as many.
const ROWS: u32 = 1 << 21;
const COLUMNS: u32 = crate::viewer::table::COLUMNS as u32;
/// No cell of Excel is longer.
const LONG: usize = 32_767;

pub struct Book {
    pub table: Table,
    pub about: About,
}

/// The table as it is written, from the first row to the last.
#[derive(Default)]
struct Lines {
    out: Vec<u8>,
    row: u32,
    /// The cells of this row so far.
    cells: u32,
    widest: u32,
    /// Where the first row ends, and how many cells it has.
    first: Option<(usize, u32)>,
    /// What numbers are, where that cannot be seen.
    values: HashMap<(u32, u32), f64>,
}

impl Lines {
    fn put(&mut self, row: u32, column: u32, text: &str, value: Option<f64>) -> Result<()> {
        if text.is_empty() || row >= ROWS || column >= COLUMNS || row < self.row || row == self.row && column < self.cells {
            return Ok(());
        }
        if self.out.len() > MOST {
            return Err(Trouble::TooLarge);
        }
        while self.row < row {
            if self.row == 0 {
                self.first = Some((self.out.len(), self.cells));
            }
            self.out.push(b'\n');
            (self.row, self.cells) = (self.row + 1, 0);
        }
        // One sign fewer than cells: none stands before the first.
        let signs = column - self.cells + u32::from(self.cells > 0);
        self.out.extend(std::iter::repeat_n(BY, signs as usize));
        self.cells = column + 1;
        self.widest = self.widest.max(self.cells);
        let text = text.char_indices().nth(LONG).map_or(text, |(n, _)| &text[..n]);
        if text.starts_with('"') || text.bytes().any(|b| matches!(b, BY | b'\n' | b'\r')) {
            self.out.push(b'"');
            self.out.extend_from_slice(text.replace('"', "\"\"").as_bytes());
            self.out.push(b'"');
        } else {
            self.out.extend_from_slice(text.as_bytes());
        }
        if let Some(value) = value.filter(|v| crate::viewer::table::number(text) != Some(*v)) {
            self.values.insert((row, column), value);
        }
        Ok(())
    }

    fn date(&mut self, row: u32, column: u32, date: &ExcelDateTime) -> Result<()> {
        let value = date.as_f64();
        let code = match () {
            _ if date.is_duration() => "[h]:mm:ss",
            _ if value < 1.0 => "hh:mm:ss",
            _ if value.fract() == 0.0 => "yyyy-mm-dd",
            _ => "yyyy-mm-dd hh:mm:ss",
        };
        // Those of files that begin with the year 1904 are told by their day.
        let late = !date.is_duration() && value >= 1.0 && date.to_ymd_hms_milli().0 != ExcelDateTime::new(value, calamine::ExcelDateTimeType::DateTime, false).to_ymd_hms_milli().0;
        self.put(row, column, &Format::new(code).number(value, late), Some(value))
    }

    fn data(&mut self, row: u32, column: u32, data: &Data) -> Result<()> {
        match data {
            Data::Empty => Ok(()),
            Data::Int(n) => self.put(row, column, &n.to_string(), None),
            Data::Float(n) => self.put(row, column, &plain(*n), None),
            Data::String(text) | Data::DateTimeIso(text) | Data::DurationIso(text) => self.put(row, column, text, None),
            Data::Bool(is) => self.put(row, column, truth(*is), None),
            Data::DateTime(date) => self.date(row, column, date),
            Data::Error(e) => self.put(row, column, &e.to_string(), None),
        }
    }

    fn table(mut self) -> Result<Table> {
        // The first row says how many columns there are, so that a title alone is not taken for their names.
        let (at, cells) = self.first.unwrap_or((self.out.len(), self.cells));
        if !self.out.is_empty() && cells > 0 {
            self.out.splice(at..at, std::iter::repeat_n(BY, (self.widest - cells) as usize));
        }
        Table::made(self.out, BY, self.values)
    }
}

fn truth(is: bool) -> &'static str {
    if is { "TRUE" } else { "FALSE" }
}

/// The tables that can be seen, and which of them is asked for.
fn choose(all: &[(String, bool)], open: usize, wish: Option<u32>, about: &mut About) -> Option<usize> {
    let mut seen: Vec<usize> = (0..all.len()).filter(|n| all[*n].1).collect();
    if seen.is_empty() {
        seen = (0..all.len()).collect();
    }
    about.sheets = seen.iter().map(|n| all[*n].0.clone()).collect();
    about.hidden = (all.len() - seen.len()) as u32;
    let first = seen.iter().position(|n| *n == open).unwrap_or(0);
    let which = wish.map(|n| n as usize).filter(|n| *n < seen.len()).unwrap_or(first);
    about.sheet = which as u32;
    seen.get(which).copied()
}

fn is_seen(sheet: &calamine::Sheet) -> bool {
    sheet.visible == SheetVisible::Visible && matches!(sheet.typ, SheetType::WorkSheet | SheetType::ChartSheet)
}

fn of_xlsx(e: XlsxError) -> Trouble {
    if matches!(e, XlsxError::Password) { Trouble::Locked } else { Trouble::Damaged }
}

impl Book {
    pub fn new(mut pack: Pack, mut about: About, wish: Option<u32>) -> Result<Self> {
        if about.format == "ODS" || pack.mime().is_some() {
            return open(&mut pack, about, wish);
        }
        let (open, parts) = views(&mut pack);
        if about.format.starts_with("XLSB") || pack.has("xl/workbook.bin") {
            return binary(pack.into_bytes(), about, wish);
        }
        let mut book: Xlsx<_> = Xlsx::new(Cursor::new(pack.into_bytes())).map_err(of_xlsx)?;
        let sheets: Vec<(String, bool)> = book.sheets_metadata().iter().map(|s| (s.name.clone(), is_seen(s))).collect();
        let chosen = choose(&sheets, open, wish, &mut about).ok_or(Trouble::Damaged)?;
        about.rtl = parts.get(chosen).copied().flatten();
        let is_table = book.sheets_metadata()[chosen].typ == SheetType::WorkSheet;
        let late = book.has_1904_epoch();
        let mut lines = Lines::default();
        if is_table {
            let mut reader = book.worksheet_cells_reader(&sheets[chosen].0).map_err(of_xlsx)?;
            let formats: Vec<Option<Format>> = reader.styles().iter().map(|s| {
                let code = s.number_format.as_ref().map(|f| f.format_code.as_str()).unwrap_or_default();
                (!code.is_empty() && !code.eq_ignore_ascii_case("general")).then(|| Format::new(code))
            }).collect();
            while let Some((cell, style)) = reader.next_cell_with_style_id().map_err(of_xlsx)? {
                let (row, column) = cell.get_position();
                let format = formats.get(style).and_then(Option::as_ref);
                let number = |n: f64| (format.map_or_else(|| plain(n), |f| f.number(n, late)).into(), Some(n));
                let (text, value): (Cow<str>, Option<f64>) = match cell.get_value() {
                    DataRef::Empty => continue,
                    DataRef::Int(n) => number(*n as f64),
                    DataRef::Float(n) => number(*n),
                    DataRef::DateTime(date) => number(date.as_f64()),
                    DataRef::String(text) | DataRef::DateTimeIso(text) | DataRef::DurationIso(text) => (text.as_str().into(), None),
                    DataRef::SharedString(text) => ((*text).into(), None),
                    DataRef::Bool(is) => (truth(*is).into(), None),
                    DataRef::Error(e) => (e.to_string().into(), None),
                };
                match format.filter(|_| value.is_none()) {
                    Some(format) => lines.put(row, column, &format.words(&text), None)?,
                    None => lines.put(row, column, &text, value)?,
                }
            }
        }
        Ok(Self { table: lines.table()?, about })
    }

    /// As Excel wrote them before 2007.
    pub fn old(bytes: Vec<u8>, wish: Option<u32>) -> Result<Self> {
        let mut book: Xls<_> = Xls::new(Cursor::new(bytes)).map_err(|e| if matches!(e, XlsError::Password) { Trouble::Locked } else { Trouble::Damaged })?;
        let mut about = About { sort: Sort::Tables, format: "XLS".into(), ..Default::default() };
        let sheets = book.sheets_metadata().to_vec();
        ranged(&sheets, &mut about, wish, |name| book.worksheet_range(name).ok())
    }
}

fn binary(bytes: Vec<u8>, mut about: About, wish: Option<u32>) -> Result<Book> {
    let mut book: Xlsb<_> = Xlsb::new(Cursor::new(bytes)).map_err(|e| if matches!(e, XlsbError::Password) { Trouble::Locked } else { Trouble::Damaged })?;
    let sheets = book.sheets_metadata().to_vec();
    ranged(&sheets, &mut about, wish, |name| book.worksheet_range(name).ok())
}

fn ranged(sheets: &[calamine::Sheet], about: &mut About, wish: Option<u32>, range: impl FnOnce(&str) -> Option<calamine::Range<Data>>) -> Result<Book> {
    let all: Vec<(String, bool)> = sheets.iter().map(|s| (s.name.clone(), is_seen(s))).collect();
    let chosen = choose(&all, 0, wish, about).ok_or(Trouble::Damaged)?;
    let mut lines = Lines::default();
    if sheets[chosen].typ == SheetType::WorkSheet {
        let range = range(&all[chosen].0).ok_or(Trouble::Damaged)?;
        let (top, left) = range.start().unwrap_or_default();
        for (row, column, data) in range.used_cells() {
            lines.data(top + row as u32, left + column as u32, data)?;
        }
    }
    Ok(Book { table: lines.table()?, about: about.clone() })
}

/// Which table was open last, and which of them go from right to left.
fn views(pack: &mut Pack) -> (usize, Vec<Option<bool>>) {
    let main = pack.main().to_owned();
    let links = pack.links(&main).unwrap_or_default();
    let Ok(Some(text)) = pack.text(&main) else { return (0, Vec::new()) };
    let Ok(tree) = parse(&text) else { return (0, Vec::new()) };
    let root = tree.root_element();
    let open = kid(root, "bookViews").and_then(|n| kid(n, "workbookView")).and_then(|n| super::pack::number(n, "activeTab")).unwrap_or(0);
    let parts = kid(root, "sheets").into_iter().flat_map(kids).filter(|n| name(*n) == "sheet").map(|n| {
        let part = &links.get(leads(n, "id")?)?.to;
        let head = pack.head(part, 16 << 10)?;
        let view = memchr::memmem::find(&head, b"rightToLeft=\"").and_then(|n| head.get(n + 13))?;
        Some(matches!(view, b'1' | b't'))
    }).collect();
    (open, parts)
}

/// What a cell of LibreOffice says, with all of its lines.
#[derive(Default)]
struct Cell {
    text: String,
    value: Option<f64>,
    many: u32,
    lines: u32,
}

fn told<T: std::str::FromStr>(e: &BytesStart, wanted: &str) -> Option<T> {
    e.attributes().flatten().find(|a| a.key.local_name().as_ref() == wanted).and_then(|a| a.value.parse().ok())
}

/// ODS. The cells have what the program showed in them, so this is taken as it is.
fn open(pack: &mut Pack, mut about: About, wish: Option<u32>) -> Result<Book> {
    let bytes = pack.part("content.xml")?.ok_or(Trouble::Damaged)?;
    let (hidden, rtl, sheets) = looks(&bytes)?;
    let all: Vec<(String, bool)> = sheets.iter().map(|(name, style)| (name.clone(), !hidden.contains(style))).collect();
    let chosen = choose(&all, 0, wish, &mut about).ok_or(Trouble::Damaged)?;
    about.rtl = Some(rtl.contains(&sheets[chosen].1));
    let mut lines = Lines::default();
    let mut reader = quick_xml::Reader::from_reader(bytes.as_slice());
    let (mut table, mut inside, mut row, mut column, mut skip) = (0usize, 0u32, 0u32, 0u32, 0u32);
    let mut many_rows = 1u32;
    let mut cells: Vec<(u32, Cell)> = Vec::new();
    let mut cell: Option<Cell> = None;
    let mut in_line = 0u32;
    loop {
        let event = reader.read_event().map_err(|_| Trouble::Damaged)?;
        let is_empty = matches!(event, Event::Empty(_));
        match event {
            Event::Eof => break,
            Event::Start(e) | Event::Empty(e) => {
                let long = e.local_name();
                let tag = long.as_ref();
                // Remarks, and pictures with their words, are not what the cell says.
                if skip > 0 || matches!(tag, "annotation" | "frame" | "shapes" | "tracked-changes") {
                    skip += u32::from(!is_empty);
                    continue;
                }
                match tag {
                    "table" => {
                        inside += u32::from(!is_empty);
                        if inside == 1 && !is_empty {
                            table += 1;
                        } else if is_empty && inside == 0 {
                            table += 1;
                        }
                    }
                    _ if table != chosen + 1 || inside != 1 => {}
                    "table-row" => {
                        (many_rows, column) = (told(&e, "number-rows-repeated").unwrap_or(1).max(1), 0);
                        cells.clear();
                        if is_empty {
                            row = row.saturating_add(many_rows);
                        }
                    }
                    "table-cell" | "covered-table-cell" => {
                        let many = told(&e, "number-columns-repeated").unwrap_or(1).max(1);
                        if is_empty {
                            column = column.saturating_add(many);
                        } else {
                            cell = Some(Cell { value: told(&e, "value"), many, ..Default::default() });
                        }
                    }
                    "p" | "h" if let Some(cell) = &mut cell => {
                        if cell.lines > 0 {
                            cell.text.push('\n');
                        }
                        cell.lines += 1;
                        in_line += u32::from(!is_empty);
                    }
                    "s" if let Some(cell) = &mut cell => {
                        let count: usize = told(&e, "c").unwrap_or(1);
                        cell.text.extend(std::iter::repeat_n(' ', count.min(100)));
                    }
                    "tab" if let Some(cell) = &mut cell => cell.text.push('\t'),
                    "line-break" if let Some(cell) = &mut cell => cell.text.push('\n'),
                    _ => {}
                }
            }
            Event::End(e) => {
                if skip > 0 {
                    skip -= 1;
                    continue;
                }
                match e.local_name().as_ref() {
                    "table" => {
                        inside = inside.saturating_sub(1);
                        if inside == 0 && table == chosen + 1 {
                            break;
                        }
                    }
                    _ if table != chosen + 1 || inside != 1 => {}
                    "p" | "h" => in_line = in_line.saturating_sub(1),
                    "table-cell" | "covered-table-cell" => if let Some(one) = cell.take() {
                        let from = column;
                        column = column.saturating_add(one.many);
                        if !one.text.is_empty() {
                            cells.push((from, one));
                        }
                    },
                    "table-row" => {
                        for n in 0..if cells.is_empty() { 0 } else { many_rows.min(ROWS) } {
                            for (from, cell) in &cells {
                                for column in *from..from.saturating_add(cell.many).min(COLUMNS) {
                                    lines.put(row.saturating_add(n), column, &cell.text, cell.value)?;
                                }
                            }
                        }
                        row = row.saturating_add(many_rows);
                    }
                    _ => {}
                }
            }
            Event::Text(e) if skip == 0 && in_line > 0 => if let Some(cell) = &mut cell {
                cell.text += &e;
            },
            Event::GeneralRef(e) if skip == 0 && in_line > 0 => if let Some(cell) = &mut cell {
                cell.text.extend(letter(&e));
            },
            _ => {}
        }
    }
    Ok(Book { table: lines.table()?, about })
}

/// What stands between `&` and `;`.
fn letter(name: &str) -> Option<char> {
    match name {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        _ => {
            let digits = name.strip_prefix('#')?;
            let code = digits.strip_prefix(['x', 'X']).map_or_else(|| digits.parse().ok(), |hex| u32::from_str_radix(hex, 16).ok())?;
            char::from_u32(code)
        }
    }
}

type Names = std::collections::HashSet<String>;

/// The styles of tables that are hidden, those of tables from right to left, and all tables with their styles.
fn looks(bytes: &[u8]) -> Result<(Names, Names, Vec<(String, String)>)> {
    let (mut hidden, mut rtl, mut sheets) = (Names::new(), Names::new(), Vec::new());
    let mut reader = quick_xml::Reader::from_reader(bytes);
    let (mut style, mut inside) = (String::new(), 0u32);
    loop {
        let event = reader.read_event().map_err(|_| Trouble::Damaged)?;
        let is_empty = matches!(event, Event::Empty(_));
        match event {
            Event::Eof => break,
            Event::Start(e) | Event::Empty(e) => match e.local_name().as_ref() {
                "style" => style = told(&e, "name").unwrap_or_default(),
                "table-properties" => {
                    if told::<String>(&e, "display").as_deref() == Some("false") {
                        hidden.insert(style.clone());
                    }
                    if told::<String>(&e, "writing-mode").is_some_and(|w| w.starts_with("rl")) {
                        rtl.insert(style.clone());
                    }
                }
                "table" => {
                    if inside == 0 {
                        let name = e.attributes().flatten().find(|a| a.key.local_name().as_ref() == "name").map(|a| a.value.into_owned()).unwrap_or_default();
                        let name = quick_xml::escape::unescape(&name).map_or(name.clone(), |n| n.into_owned());
                        sheets.push((name, told(&e, "style-name").unwrap_or_default()));
                    }
                    inside += u32::from(!is_empty);
                }
                _ => {}
            },
            Event::End(e) if e.local_name().as_ref() == "table" => inside = inside.saturating_sub(1),
            _ => {}
        }
    }
    Ok((hidden, rtl, sheets))
}
