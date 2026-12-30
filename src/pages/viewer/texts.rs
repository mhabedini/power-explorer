//! Texts of any length: as lines with the colours of their language, as a page when they are Markdown, and as a table when
//! they are one. The Viewer, the preview beside a list and the quick look all show them with this. Nothing here changes a
//! file, and nothing in a file starts anything.

use super::choose::{Written, address};
use super::find::{Find, Hit, MOST};
use super::flow::{Flow, Item, View};
use super::grid::{self, Grid};
use super::leaf::{self, Leaf, Shot};
use super::parts;
use super::setting::{Bit, Place as At, Way, begins_right, set};
use super::shape::Shapes;
use super::signs::Signs;
use crate::fluent::{self, Words};
use crate::i18n::{self, tr};
use crate::job::Later;
use crate::viewer::Trouble;
use crate::viewer::colour::Colours;
use crate::viewer::kept::{self, Place};
use crate::viewer::office::Sort;
use crate::viewer::page::{Page, What, place_name};
use crate::viewer::reading::{self, Ground};
use crate::viewer::reader::{Answer, Facts, How, Want, Wish};
use crate::viewer::text::{CODINGS, Known, Row, deep};
use crate::viewer::web::from_address;
use crate::viewer::worker::{self, once};
use crate::viewer::web::PART as OWN;
use crate::viewer::writing::{Came, Writing, beside};
use crate::{ui, win};
use eframe::egui::{self, Color32, ColorImage, Context, FontId, Galley, Key, Modifiers, Rect, Response, Sense, TextureHandle, TextureOptions, Ui, Vec2, pos2, vec2};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// So many rows are asked for at once.
const PART: u32 = 128;
const SMALLEST: f32 = 8.0;
const LARGEST: f32 = 44.0;
const USUAL: f32 = 14.0;
/// The height of a line of code, as a part of the size of its letters.
const LEAD: f32 = 1.4;
/// Below this row, folds are not offered: they would have to be looked for through all of it.
const DEEP: usize = 400;
/// The height of the names of tables.
const TABS: f32 = 34.0;

/// How a search goes on. It is done where the text is read.
#[derive(Default)]
struct Search {
    word: String,
    /// It begins at the row in view, and goes round to it.
    from: u32,
    next: u32,
    round: bool,
    done: bool,
    waits: bool,
}

/// Pictures in a page.
#[derive(Default)]
struct Pictures {
    known: HashMap<String, Shot>,
    all: Vec<Held>,
    /// How often the page was drawn.
    drawn: u64,
    /// One that lies in the file, and was asked for.
    asked: Option<String>,
    /// The same, when it is there.
    bytes: Option<(String, Vec<u8>)>,
    wanted: Vec<String>,
    reading: Later<Option<(String, Option<(ColorImage, [u32; 2])>)>>,
    busy: bool,
    /// The user wants those from the web too.
    web: bool,
    any_web: bool,
}

/// A picture that was read. Those that were not seen for long are let go, but their size stays known.
struct Held {
    from: String,
    texture: Option<TextureHandle>,
    seen: u64,
}

#[derive(Default)]
pub struct Texts {
    whose: u64,
    of: Option<(PathBuf, u64)>,
    since: Option<Instant>,
    writing: Option<Writing>,
    /// The tables of an Excel file, and the one that is seen. They stay while another one is read.
    sheets: Option<(Vec<String>, u32)>,
    wish: Wish,
    facts: Option<Facts>,
    trouble: Option<Trouble>,
    known: Known,
    columns: u32,
    rows: HashMap<u32, Vec<Row>>,
    colours: HashMap<u32, Vec<Colours>>,
    cells: HashMap<u32, Vec<(u32, Vec<String>)>>,
    page: Option<Arc<Page>>,
    /// How many letters stand before each part of it, and all together at the end.
    above: Vec<u64>,
    /// The size for everything but books, while one of those is shown.
    before: Option<f32>,
    /// The list of the chapters was drawn last in this frame.
    listed: u64,
    /// The letters of its parts, once words are looked for in it.
    letters: HashMap<u32, Arc<Written>>,
    /// What is ready to be drawn, as long as the letters of the program and the size stay the same.
    items: HashMap<u32, Arc<Item>>,
    stamp: (u32, u32, u32, Color32, bool),
    probe: Option<Arc<Galley>>,
    pictures: Pictures,
    /// Of a font.
    signs: Signs,
    pub shapes: Shapes,
    /// A file in a mail that is to be saved, once it is there.
    saving: Option<String>,
    saved_as: Later<Option<Option<&'static str>>>,
    flow: Flow,
    grid: Grid,
    /// The rows that are folded, and the last one of each that is not seen.
    folds: BTreeMap<u32, u32>,
    size: f32,
    /// Long lines go on in the next one. When the user did not say, that depends on the text.
    wraps: Option<bool>,
    pub find: Find,
    search: Search,
    said: Option<(String, Instant)>,
    copying: bool,
    /// It goes to the clipboard with the next picture.
    copied: Option<String>,
    sorting: bool,
    /// A row to go to, once it is known, and how far down on it.
    wanted: Option<Place>,
    number: String,
    number_focus: bool,
    came: Vec<(u32, f32)>,
    /// Another file that a link leads to.
    pub leads_to: Option<PathBuf>,
    /// The place is kept for the next time.
    pub keeps: bool,
    /// Nothing is opened or saved from here, as in the pane of Windows, where another program would start with too few rights.
    pub stays: bool,
    pub covered: f32,
    /// Where the names of the tables are.
    #[cfg(test)]
    pub tabs: Vec<(String, Rect)>,
    kept: Later<Option<Option<Place>>>,
    saved: Option<Place>,
    moved: Option<Instant>,
}

fn next_number() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Relaxed)
}

/// Asks where a file of a mail is to go, and puts it there. Windows is told that it came from somebody else.
fn save_part(name: &str, bytes: &[u8]) -> Option<&'static str> {
    let ending = crate::viewer::ending(name);
    let to = win::save_file("Save the file", name, &[("All files", "*.*".into())], &ending)?;
    let file = Path::new(&to);
    Some(match std::fs::write(file, bytes) {
        Ok(()) => {
            win::mark_from_web(file);
            "The file is saved"
        }
        Err(_) => "The file could not be saved there.",
    })
}

fn is_web(link: &str) -> bool {
    let small = link.trim().to_ascii_lowercase();
    small.starts_with("https://") || small.starts_with("http://")
}

/// A picture of a page. It is read by the process that reads all pictures.
fn read_picture(file: &Path) -> Option<(ColorImage, [u32; 2])> {
    if !crate::viewer::is_picture(&file.to_string_lossy()) {
        return None;
    }
    let (head, image) = once(&worker::Wish { file: file.into(), page: None, most: 1600 }, true).ok()?;
    Some((image, head.full))
}

fn fetch_picture(link: &str) -> Option<(ColorImage, [u32; 2])> {
    use crate::media::web;
    const LARGEST: u64 = 24 << 20;
    let bytes = web::runtime().block_on(async {
        let mut answer = web::client().get(link).timeout(Duration::from_secs(20)).send().await.ok()?.error_for_status().ok()?;
        let mut all = Vec::new();
        while let Some(part) = answer.chunk().await.ok()? {
            all.extend_from_slice(&part);
            if all.len() as u64 > LARGEST {
                return None;
            }
        }
        Some(all)
    })?;
    let (head, image) = worker::once_of(&bytes, "picture", 1600).ok()?;
    Some((image, head.full))
}

impl Texts {
    // --- The file ---

    pub fn open(&mut self, file: &Path, time: u64) {
        if self.of.as_ref().is_some_and(|o| o.0 == file && o.1 == time) {
            return;
        }
        // The same one was changed: one goes on reading where one was.
        let again = self.of.as_ref().filter(|o| o.0 == file).map(|_| (self.wish.clone(), self.place(), self.pictures.web));
        self.close();
        self.of = Some((file.into(), time));
        self.since = Some(Instant::now());
        if let Some((wish, place, web)) = again {
            (self.wish, self.pictures.web) = (wish, web);
            self.wanted = place;
            self.moved = Some(Instant::now());
        }
    }

    /// Shows nothing any more. How it is looked at stays for the next one.
    pub fn close(&mut self) {
        self.save(false);
        let mut next = Self::default();
        (next.keeps, next.stays, next.size, next.wraps) = (self.keeps, self.stays, self.before.unwrap_or(self.size), self.wraps);
        *self = next;
    }

    /// It is read again in another way.
    fn anew(&mut self, change: impl FnOnce(&mut Wish)) {
        let Some((file, time)) = self.of.clone() else { return };
        let (mut wish, place, web) = (self.wish.clone(), self.place(), self.pictures.web);
        let sheets = self.sheets.take();
        let before = wish.clone();
        change(&mut wish);
        self.close();
        if wish.how == before.how && wish.arranged == before.arranged && wish.sheet == before.sheet {
            self.wanted = place;
        }
        self.sheets = sheets;
        (self.of, self.since, self.wish, self.moved) = (Some((file, time)), Some(Instant::now()), wish, Some(Instant::now()));
        self.pictures.web = web;
    }

    pub fn file(&self) -> Option<&Path> {
        Some(&self.of.as_ref()?.0)
    }

    pub fn trouble(&self) -> Option<&Trouble> {
        self.trouble.as_ref()
    }

    pub fn facts(&self) -> Option<&Facts> {
        self.facts.as_ref()
    }

    pub fn how(&self) -> Option<How> {
        self.facts.as_ref().map(|f| f.how)
    }

    /// All that is in view is there.
    #[cfg(test)]
    pub fn is_ready(&self) -> bool {
        self.trouble.is_some() || match self.how() {
            None => false,
            Some(How::Page) => self.page.as_ref().is_some_and(|p| !p.more),
            Some(How::Lines) => self.known.done && !self.rows.is_empty() && (self.facts.as_ref().is_some_and(|f| f.language.is_none()) || !self.colours.is_empty()),
            Some(How::Grid) => self.known.done && !self.cells.is_empty() && !self.sorting,
            Some(How::Signs) => self.signs.is_ready(),
            Some(How::Model) => self.shapes.is_ready(),
        }
    }

    pub fn is_typing(&self, ctx: &Context) -> bool {
        self.of.is_some() && ctx.memory(|m| m.focused()).is_some_and(|f| ["find", "line"].iter().any(|w| self.id(w) == f) || self.id("signs").with("own") == f)
    }

    fn id(&self, what: &str) -> egui::Id {
        egui::Id::unique(("texts", what, self.whose))
    }

    fn begin(&mut self, ctx: &Context) {
        let Some((file, _)) = &self.of else { return };
        if self.whose == 0 {
            self.whose = next_number();
        }
        if self.size == 0.0 {
            self.size = USUAL;
        }
        if self.keeps && self.moved.is_none() {
            let file = file.clone();
            self.kept.look(ctx, move || Some(kept::find(&file)));
        }
        let wake = ctx.clone();
        self.writing = Some(Writing::open(file.clone(), self.wish.clone(), move || wake.request_repaint()));
    }

    fn arrive(&mut self, ctx: &Context) {
        // It is out of its place meanwhile, and comes back at the end unless it has ended.
        let Some(writing) = self.writing.take() else { return };
        for came in writing.take() {
            match came {
                Came::Open(Ok(facts)) => {
                    match facts.how {
                        How::Page => writing.ask(Want::Page, false),
                        How::Signs => {}
                        How::Model => writing.ask(Want::Shape, false),
                        _ => writing.ask(Want::Grow, false),
                    }
                    self.sheets = facts.office.as_ref().filter(|o| matches!(o.sort, Sort::Tables | Sort::Font | Sort::Base)).map(|o| (o.sheets.clone(), o.sheet));
                    self.facts = Some(facts);
                    if self.is_novel() {
                        self.before = Some(self.size);
                        self.size = reading::get().size.clamp(SMALLEST, LARGEST);
                    }
                }
                Came::Open(Err(why)) => return self.trouble = Some(why),
                Came::Answer(want, Ok(answer)) => match (want, answer) {
                    (Want::Rows { from, .. }, Answer::Rows(rows)) => {
                        let part = from / PART;
                        self.items.retain(|n, _| n / PART != part);
                        self.rows.insert(part, rows);
                    }
                    (Want::Colours { from, .. }, Answer::Colours(colours)) => {
                        let part = from / PART;
                        self.items.retain(|n, _| n / PART != part);
                        self.colours.insert(part, colours);
                    }
                    (Want::Cells { from, .. }, Answer::Cells(cells)) => _ = self.cells.insert(from / PART, cells),
                    (Want::Grow, Answer::Known(known, columns)) => {
                        // The last part may have been asked for when there was less.
                        for part in [self.known.rows / PART, known.rows / PART] {
                            if self.rows.get(&part).is_some_and(|r| (r.len() as u32) < PART.min(known.rows - (part * PART).min(known.rows))) {
                                self.rows.remove(&part);
                                self.colours.remove(&part);
                            }
                            if self.cells.get(&part).is_some_and(|r| (r.len() as u32) < PART.min(known.rows - (part * PART).min(known.rows))) {
                                self.cells.remove(&part);
                            }
                        }
                        self.columns = columns.min(crate::viewer::table::COLUMNS as u32);
                        if !known.done {
                            writing.ask(Want::Grow, false);
                        }
                        self.known = known;
                    }
                    (Want::Find { asked, from }, Answer::Found(hits, next, end)) => {
                        self.search.waits = false;
                        if asked == self.search.word && from == self.search.next && !self.search.done {
                            let start = self.search.from;
                            let round = self.search.round;
                            let hits: Vec<Hit> = hits.into_iter().filter(|h| h.1 < h.2 && if round { h.0 < start } else { h.0 >= start }).collect();
                            if self.find.feed(hits) && let Some(hit) = self.find.now {
                                self.show_hit(hit);
                            }
                            (self.search.next, self.search.round, self.search.done) = match (round, end) {
                                (false, true) => (0, true, start == 0),
                                (true, _) if next >= start || end => (next, true, true),
                                _ => (next.max(from), round, false),
                            };
                            self.search.done |= self.find.hits.len() >= MOST;
                        }
                    }
                    (Want::Fold(row), Answer::Fold(end)) => {
                        if end > row {
                            self.folds.insert(row, end);
                            self.flow.let_go();
                        }
                    }
                    (Want::Line(_), Answer::Line(row)) => self.jump(row),
                    (Want::Text { .. }, Answer::Text(text)) => {
                        self.copying = false;
                        self.copied = Some(text);
                    }
                    (Want::Sort(by), Answer::Sorted) => {
                        (self.sorting, self.grid.sort) = (false, by);
                        self.cells.clear();
                        self.search = Search::default();
                        self.grid.go(0);
                    }
                    (want @ (Want::Set { .. } | Want::Signs { .. }), Answer::Drawn(drawn)) => self.signs.arrive(want, Some(drawn)),
                    (Want::Shape, Answer::Shape(shape)) => self.shapes.arrive(ctx, *shape),
                    (Want::Edges, Answer::Edges { bytes, .. }) => self.shapes.sides(ctx, bytes),
                    (Want::Page, Answer::Page(page)) => {
                        // The beginning came before the rest was read, and is seen meanwhile.
                        if page.more {
                            writing.ask(Want::Page, false);
                        }
                        if self.page.is_some() {
                            self.items.clear();
                            self.letters.clear();
                            self.find.again();
                        } else if let Some(start) = page.start.filter(|_| self.moved.is_none()) {
                            self.flow.go(start);
                        }
                        self.above = page.blocks.iter().scan(0, |sum, b| Some(std::mem::replace(sum, *sum + leaf::long(b)))).collect();
                        self.above.push(self.above.last().copied().unwrap_or(0) + page.blocks.last().map_or(0, leaf::long));
                        self.page = Some(Arc::new(page));
                    }
                    (Want::Part(from), Answer::Part(bytes)) => {
                        let bytes: Vec<u8> = bytes.chars().map(|c| c as u8).collect();
                        if self.saving.as_ref() == Some(&from) {
                            self.saving = None;
                            let name = from.split_once('/').map_or("file", |n| n.1).to_owned();
                            self.saved_as.look(ctx, move || Some(save_part(&name, &bytes)));
                        } else {
                            self.pictures.bytes = Some((from, bytes));
                        }
                    }
                    // Not what was asked for.
                    _ => {}
                },
                Came::Answer(want, Err(why)) => {
                    match want {
                        _ if matches!(why, Trouble::Crashed | Trouble::TooLong) => return self.trouble = Some(why),
                        Want::Rows { from, .. } => _ = self.rows.insert(from / PART, Vec::new()),
                        Want::Colours { from, .. } => _ = self.colours.insert(from / PART, Vec::new()),
                        Want::Cells { from, .. } => _ = self.cells.insert(from / PART, Vec::new()),
                        Want::Find { .. } => (self.search.done, self.search.waits) = (true, false),
                        Want::Grow => self.known.done = true,
                        Want::Text { .. } => {
                            self.copying = false;
                            self.said = said("The text could not be copied.");
                        }
                        Want::Sort(_) => {
                            self.sorting = false;
                            self.said = said("This table is too long to be sorted.");
                        }
                        Want::Page | Want::Shape if self.facts.as_ref().is_some_and(|f| f.other.is_none()) || matches!(why, Trouble::Parts | Trouble::Packed | Trouble::TooLarge) => return self.trouble = Some(why),
                        // It is shown as lines then.
                        Want::Page | Want::Shape => return self.anew(|w| w.how = Some(How::Lines)),
                        Want::Part(from) if self.saving.as_ref() == Some(&from) => {
                            self.saving = None;
                            self.said = said(if why == Trouble::TooLarge { "This file is too large to be taken out here." } else { "The file could not be read." });
                        }
                        want @ (Want::Set { .. } | Want::Signs { .. }) => self.signs.arrive(want, None),
                        Want::Part(from) => {
                            self.pictures.asked = None;
                            self.pictures.busy = false;
                            self.pictures.known.insert(from, Shot::Missing);
                            self.items.clear();
                        }
                        Want::Edges => self.shapes.edges = false,
                        Want::Fold(_) | Want::Line(_) | Want::Given(_) | Want::Handed(_) => {}
                    }
                }
            }
        }
        self.writing = Some(writing);
    }

    fn save(&mut self, wait: bool) {
        let Some(now) = self.place().filter(|_| self.keeps && self.moved.is_some()) else { return };
        if self.saved != Some(now)
            && let Some((file, _)) = &self.of
        {
            self.saved = Some(now);
            let file = file.clone();
            let write = std::thread::spawn(move || kept::keep(&file, now));
            if wait {
                let _ = write.join();
            }
        }
    }

    // --- Where one is ---

    fn count(&self) -> u32 {
        match self.how() {
            Some(How::Page) => self.page.as_ref().map_or(0, |p| p.blocks.len() as u32),
            _ => self.known.rows,
        }
    }

    /// The rows that are hidden in folds, from the first to the last of each group.
    fn hidden(&self) -> Vec<(u32, u32)> {
        let mut out: Vec<(u32, u32)> = Vec::new();
        for (row, end) in &self.folds {
            if out.last().is_none_or(|l| *row > l.1) {
                out.push((row + 1, *end));
            }
        }
        out
    }

    /// Which row of the text stands at a place in the view.
    fn row(hidden: &[(u32, u32)], place: u32) -> u32 {
        let mut row = place;
        for (from, to) in hidden {
            if row < *from {
                break;
            }
            row += to - from + 1;
        }
        row
    }

    fn place_of(hidden: &[(u32, u32)], row: u32) -> u32 {
        let before: u32 = hidden.iter().take_while(|h| h.0 <= row).map(|(from, to)| to.min(&row) - from + 1).sum();
        row - before
    }

    /// The first row in view.
    fn here(&self) -> u32 {
        match self.how() {
            Some(How::Grid) => self.grid.first(),
            Some(How::Lines) => Self::row(&self.hidden(), self.flow.at.0),
            _ => self.flow.at.0,
        }
    }

    fn place(&self) -> Option<Place> {
        let share = match self.how() {
            Some(How::Page) => self.items.get(&self.flow.at.0).map_or(0.0, |i| (self.flow.at.1 / i.size.y).clamp(0.0, 1.0)),
            _ => 0.0,
        };
        (self.facts.is_some() && self.count() > 0 && self.wanted.is_none()).then(|| (self.here(), share))
    }

    fn is_novel(&self) -> bool {
        self.facts.as_ref().and_then(|f| f.office.as_ref()).is_some_and(|o| o.sort == Sort::Novel)
    }

    /// The place in the list of the chapters where one is now.
    fn chapter(&self) -> Option<usize> {
        let here = self.here();
        self.page.as_ref()?.chapters.iter().rposition(|c| c.2 <= here)
    }

    /// The beginning of the next chapter, or of this one and then of the one before.
    pub fn step_chapter(&mut self, on: bool) {
        let Some(page) = self.page.clone() else { return };
        let here = self.here();
        let inside = self.flow.at.1 > 1.0;
        let to = if on { page.chapters.iter().map(|c| c.2).find(|c| *c > here) } else { page.chapters.iter().map(|c| c.2).rfind(|c| *c < here || *c == here && inside) };
        if let Some(to) = to {
            self.jump(to);
        }
    }

    /// Where one is in a book: the name of the chapter, and how much of all is read.
    pub fn read_so_far(&self) -> Option<Vec<String>> {
        let page = self.page.as_ref().filter(|_| self.is_novel())?;
        let (row, share) = self.place()?;
        let all = (*self.above.last()?).max(1);
        let own = |n: u32| self.above.get(n as usize).copied().unwrap_or(all);
        let at = own(row) as f32 + (own(row + 1).saturating_sub(own(row))) as f32 * share;
        let done = if row + self.flow.seen as u32 >= self.count() { 100.0 } else { (at * 100.0 / all as f32).min(99.0) };
        let part = i18n::numerals(&format!("{done:.0}%"));
        let chapter = self.chapter().map(|n| i18n::own_way(&page.chapters[n].0.chars().take(60).collect::<String>()));
        Some(chapter.into_iter().chain([part]).collect())
    }

    fn jump(&mut self, row: u32) {
        self.moved = Some(Instant::now());
        if row >= self.count() && !(self.how() == Some(How::Page) || self.known.done) {
            // It is not known yet.
            self.wanted = Some((row, 0.0));
            return;
        }
        self.wanted = None;
        match self.how() {
            Some(How::Grid) => self.grid.go(row),
            Some(How::Lines) => {
                self.unfold(row);
                let place = Self::place_of(&self.hidden(), row);
                self.flow.go(place);
            }
            _ => self.flow.go(row),
        }
    }

    /// Opens all that hide a row.
    fn unfold(&mut self, row: u32) {
        let count = self.folds.len();
        self.folds.retain(|from, to| !(*from < row && row <= *to));
        if self.folds.len() != count {
            self.flow.let_go();
        }
    }

    fn show_hit(&mut self, hit: Hit) {
        self.moved = Some(Instant::now());
        match self.how() {
            Some(How::Grid) => {
                self.grid.show_cell((hit.0, hit.1));
                self.grid.pick = None;
            }
            Some(How::Lines) => {
                self.unfold(hit.0);
                let place = Self::place_of(&self.hidden(), hit.0);
                self.flow.show_hit((place, hit.1, hit.2));
            }
            _ => self.flow.show_hit(hit),
        }
    }

    pub fn step_hit(&mut self, on: bool) {
        if let Some(hit) = self.find.step(on) {
            self.show_hit(hit);
        }
    }

    pub fn look_for_words(&mut self) {
        if self.facts.is_some() && self.how() != Some(How::Model) {
            (self.find.open, self.find.focus) = (true, true);
        }
    }

    fn hits_text(&self) -> Option<String> {
        if !self.find.is_asked() {
            return None;
        }
        let done = if self.how() == Some(How::Page) { self.find.is_done(self.count()) } else { self.search.done };
        let count = self.find.hits.len();
        Some(match self.find.place() {
            Some(place) if count >= MOST => format!("{} of more than {count}", place + 1),
            Some(place) => format!("{} of {count}", place + 1),
            None if done => "Not found".into(),
            None => String::new(),
        })
    }

    pub fn zoom(&self) -> f32 {
        self.size / USUAL
    }

    pub fn zoom_by(&mut self, by: f32) {
        self.size = (self.size * by).clamp(SMALLEST, LARGEST);
        if self.is_novel() {
            return self.keep_size();
        }
        // Near the usual size it is that size.
        if (self.size / USUAL - 1.0).abs() < 0.03 && by != 1.0 && (by - 1.0).abs() > 0.05 {
            self.size = USUAL;
        }
    }

    /// It stays for the next book. In a small preview it is only changed for the moment.
    fn keep_size(&self) {
        if self.keeps {
            let size = self.size;
            reading::change(|r| r.size = size);
        }
    }

    pub fn usual_size(&mut self) {
        self.size = USUAL;
        if self.is_novel() {
            self.size = reading::Reading::default().size;
            self.keep_size();
        }
    }

    pub fn wraps(&self) -> bool {
        // Code keeps its lines, and what people write goes on in the next one.
        self.wraps.unwrap_or_else(|| self.facts.as_ref().is_some_and(|f| f.language.is_none()))
    }

    pub fn change_wrap(&mut self) {
        self.wraps = Some(!self.wraps());
    }

    /// As lines, or in the way that is made for its kind.
    pub fn change_how(&mut self) {
        if let Some(facts) = &self.facts
            && let Some(other) = facts.other
        {
            let to = if facts.how == How::Lines { other } else { How::Lines };
            self.anew(|w| w.how = Some(to));
        }
    }

    pub fn arrange(&mut self) {
        if let Some(facts) = &self.facts {
            let to = !facts.arranged;
            self.anew(|w| w.arranged = Some(to));
        }
    }

    pub fn has_choice(&self) -> bool {
        if self.how() == Some(How::Grid) { self.grid.has_choice() } else { self.flow.has_choice() }
    }

    pub fn is_meant(&self) -> bool {
        if self.how() == Some(How::Grid) { self.grid.is_meant } else { self.flow.is_meant }
    }

    pub fn choose_all(&mut self) {
        let count = self.count();
        if count == 0 {
            return;
        }
        match self.how() {
            Some(How::Grid) if self.columns > 0 => self.grid.pick = Some(((0, 0), (count - 1, self.columns - 1))),
            Some(How::Lines) => {
                let last = Self::place_of(&self.hidden(), count - 1);
                self.flow.choose((0, 0), (last, u32::MAX));
            }
            Some(How::Page) => self.flow.choose((0, 0), (count - 1, u32::MAX)),
            _ => {}
        }
    }

    pub fn copy(&mut self) -> bool {
        let Some(facts) = &self.facts else { return false };
        let want = match facts.how {
            How::Page => {
                let (Some((from, to)), Some(page)) = (self.flow.choice(), &self.page) else { return false };
                let mut out = String::new();
                for n in from.0..=to.0.min(page.blocks.len() as u32 - 1) {
                    let letters = leaf::plain(&page.blocks[n as usize]);
                    let end = if n == to.0 { (to.1 as usize).min(letters.len()) } else { letters.len() };
                    let start = if n == from.0 { (from.1 as usize).min(end) } else { 0 };
                    if n > from.0 {
                        out += "\r\n\r\n";
                    }
                    out.extend(letters[start..end].iter());
                }
                self.copied = Some(out);
                return true;
            }
            How::Lines => {
                let Some((from, to)) = self.flow.choice() else { return false };
                let hidden = self.hidden();
                let mut end = Self::row(&hidden, to.0);
                // What is folded in the last line belongs to it when that is chosen to its end.
                let mut letter = to.1;
                if let Some(last) = self.folds.get(&end)
                    && to.1 > 0
                {
                    (end, letter) = (*last, u32::MAX);
                }
                Want::Text { from: (Self::row(&hidden, from.0), from.1), to: (end, letter) }
            }
            How::Grid => {
                let Some((from, to)) = self.grid.choice() else { return false };
                Want::Text { from, to }
            }
            How::Signs | How::Model => return false,
        };
        if let Some(writing) = &self.writing {
            self.copying = true;
            writing.ask(want, true);
        }
        true
    }

    pub fn can_go_back(&self) -> bool {
        !self.came.is_empty()
    }

    pub fn go_back(&mut self) {
        if let Some(place) = self.came.pop() {
            self.flow.go(place.0);
            self.flow.at.1 = place.1;
        }
    }

    fn follow(&mut self, link: &str) {
        if let Some(name) = link.trim().strip_prefix('#') {
            let name = place_name(&from_address(name));
            let place = self.page.as_ref().and_then(|p| p.places.iter().find(|(n, _)| *n == name)).map(|p| p.1);
            return match place {
                Some(place) => {
                    self.came.push(self.flow.at);
                    self.flow.go(place);
                }
                None => self.said = said("This place is not in the page."),
            };
        }
        if self.stays && (link.starts_with(OWN) || address(link).is_some()) {
            self.said = said(parts::STAYS);
            return;
        }
        if link.starts_with(OWN) {
            // It goes to a place that the user chooses, and is not opened from here.
            if self.saving.is_none()
                && let Some(writing) = &self.writing
            {
                self.saving = Some(link.to_owned());
                writing.ask(Want::Part(link.to_owned()), true);
            }
            return;
        }
        if let Some(link) = address(link) {
            std::thread::spawn(move || win::shell_open(&link));
            return;
        }
        let file = self.of.as_ref().and_then(|(file, _)| beside(file, link));
        match file {
            Some(file) if !file.is_file() => self.said = said("The file that this link leads to is not there."),
            Some(file) if crate::viewer::is_shown(&file.to_string_lossy()) => self.leads_to = Some(file),
            _ => self.said = said("This link leads to a program or a file. The Viewer does not open those."),
        }
    }

    // --- Keys ---

    /// True when a key was for the text. `all`: also the ones that move about in a list.
    pub fn keys(&mut self, ctx: &Context, all: bool) -> bool {
        if self.facts.is_none() || self.trouble.is_some() {
            return false;
        }
        const NONE: Modifiers = Modifiers::NONE;
        const CTRL: Modifiers = Modifiers::COMMAND;
        const SHIFT: Modifiers = Modifiers::SHIFT;
        let any = |keys: &[(Modifiers, Key)]| ctx.input_mut(|i| keys.iter().any(|(m, k)| i.consume_key(*m, *k)));
        if self.how() == Some(How::Model) {
            return self.shapes.keys(ctx, all);
        }
        let is_grid = self.how() == Some(How::Grid);
        if is_grid && all && self.grid.keys(ctx, self.known.rows, self.columns) {
            self.moved = Some(Instant::now());
            return true;
        }
        const LINE: f32 = 64.0;
        match () {
            _ if (self.find.open || self.has_choice()) && any(&[(NONE, Key::Escape)]) => {
                if self.find.open {
                    self.find.close();
                } else {
                    self.flow.let_go();
                    self.grid.pick = None;
                }
            }
            _ if any(&[(CTRL, Key::F)]) => self.look_for_words(),
            _ if any(&[(SHIFT, Key::F3)]) => self.step_hit(false),
            _ if any(&[(NONE, Key::F3)]) => if self.find.open { self.step_hit(true) } else { self.look_for_words() },
            _ if any(&[(CTRL, Key::A)]) => self.choose_all(),
            _ if self.has_choice() && ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Copy))) => _ = self.copy(),
            _ if any(&[(CTRL, Key::G)]) => self.number_focus = true,
            _ if any(&[(Modifiers::ALT, Key::Z)]) => self.change_wrap(),
            _ if self.can_go_back() && any(&[(Modifiers::ALT, Key::ArrowLeft), (NONE, Key::Backspace)]) => self.go_back(),
            _ if self.is_novel() && any(&[(CTRL, Key::PageUp)]) => self.step_chapter(false),
            _ if self.is_novel() && any(&[(CTRL, Key::PageDown)]) => self.step_chapter(true),
            _ if any(&[(NONE, Key::PageUp)]) || all && any(&[(SHIFT, Key::Space)]) => self.roll(-self.flow.page(), -self.grid.page()),
            _ if any(&[(NONE, Key::PageDown)]) || all && any(&[(NONE, Key::Space)]) => self.roll(self.flow.page(), self.grid.page()),
            _ if all && any(&[(NONE, Key::ArrowDown)]) => self.roll(LINE, 3.0),
            _ if all && any(&[(NONE, Key::ArrowUp)]) => self.roll(-LINE, -3.0),
            _ if self.how() == Some(How::Signs) && any(&[(NONE, Key::Home), (CTRL, Key::Home)]) => self.signs.to = Some(false),
            _ if self.how() == Some(How::Signs) && any(&[(NONE, Key::End), (CTRL, Key::End)]) => self.signs.to = Some(true),
            _ if any(&[(NONE, Key::Home), (CTRL, Key::Home)]) => self.jump(0),
            _ if any(&[(NONE, Key::End), (CTRL, Key::End)]) => {
                self.moved = Some(Instant::now());
                if is_grid { self.grid.go(u32::MAX) } else { self.flow.go_to_end() }
            }
            _ if any(&[(NONE, Key::Plus), (NONE, Key::Equals), (SHIFT, Key::Plus), (CTRL, Key::Plus), (CTRL, Key::Equals)]) => self.zoom_by(1.1),
            _ if any(&[(NONE, Key::Minus), (CTRL, Key::Minus)]) => self.zoom_by(1.0 / 1.1),
            _ if any(&[(NONE, Key::Num0), (CTRL, Key::Num0)]) => self.usual_size(),
            _ => return false,
        }
        true
    }

    fn roll(&mut self, by: f32, rows: f32) {
        self.moved = Some(Instant::now());
        match self.how() {
            Some(How::Grid) => self.grid.roll(rows),
            Some(How::Signs) => self.signs.roll += if by.abs() > 100.0 || self.flow.page() == by.abs() { self.signs.high * 0.9 * by.signum() } else { by },
            _ => self.flow.roll(by),
        }
    }

    // --- How it looks ---

    /// `wait` before it is read, for a list that somebody only passes by.
    pub fn show(&mut self, ui: &mut Ui, rect: Rect, wait: Duration) {
        let ctx = ui.ctx().clone();
        let tabs = self.sheets.clone().filter(|s| s.0.len() > 1 && self.trouble.is_none() && rect.height() > 120.0);
        let whole = rect;
        let rect = if tabs.is_some() { rect.with_max_y(rect.bottom() - TABS) } else { rect };
        if let Some((names, now)) = tabs
            && let Some(to) = self.show_tabs(ui, whole.with_min_y(rect.bottom()), &names, now)
        {
            self.anew(|w| w.sheet = Some(to));
            self.sheets = Some((names, to));
        }
        if self.of.is_none() {
            return;
        }
        if self.writing.is_none() && self.trouble.is_none() {
            let since = self.since.map_or(wait, |s| s.elapsed());
            if since < wait {
                return ctx.request_repaint_after(wait - since);
            }
            self.begin(&ctx);
        }
        self.arrive(&ctx);
        let Some(how) = self.how().filter(|_| self.trouble.is_none()) else {
            return parts::not_yet(ui, rect, self.trouble.as_ref().map(|t| t.text()), self.since);
        };
        if how == How::Page && self.page.is_none() {
            return parts::not_yet(ui, rect, None, self.since);
        }
        if how == How::Model {
            if self.shapes.known().is_none() {
                return parts::not_yet(ui, rect, None, self.since);
            }
            match self.shapes.show(ui, rect, self.id("model")) {
                Ok(want) => if let (Some(want), Some(writing)) = (want, &self.writing) {
                    writing.ask(want, true);
                },
                Err(()) => self.trouble = Some(Trouble::TooLarge),
            }
            return;
        }
        if !self.is_novel() || reading::get().ground == Ground::Window {
            return self.show_all(ui, rect, how);
        }
        let mut paper = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt("paper"));
        ui::on_paper(reading::get().ground, || {
            ui::color_fields(&mut paper);
            paper.painter().rect_filled(rect, 0.0, ui::c().card);
            self.show_all(&mut paper, rect, how);
        });
    }

    fn show_all(&mut self, ui: &mut Ui, rect: Rect, how: How) {
        let ctx = ui.ctx().clone();
        self.come_back(&ctx);
        self.fresh(ui, rect.width());
        self.look(&ctx);
        let (leads, response) = match how {
            How::Grid => (None, self.show_grid(ui, rect)),
            How::Lines => self.show_lines(ui, rect),
            How::Page => self.show_page(ui, rect),
            How::Signs => (None, self.show_signs(ui, rect)),
            How::Model => return,
        };
        if let Some(done) = *self.saved_as.get() {
            self.saved_as = Later::default();
            self.said = done.and_then(said).or(self.said.take());
        }
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Document, true, tr("Text")));
        if how == How::Grid && self.known.done && self.known.rows == 0 && self.facts.as_ref().is_some_and(|f| f.head.is_none()) {
            ui::centered(ui, rect.center(), "This table is empty.", 13.5, false, ui::c().muted);
        }
        if self.sorting {
            ui.painter().rect_filled(rect, 0.0, ui::c().card.gamma_multiply(0.6));
            ui::spinner_at(ui, rect.center(), 28.0);
        }
        if let Some(text) = self.copied.take() {
            self.said = said(if text.is_empty() { "There is no text in it." } else { "The text is copied" });
            if !text.is_empty() {
                ctx.copy_text(text);
            }
        }
        // Of a file in a mail its name.
        let leads = leads.filter(|l| !l.starts_with('#')).map(|l| match l.strip_prefix(OWN) {
            Some(own) => format!("{} {}", tr("Save the file:"), i18n::whole(own.split_once('/').map_or(own, |n| n.1))),
            None => l,
        });
        parts::tell(ui, rect, leads, &mut self.said);
        if how == How::Signs {
            return;
        }
        self.menu(&response);
        let (id, count) = (self.id("find"), self.hits_text());
        if let Some(on) = parts::find_bar(ui, rect, self.covered, id, &mut self.find, count).step {
            self.step_hit(on);
        }
    }

    /// The names of the tables, below the one that is seen. Tells which of them is wanted.
    fn show_tabs(&mut self, ui: &mut Ui, rect: Rect, names: &[String], now: u32) -> Option<u32> {
        let p = ui::c();
        #[cfg(test)]
        self.tabs.clear();
        ui.painter().rect_filled(rect, 0.0, ui::mix(p.card, p.ink, 0.045));
        ui.painter().hline(rect.x_range(), rect.top(), egui::Stroke::new(1.0, p.line));
        let mut to = None;
        fluent::within(ui, rect.shrink2(vec2(8.0, 0.0)), egui::Layout::top_down(egui::Align::Min), |ui| {
            egui::ScrollArea::horizontal().id_salt(self.id("tabs")).auto_shrink(false).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
                // A wheel turns them too, as there is nothing else to turn here.
                if ui.rect_contains_pointer(rect) {
                    let by = ui.input(|i| i.smooth_scroll_delta().y);
                    ui.scroll_with_delta(vec2(by, 0.0));
                }
                let way = if i18n::rtl() { egui::Layout::right_to_left(egui::Align::Center) } else { egui::Layout::left_to_right(egui::Align::Center) };
                let wide: Vec<_> = names.iter().map(|n| {
                    let short: String = n.chars().take(40).collect();
                    let (g, rtl) = ui::own_way_galley(ui, &short, 12.5, false, p.ink, f32::INFINITY);
                    (g.size().x + 24.0, g, rtl)
                }).collect();
                let all = wide.iter().map(|w| w.0 + 4.0).sum::<f32>().max(ui.available_width());
                ui.allocate_ui_with_layout(vec2(all, rect.height()), way, |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for (n, (wide, g, rtl)) in wide.into_iter().enumerate() {
                        let (field, response) = ui.allocate_exact_size(vec2(wide, rect.height()), Sense::click());
                        let own = n as u32 == now;
                        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, own, &names[n]));
                        #[cfg(test)]
                        self.tabs.push((names[n].clone(), field));
                        let place = field.shrink2(vec2(0.0, 4.0));
                        if own || response.hovered() {
                            ui.painter().rect_filled(place, 5.0, if own { p.card } else { ui::mix(p.card, p.ink, 0.09) });
                        }
                        if own {
                            ui.painter().rect_filled(Rect::from_center_size(pos2(place.center().x, place.bottom() - 1.5), vec2((wide - 24.0).max(8.0), 2.5)), 1.5, p.accent);
                            if self.facts.is_none() {
                                response.scroll_to_me(None);
                            }
                        }
                        let size = g.size();
                        ui::draw_as_is(ui, Rect::from_center_size(place.center(), size), (g, rtl));
                        if response.clicked() && !own {
                            to = Some(n as u32);
                        }
                    }
                });
            });
        });
        to
    }

    /// What was made ready is of no use any more after a change of the size, the colours or the fonts.
    fn fresh(&mut self, ui: &Ui, width: f32) {
        let probe = ui.painter().layout_no_wrap("·".into(), FontId::monospace(self.size), Color32::WHITE);
        let same = self.probe.as_ref().is_some_and(|p| Arc::ptr_eq(p, &probe));
        self.probe = Some(probe);
        let stamp = (self.size.to_bits(), width.to_bits(), ui.ctx().pixels_per_point().to_bits(), ui::c().card, self.wraps());
        if !same || stamp != self.stamp {
            // The same words stay at the edge.
            if self.how() == Some(How::Page) && self.flow.share.is_none()
                && let Some((_, share)) = self.place()
            {
                self.flow.share = Some(share);
            }
            self.stamp = stamp;
            self.items.clear();
        }
        const KEPT: usize = 2500;
        if self.items.len() > KEPT {
            self.items.clear();
        }
    }

    fn come_back(&mut self, ctx: &Context) {
        if let Some(found) = *self.kept.get() {
            self.kept = Later::default();
            self.saved = found;
            if self.moved.is_none() {
                self.wanted = found.or(self.wanted);
            }
        }
        if let Some((row, share)) = self.wanted {
            if row < self.count() {
                self.jump(row);
                if self.how() == Some(How::Page) && share > 0.0 {
                    self.flow.share = Some(share.min(1.0));
                }
            } else if self.known.done || self.how() == Some(How::Page) {
                self.wanted = None;
            }
        }
        const EACH: Duration = Duration::from_secs(2);
        if self.keeps
            && let Some(moved) = self.moved
            && self.place() != self.saved
        {
            if moved.elapsed() > EACH { self.save(false) } else { ctx.request_repaint_after(EACH) }
        }
    }

    /// Goes on with the search for words.
    fn look(&mut self, ctx: &Context) {
        if !self.find.open {
            if !self.search.word.is_empty() {
                self.search = Search::default();
            }
            return;
        }
        let here = self.here();
        self.find.ask(here);
        if self.how() == Some(How::Page) {
            let Some(page) = &self.page else { return };
            if self.find.is_asked() && self.letters.is_empty() {
                self.letters = page.blocks.iter().enumerate().map(|(n, b)| (n as u32, Arc::new(Written::plain(leaf::plain(b))))).collect();
            }
            let count = page.blocks.len() as u32;
            let first = self.find.work(count, &self.letters).1;
            if self.find.is_asked() && !self.find.is_done(count) {
                ctx.request_repaint();
            }
            if first && let Some(hit) = self.find.now {
                self.show_hit(hit);
            }
            return;
        }
        if self.search.word != self.find.word() {
            self.search = Search { word: self.find.word().to_owned(), from: here, next: here, ..Default::default() };
            if let Some(writing) = &self.writing {
                writing.keep(|w| !matches!(w, Want::Find { .. }));
            }
        }
        if !self.search.done && !self.search.waits && self.find.is_asked()
            && let Some(writing) = &self.writing
        {
            self.search.waits = true;
            writing.ask(Want::Find { asked: self.search.word.clone(), from: self.search.next }, false);
        }
    }

    /// Asks for the parts in view, and for those beside them.
    fn ask(&mut self, from: u32, to: u32) {
        let Some(writing) = &self.writing else { return };
        let count = self.known.rows;
        if count == 0 {
            return;
        }
        let last = (count - 1) / PART;
        let (first, end) = (from / PART, (to.max(1) - 1).min(count - 1) / PART);
        let near = first.saturating_sub(1)..=(end + 1).min(last);
        let want = |part: u32| (part * PART, PART);
        // Where somebody scrolled past, nothing is read any more.
        writing.keep(|w| match w {
            Want::Rows { from, .. } | Want::Colours { from, .. } | Want::Cells { from, .. } => near.contains(&(from / PART)),
            _ => true,
        });
        let is_grid = self.how() == Some(How::Grid);
        let has_colours = self.facts.as_ref().is_some_and(|f| f.language.is_some());
        for (part, first_of_all) in [first.saturating_sub(1), end + 1].into_iter().filter(|p| near.contains(p)).map(|p| (p, false)).chain((first..=end).rev().map(|p| (p, true))) {
            let (from, count) = want(part);
            if is_grid {
                if !self.cells.contains_key(&part) {
                    writing.ask(Want::Cells { from, count }, first_of_all);
                }
                continue;
            }
            // The text itself comes before its colours.
            if has_colours && self.rows.contains_key(&part) && !self.colours.contains_key(&part) {
                writing.ask(Want::Colours { from, count }, first_of_all);
            }
            if !self.rows.contains_key(&part) {
                writing.ask(Want::Rows { from, count }, first_of_all);
            }
        }
        const KEPT: usize = 60;
        if self.rows.len() > KEPT {
            self.rows.retain(|p, _| p.abs_diff(first) < 20);
            self.colours.retain(|p, _| p.abs_diff(first) < 20);
        }
        if self.cells.len() > KEPT {
            self.cells.retain(|p, _| p.abs_diff(first) < 20);
        }
    }

    fn line(&self, row: u32) -> Option<&Row> {
        self.rows.get(&(row / PART))?.get((row % PART) as usize)
    }

    fn font(&self) -> FontId {
        // What people write is easier to read in the letters of the program.
        if self.is_prose() { ui::font(self.size, false) } else { FontId::monospace(self.size) }
    }

    fn is_prose(&self) -> bool {
        self.facts.as_ref().is_some_and(|f| f.language.is_none()) && self.of.as_ref().is_some_and(|(file, _)| {
            matches!(crate::viewer::kind::ending(&file.to_string_lossy()).as_str(), "txt" | "text" | "srt" | "vtt" | "lrc" | "sub")
        })
    }

    fn make_line(&self, ui: &Ui, row: u32, width: f32, wraps: bool, prose: bool) -> Option<Arc<Item>> {
        let line = self.line(row)?;
        ui::need(ui.ctx(), &line.text);
        let chars: Vec<char> = line.text.chars().collect();
        let is_code = self.facts.as_ref().is_some_and(|f| f.language.is_some());
        let none = Vec::new();
        let colours = self.colours.get(&(row / PART)).and_then(|c| c.get((row % PART) as usize)).unwrap_or(&none);
        let bits = if is_code { leaf::colored(chars.len(), colours, &self.font()) } else { vec![Bit::new(chars.len() as u32, self.font(), ui::c().ink)] };
        let rtl = !is_code && begins_right(chars.iter().copied());
        let pad = self.size * 0.6;
        let lead = if prose { 1.6 } else { LEAD };
        let laid = set(ui.painter(), &chars, &bits, Way { width: (width - 2.0 * pad).max(40.0), wraps, lead, rtl, place: At::Begin });
        let size = vec2((laid.wide + 2.0 * pad).max(if rtl { width } else { 0.0 }), laid.high);
        let mut out = super::flow::Builder::default();
        out.put(pos2(pad, 0.0), &chars, laid, &[]);
        Some(Arc::new(out.done(size)))
    }

    fn show_lines(&mut self, ui: &mut Ui, rect: Rect) -> (Option<String>, Response) {
        let hidden = self.hidden();
        let folded: u32 = hidden.iter().map(|(from, to)| to - from + 1).sum();
        let count = self.known.rows.saturating_sub(folded);
        let prose = self.is_prose();
        let lead = if prose { 1.6 } else { LEAD };
        // The numbers of the lines. A text to read has none.
        let digits = self.known.lines.max(1).to_string().len().max(2) as f32;
        let beside = if prose { 6.0 } else { (digits * self.size * 0.56 + self.size * 2.2).round() };
        // A little room above the first line.
        let inner = rect.with_min_y(rect.top() + if prose { 14.0 } else { 6.0 });
        ui.painter().rect_filled(rect.with_max_x(rect.left() + if prose { 0.0 } else { beside }), 0.0, ui::mix(ui::c().card, ui::c().ink, 0.025));
        let side = inner.with_max_x(rect.left() + beside);
        let body = inner.with_min_x(side.right());
        let wraps = self.wraps();
        let mut flow = std::mem::take(&mut self.flow);
        let items = RefCell::new(std::mem::take(&mut self.items));
        let (done, response) = {
            let hits = |place: u32| {
                let row = Self::row(&hidden, place);
                self.find.on(row).iter().map(|h| (*h, self.find.now == Some(*h))).collect()
            };
            let label = |place: u32| {
                let row = Self::row(&hidden, place);
                let line = self.line(row).map_or(row, |r| r.line);
                tr(&format!("Line {}", line + 1))
            };
            let view = View { id: self.id("lines"), count, usual: (self.size * lead).round(), hits: &hits, label: &label };
            flow.show(ui, body, &view, |ui, place| {
                let row = Self::row(&hidden, place);
                let known = items.borrow().get(&row).cloned();
                known.or_else(|| {
                    let new = self.make_line(ui, row, body.width(), wraps, prose)?;
                    items.borrow_mut().insert(row, new.clone());
                    Some(new)
                })
            })
        };
        if done.zoom != 1.0 {
            self.zoom_by(done.zoom);
        }
        if flow.at != self.flow.at && (response.hovered() || response.dragged()) {
            self.moved = Some(Instant::now());
        }
        (self.flow, self.items) = (flow, items.into_inner());
        let (first, last) = (done.seen.first().map_or(0, |s| s.0), done.seen.last().map_or(0, |s| s.0));
        if !prose {
            self.numbers(ui, side, &done.seen, &hidden);
        }
        self.ask(Self::row(&hidden, first), Self::row(&hidden, last) + 1);
        if done.seen.iter().any(|s| s.2.is_none()) {
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        }
        (None, response)
    }

    /// The numbers beside the lines, and the arrows to fold what stands further in.
    fn numbers(&mut self, ui: &mut Ui, side: Rect, seen: &[(u32, Rect, Option<Arc<Item>>)], hidden: &[(u32, u32)]) {
        let p = ui::c();
        let response = ui.interact(side, self.id("numbers"), Sense::click());
        let painter = ui.painter_at(side);
        let font = FontId::monospace(self.size * 0.86);
        let pointer = ui.input(|i| i.pointer.hover_pos()).filter(|_| response.hovered());
        let mut fold = None;
        for (place, at, _) in seen {
            let row = Self::row(hidden, *place);
            let Some(line) = self.line(row) else { continue };
            let y = at.top() + self.size * LEAD / 2.0;
            if line.first {
                painter.text(pos2(side.right() - self.size * 1.5, y), egui::Align2::RIGHT_CENTER, line.line + 1, font.clone(), p.muted.gamma_multiply(0.85));
            }
            let is_folded = self.folds.contains_key(&row);
            if is_folded || self.can_fold(row) {
                let field = Rect::from_center_size(pos2(side.right() - self.size * 0.75, y), Vec2::splat(self.size * 1.3));
                let over = pointer.is_some_and(|at| field.contains(at));
                if is_folded || pointer.is_some() {
                    ui::glyph_on(&painter, field.center(), if is_folded { '\u{E76C}' } else { '\u{E70D}' }, self.size * 0.6, if over || is_folded { p.accent } else { p.muted });
                }
                if over {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    fold = Some(row);
                }
                if is_folded {
                    ui.painter_at(at.with_max_x(ui.max_rect().right())).hline(side.right()..=ui.max_rect().right(), at.bottom() - 0.5, egui::Stroke::new(1.0, p.accent.gamma_multiply(0.4)));
                }
            }
        }
        if response.clicked()
            && let Some(row) = fold
        {
            if self.folds.remove(&row).is_some() {
                self.flow.let_go();
            } else if let Some(writing) = &self.writing {
                writing.ask(Want::Fold(row), true);
            }
        }
    }

    /// Something stands further in below it.
    fn can_fold(&self, row: u32) -> bool {
        let Some(own) = self.line(row).filter(|l| l.last && l.text.len() < DEEP).and_then(|l| deep(&l.text)) else { return false };
        (row + 1..row + 6).map_while(|n| self.line(n)).find_map(|l| deep(&l.text)).is_some_and(|d| d > own)
    }

    fn show_signs(&mut self, ui: &mut Ui, rect: Rect) -> Response {
        let response = ui.interact(rect, self.id("letters"), Sense::hover());
        let Some(about) = self.facts.as_ref().and_then(|f| f.office.clone()) else { return response };
        let done = self.signs.show(ui, rect, self.id("signs"), &about, self.size);
        if let Some(sign) = done.copy {
            self.copied = Some(sign.into());
        }
        if let Some(writing) = &self.writing {
            // What was written meanwhile makes the others needless.
            writing.keep(|w| !matches!(w, Want::Set { .. } | Want::Signs { .. }) || done.wants.contains(w));
            for want in done.wants.into_iter().rev() {
                writing.ask(want, true);
            }
        }
        response
    }

    fn show_page(&mut self, ui: &mut Ui, rect: Rect) -> (Option<String>, Response) {
        let Some(page) = self.page.clone() else { return (None, ui.interact(rect, self.id("page"), Sense::hover())) };
        self.pictures(ui.ctx());
        let mut flow = std::mem::take(&mut self.flow);
        let items = RefCell::new(std::mem::take(&mut self.items));
        let pictures = RefCell::new(std::mem::take(&mut self.pictures));
        let size = self.size * 1.07;
        let (done, response) = {
            let hits = |n: u32| self.find.on(n).iter().map(|h| (*h, self.find.now == Some(*h))).collect();
            // The heading that one is under.
            let label = |n: u32| {
                if let Some(chapter) = page.chapters.iter().rfind(|c| c.2 <= n) {
                    return i18n::own_way(&chapter.0.chars().take(40).collect::<String>());
                }
                let head = page.blocks[..=(n as usize).min(page.blocks.len().max(1) - 1)].iter().rev().find_map(|b| match &b.what {
                    What::Head(_, w) => Some(i18n::own_way(&w.text.chars().take(40).collect::<String>())),
                    What::Slide(n, ..) => Some(tr(&format!("Slide {n}"))),
                    _ => None,
                });
                head.unwrap_or_else(|| "…".into())
            };
            let view = View { id: self.id("page"), count: page.blocks.len() as u32, usual: size * 2.4, hits: &hits, label: &label };
            let book = self.is_novel();
            flow.show(ui, rect, &view, |ui, n| {
                let known = items.borrow().get(&n).cloned();
                known.or_else(|| {
                    if let Some(block) = page.blocks.get(n as usize) {
                        ui::need(ui.ctx(), &leaf::plain(block).into_iter().collect::<String>());
                    }
                    let mut pictures = pictures.borrow_mut();
                    let mut leaf = Leaf { painter: ui.painter(), page: &page, width: rect.width(), size, book, picture: &mut |from| pictures.shot(from) };
                    let new = Arc::new(leaf.item(n)?);
                    items.borrow_mut().insert(n, new.clone());
                    Some(new)
                })
            })
        };
        if done.zoom != 1.0 {
            self.zoom_by(done.zoom);
        }
        if flow.at != self.flow.at && (response.hovered() || response.dragged()) {
            self.moved = Some(Instant::now());
        }
        (self.flow, self.items, self.pictures) = (flow, items.into_inner(), pictures.into_inner());
        // Those that have just come into view are begun with the next frame.
        if !self.pictures.busy && !self.pictures.wanted.is_empty() {
            ui.ctx().request_repaint();
        }
        let painter = ui.painter_at(rect);
        self.pictures.drawn += 1;
        for (_, at, item) in &done.seen {
            for (field, which) in item.iter().flat_map(|i| &i.pictures) {
                self.pictures.draw(&painter, field.translate(at.min.to_vec2()), *which);
            }
        }
        if page.blocks.is_empty() {
            ui::centered(ui, rect.center(), "There is no text in it.", 13.5, false, ui::c().muted);
        }
        if let Some(link) = done.follow {
            self.follow(&link);
        }
        (done.leads, response)
    }

    /// Reads the pictures in view, one after the other.
    fn pictures(&mut self, ctx: &Context) {
        let some = &mut self.pictures;
        if some.busy
            && let Some((from, read)) = some.reading.get().clone()
        {
            (some.reading, some.busy) = (Later::default(), false);
            let shot = match read {
                Some((image, [w, h])) => {
                    let texture = Some(ctx.load_texture("in page", image, TextureOptions::LINEAR));
                    let seen = some.drawn;
                    let at = some.all.iter().position(|h| h.from == from).unwrap_or(some.all.len());
                    let held = Held { from: from.clone(), texture, seen };
                    if at == some.all.len() { some.all.push(held) } else { some.all[at] = held }
                    some.let_go();
                    Shot::Here(at, vec2(w as f32, h as f32))
                }
                None => Shot::Missing,
            };
            // One that comes back has its place already.
            if some.known.insert(from, shot) != Some(shot) {
                self.items.clear();
            }
        }
        if let Some((from, bytes)) = some.bytes.take()
            && some.asked.take().as_ref() == Some(&from)
        {
            some.reading.look(ctx, move || {
                let read = worker::once_of(&bytes, &from, 1600).ok().map(|(head, image)| (image, head.full));
                Some((from, read))
            });
        }
        // Those of a web page lie beside it, unless their name says that they are in it.
        let is_site = self.facts.as_ref().and_then(|f| f.office.as_ref()).is_none_or(|o| matches!(o.sort, Sort::Site | Sort::Mail));
        if !some.busy
            && let Some(from) = some.wanted.pop_if(|f| f.starts_with(OWN) || !is_site && !is_web(f))
        {
            (some.busy, some.asked) = (true, Some(from.clone()));
            if let Some(writing) = &self.writing {
                writing.ask(Want::Part(from), false);
            }
        }
        if !some.busy
            && let Some(from) = some.wanted.pop()
            && let Some((file, _)) = &self.of
        {
            some.busy = true;
            let file = beside(file, &from);
            some.reading.look(ctx, move || {
                let read = if is_web(&from) { fetch_picture(from.trim()) } else { file.and_then(|f| read_picture(&f)) };
                Some((from, read))
            });
        }
    }

    pub fn has_web_pictures(&self) -> bool {
        self.pictures.any_web && !self.pictures.web
    }

    pub fn fetch_pictures(&mut self) {
        self.pictures.web = true;
        self.pictures.known.retain(|_, s| *s != Shot::Web);
        self.items.clear();
    }

    fn show_grid(&mut self, ui: &mut Ui, rect: Rect) -> Response {
        let mut grid = std::mem::take(&mut self.grid);
        let before = grid.first();
        let head = self.facts.as_ref().and_then(|f| f.head.as_deref());
        let office = self.facts.as_ref().and_then(|f| f.office.as_ref());
        let row = |n: u32| self.cells.get(&(n / PART))?.get((n % PART) as usize);
        let sheet = grid::Sheet { id: self.id("table"), rows: self.known.rows, columns: self.columns, head, size: self.size * 0.95, row: &row, hits: &|n| self.find.on(n), now: self.find.now, sorts: true, letters: office.is_some(), rtl: office.and_then(|o| o.rtl) };
        let cell = grid.pick.filter(|(a, b)| a == b).and_then(|(a, _)| row(a.0)?.1.get(a.1 as usize)).filter(|t| t.chars().count() > 24 || t.contains('\n')).cloned();
        // What does not fit in a cell is seen as a whole below.
        let below = if cell.is_some() { (rect.height() * 0.3).min(self.size * 7.0) } else { 0.0 };
        let (done, response) = grid.show(ui, rect.with_max_y(rect.bottom() - below), &sheet);
        if let Some(text) = cell {
            let p = ui::c();
            let field = rect.with_min_y(rect.bottom() - below);
            ui.painter().rect_filled(field, 0.0, ui::mix(p.card, p.ink, 0.03));
            ui.painter().hline(field.x_range(), field.top(), egui::Stroke::new(1.0, p.line));
            fluent::within(ui, field.shrink2(vec2(12.0, 8.0)), egui::Layout::top_down(egui::Align::Min), |ui| {
                egui::ScrollArea::vertical().id_salt("whole cell").auto_shrink(false).show(ui, |ui| {
                    let shown: String = text.chars().take(20_000).collect();
                    let (g, rtl) = ui::own_way_galley(ui, &shown, self.size * 0.95, false, p.ink, ui.available_width() - 14.0);
                    let (at, _) = ui.allocate_exact_size(vec2(ui.available_width() - 14.0, g.size().y), Sense::hover());
                    ui::draw_as_is(ui, at, (g, rtl));
                });
            });
        }
        self.grid = grid;
        if self.grid.first() != before {
            self.moved = Some(Instant::now());
        }
        if done.zoom != 1.0 {
            self.zoom_by(done.zoom);
        }
        if let (Some(sort), Some(writing)) = (done.sort, &self.writing)
            && !self.sorting
        {
            self.sorting = true;
            self.find.close();
            self.grid.pick = None;
            writing.ask(Want::Sort(sort), true);
        }
        self.ask(done.seen.start, done.seen.end);
        response
    }

    fn menu(&mut self, response: &Response) {
        let chosen = self.has_choice();
        egui::Popup::context_menu(response).show(|ui| {
            ui.set_width(220.0);
            ui.spacing_mut().item_spacing.y = 2.0;
            ui::in_theme(|| {
                let mut item = |sign, text: &str| fluent::item(ui, sign, &Words::ours(text));
                if chosen && item(Some('\u{E8C8}'), "Copy (Ctrl+C)") {
                    self.copy();
                }
                if item(Some('\u{E8B3}'), "Choose all (Ctrl+A)") {
                    self.choose_all();
                }
            });
        });
    }

    // --- What the bar above it has ---

    /// The number of the line, which can be typed in, and how many there are.
    pub fn line_field(&mut self, ui: &mut Ui) {
        let count = match self.how() {
            Some(How::Lines) => self.known.lines,
            Some(How::Grid) => self.known.rows,
            _ => return,
        };
        let here = self.here();
        let here = if self.how() == Some(How::Lines) { self.line(here).map_or(0, |r| r.line) } else { here };
        // Excel counts the names as a row, too.
        let above = u32::from(self.facts.as_ref().is_some_and(|f| f.office.is_some() && f.head.is_some()));
        let count = count.saturating_add(above);
        let id = self.id("line");
        let known = if self.known.done { format!("of {count}") } else { format!("of more than {count}") };
        let hint = if self.how() == Some(How::Lines) { "Go to a line (Ctrl+G)" } else { "Go to a row (Ctrl+G)" };
        let wide = 44.0 + 7.0 * (count.max(1).ilog10() as f32 - 3.0).max(0.0);
        if let Some(to) = parts::number_field(ui, id, &mut self.number, &mut self.number_focus, here + 1 + above, &known, hint, wide) {
            let to = to.max(1 + above) - 1 - above;
            match (self.how(), &self.writing) {
                (Some(How::Lines), Some(writing)) => writing.ask(Want::Line(to), true),
                _ => self.jump(to.min(count.max(1) - 1)),
            }
        }
    }

    /// The headings of a page, to go to one of them.
    pub fn headings(&mut self, ui: &mut Ui) {
        let Some(page) = self.page.clone() else { return };
        if !page.chapters.is_empty() {
            return self.chapters(ui, &page);
        }
        let heads: Vec<(u32, u8, String)> = page.blocks.iter().enumerate().filter_map(|(n, b)| match &b.what {
            What::Head(level, w) => Some((n as u32, *level, w.text.chars().take(80).collect())),
            What::Slide(number, _, w) if w.is_blank() => Some((n as u32, 1, tr(&format!("Slide {number}")))),
            What::Slide(number, _, w) => Some((n as u32, 1, format!("{number}. {}", w.text.chars().take(80).collect::<String>()))),
            _ => None,
        }).collect();
        if heads.is_empty() {
            return;
        }
        let is_slides = self.facts.as_ref().and_then(|f| f.office.as_ref()).is_some_and(|o| o.sort == Sort::Slides);
        let button = fluent::icon_button(ui, '\u{E8FD}', if is_slides { "Slides" } else { "Headings" }, false);
        fluent::menu(&button, false, |ui| {
            ui.set_width(300.0);
            egui::ScrollArea::vertical().max_height(460.0).show(ui, |ui| {
                for (n, level, text) in heads.iter().take(600) {
                    if fluent::item_below(ui, None, &Words::Name(i18n::own_way(text)), level.saturating_sub(1).min(4)) {
                        self.came.push(self.flow.at);
                        self.jump(*n);
                    }
                }
            });
        });
    }

    /// Those of a book. The one where one is has a mark, and is in view when the list opens.
    fn chapters(&mut self, ui: &mut Ui, page: &Page) {
        let now = self.chapter();
        let button = fluent::icon_button(ui, '\u{E8FD}', "Chapters", false);
        ui.data_mut(|d| d.insert_temp(egui::Id::unique("the button of chapters"), egui::Popup::default_response_id(&button)));
        fluent::menu(&button, false, |ui| {
            ui.set_width(320.0);
            let frame = ui.ctx().cumulative_pass_nr();
            let opens = std::mem::replace(&mut self.listed, frame) + 2 < frame;
            egui::ScrollArea::vertical().max_height(460.0).show(ui, |ui| {
                for (n, (text, deep, to)) in page.chapters.iter().enumerate().take(3000) {
                    let top = ui.next_widget_position();
                    if fluent::item_below(ui, Some(if now == Some(n) { '\u{E73E}' } else { ' ' }), &Words::Name(i18n::own_way(text)), *deep.min(&5)) {
                        self.came.push(self.flow.at);
                        self.jump(*to);
                    }
                    if opens && now == Some(n) {
                        ui.scroll_to_rect(Rect::from_min_size(top, vec2(1.0, 34.0)), Some(egui::Align::Center));
                    }
                }
            });
        });
    }

    /// The paper that a book is read on.
    pub fn ground_menu(&mut self, ui: &mut Ui) {
        if !self.is_novel() {
            return;
        }
        let button = fluent::icon_button(ui, '\u{E790}', "The colours of the page", false);
        fluent::menu(&button, false, |ui| {
            ui.set_width(200.0);
            let now = reading::get().ground;
            for (ground, name) in [(Ground::Window, "As the window"), (Ground::Light, "Light"), (Ground::Sepia, "Sepia"), (Ground::Dark, "Dark")] {
                if fluent::item(ui, Some(if ground == now { '\u{E73E}' } else { ' ' }), &Words::ours(name)) {
                    reading::change(|r| r.ground = ground);
                }
            }
        });
    }

    /// In which letters it was written, which can be changed when the guess was wrong.
    pub fn letters_menu(&mut self, ui: &mut Ui) {
        let Some(facts) = self.facts.clone() else { return };
        let button = fluent::icon_button(ui, '\u{E8C1}', "How the letters are written", false);
        fluent::menu(&button, false, |ui| {
            ui.set_width(270.0);
            egui::ScrollArea::vertical().max_height(460.0).show(ui, |ui| {
                for (name, label) in CODINGS {
                    let sign = (name == facts.coding).then_some('\u{E73E}');
                    if fluent::item(ui, sign, &Words::ours(label)) && name != facts.coding {
                        self.anew(|w| w.coding = Some(name.to_owned()));
                    }
                }
            });
        });
    }

    /// What is known of it, as names and values that are ready to be shown.
    pub fn known_of(&self) -> Vec<(&'static str, String)> {
        let Some(facts) = &self.facts else { return Vec::new() };
        let number = |n: u32| i18n::numerals(&if self.known.done { n.to_string() } else { format!("{n}+") });
        if let Some(office) = &facts.office {
            let name = tr(match office.sort { Sort::Words => "Document", Sort::Tables => "Workbook", Sort::Slides => "Slides", Sort::Novel => "Book", Sort::Site => "Web page", Sort::Mail => "Mail", Sort::Font => "Font", Sort::Base => "Database" });
            let mut all = vec![("Kind", format!("{name} ({})", tr(&office.format)))];
            // Those of a mail stand above its text.
            all.extend([("Title", &office.title), ("Author", &office.author)].into_iter().filter(|f| office.sort != Sort::Mail && !f.1.trim().is_empty()).map(|(name, text)| (name, i18n::own_way(text))));
            let count = |n: usize| i18n::numerals(&n.to_string());
            match office.sort {
                Sort::Slides => all.push(("Slides", count(office.slides as usize))),
                Sort::Tables => {
                    if office.sheets.len() > 1 {
                        all.push(("Tables", count(office.sheets.len())));
                    }
                    if office.hidden > 0 {
                        all.push(("Hidden tables", count(office.hidden as usize)));
                    }
                    all.extend([("Rows", number(self.known.rows + u32::from(facts.head.is_some()))), ("Columns", number(self.columns))]);
                }
                Sort::Novel => if let Some(chapters) = self.page.as_ref().map(|p| p.chapters.len()).filter(|n| *n > 0) {
                    all.push(("Chapters", count(chapters)));
                },
                Sort::Site => {
                    let label = CODINGS.iter().find(|c| c.0 == facts.coding).map_or(facts.coding.as_str(), |c| c.1);
                    all.push(("Letters", tr(label)));
                }
                Sort::Font => if let Some(letters) = &office.letters {
                    let own = |text: &str| i18n::own_way(text);
                    all.extend([("Style", own(&letters.style)), ("Signs", count(letters.signs as usize)), ("Version", own(&letters.version)), ("Can change", own(&letters.axes.join("\n"))), ("License", own(&letters.license))]);
                    if office.sheets.len() > 1 {
                        all.push(("Fonts", count(office.sheets.len())));
                    }
                },
                Sort::Base => {
                    all.push(("Tables", count(office.sheets.len())));
                    if office.hidden > 0 {
                        all.push(("Views", count(office.hidden as usize)));
                    }
                    all.extend([("Rows", number(self.known.rows)), ("Columns", number(self.columns))]);
                }
                Sort::Words | Sort::Mail => {}
            }
            return all;
        }
        if facts.how == How::Model {
            let known = self.shapes.known().cloned().unwrap_or_default();
            let mut all = vec![("Kind", format!("{} ({})", tr("3D model"), known.format))];
            all.extend([("Title", i18n::own_way(known.title.trim())), ("Author", i18n::own_way(known.author.trim()))].into_iter().filter(|f| !f.1.is_empty()));
            all.extend(self.shapes.size_text().map(|s| ("Measures", s)));
            all.extend([("Triangles", known.triangles), ("Corners", known.points)].into_iter().filter(|n| n.1 > 0).map(|(name, n)| (name, i18n::numerals(&n.to_string()))));
            return all;
        }
        let kind = match (facts.other, &facts.language) {
            (Some(How::Grid), _) => tr("Table"),
            (Some(How::Page), None) => "Markdown".into(),
            (Some(How::Model), _) => tr("3D model"),
            (_, Some(language)) => language.clone(),
            _ => tr("Text"),
        };
        let mut all = vec![("Kind", kind)];
        match facts.how {
            How::Lines => all.push(("Lines", number(self.known.lines))),
            How::Grid => all.extend([("Rows", number(self.known.rows)), ("Columns", number(self.columns))]),
            How::Page | How::Signs | How::Model => {}
        }
        let label = CODINGS.iter().find(|c| c.0 == facts.coding).map_or(facts.coding.as_str(), |c| c.1);
        all.push(("Letters", tr(label)));
        all.push(("Ends of lines", tr(&facts.ends)));
        all
    }

    // --- For the picture tour and the tests ---

    pub fn tour(&mut self, words: &str) {
        self.look_for_words();
        (self.find.typed, self.find.focus) = (words.into(), false);
    }

    /// For the picture tour: the second chapter, and the list of all.
    pub fn tour_chapters(&mut self, ctx: &Context) {
        if self.is_novel() {
            self.step_chapter(true);
        }
        if let Some(id) = ctx.data(|d| d.get_temp(egui::Id::unique("the button of chapters"))) {
            egui::Popup::open_id(ctx, id);
        }
    }

    #[cfg(test)]
    pub fn place_now(&self) -> Option<Place> {
        self.place()
    }

    #[cfg(test)]
    pub fn signs(&self) -> &Signs {
        &self.signs
    }

    #[cfg(test)]
    pub fn own_field(&self) -> egui::Id {
        self.id("signs").with("own")
    }

    /// The letters of one part of a page.
    #[cfg(test)]
    pub fn words_of(&self, row: u32) -> String {
        self.page().and_then(|p| p.blocks.get(row as usize)).map(|b| leaf::plain(b).into_iter().collect()).unwrap_or_default()
    }

    /// Which file of a mail is on its way to be saved.
    #[cfg(test)]
    pub fn saves(&self) -> Option<&str> {
        self.saving.as_deref()
    }

    #[cfg(test)]
    pub fn told(&self) -> Option<&str> {
        self.said.as_ref().map(|s| s.0.as_str())
    }

    #[cfg(test)]
    pub fn first_row(&self) -> u32 {
        self.here()
    }

    #[cfg(test)]
    pub fn rows_known(&self) -> u32 {
        self.known.rows
    }

    /// Where a letter of an item is in the window.
    #[cfg(test)]
    pub fn on_screen(&self, place: u32, letter: u32) -> Option<egui::Pos2> {
        let mut top = self.flow.corner.y - self.flow.at.1;
        let hidden = self.hidden();
        let key = |n: u32| if self.how() == Some(How::Lines) { Self::row(&hidden, n) } else { n };
        for n in self.flow.at.0..place {
            top += self.items.get(&key(n))?.size.y;
        }
        let item = self.items.get(&key(place))?;
        let field = *item.written.fields(letter, letter + 1).first()?;
        Some(pos2(self.flow.corner.x - self.flow.aside, top) + field.center().to_vec2() * item.size)
    }

    #[cfg(test)]
    pub fn cell_at(&self, cell: grid::Cell) -> Option<Rect> {
        self.grid.places.iter().find(|p| p.0 == cell).map(|p| p.1)
    }

    #[cfg(test)]
    pub fn cell_text(&self, cell: grid::Cell) -> Option<&str> {
        self.cells.get(&(cell.0 / PART))?.get((cell.0 % PART) as usize)?.1.get(cell.1 as usize).map(String::as_str)
    }

    #[cfg(test)]
    pub fn folded(&self) -> usize {
        self.folds.len()
    }

    /// How many pictures of a page are there.
    #[cfg(test)]
    pub fn pictures_here(&self) -> usize {
        self.pictures.all.iter().filter(|h| h.texture.is_some()).count()
    }

    #[cfg(test)]
    pub fn page(&self) -> Option<&Page> {
        self.page.as_deref()
    }

    /// The colours that the letters of a row have.
    #[cfg(test)]
    pub fn colours_of(&self, row: u32) -> usize {
        self.colours.get(&(row / PART)).and_then(|c| c.get((row % PART) as usize)).map_or(0, |c| c.iter().map(|c| c.1 as u8).collect::<std::collections::HashSet<_>>().len())
    }
}

impl Pictures {
    /// Pictures at the size of the screen, a good hundred of them.
    const MOST: usize = 512 << 20;

    fn draw(&mut self, painter: &egui::Painter, field: Rect, which: usize) {
        let now = self.drawn;
        let Some(held) = self.all.get_mut(which) else { return };
        held.seen = now;
        match &held.texture {
            Some(texture) => _ = painter.image(texture.id(), field, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE),
            // It was let go, and is read once more.
            None => {
                painter.rect_filled(field, 4.0, ui::mix(ui::c().card, ui::c().ink, 0.05));
                if !self.wanted.contains(&held.from) && !self.busy {
                    self.wanted.push(held.from.clone());
                    painter.ctx().request_repaint();
                }
            }
        }
    }

    /// Lets go of those that were not seen for the longest time, when all together are too large.
    fn let_go(&mut self) {
        let size = |h: &Held| h.texture.as_ref().map_or(0, |t| t.byte_size());
        while self.all.iter().map(size).sum::<usize>() > Self::MOST {
            let oldest = self.all.iter_mut().filter(|h| h.texture.is_some() && h.seen + 1 < self.drawn).min_by_key(|h| h.seen);
            match oldest {
                Some(held) => held.texture = None,
                None => break,
            }
        }
    }

    fn shot(&mut self, from: &str) -> Shot {
        if let Some(shot) = self.known.get(from) {
            return *shot;
        }
        let shot = if is_web(from) && !self.web {
            self.any_web = true;
            Shot::Web
        } else {
            self.wanted.push(from.to_owned());
            Shot::Coming
        };
        self.known.insert(from.to_owned(), shot);
        shot
    }
}

impl Drop for Texts {
    fn drop(&mut self) {
        self.save(true);
    }
}

fn said(text: &str) -> Option<(String, Instant)> {
    Some((text.to_owned(), Instant::now()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_files_beside_a_page_are_meant() {
        let file = Path::new(r"C:\notes\page.md");
        let of = |link: &str| beside(file, link).map(|p| p.to_string_lossy().into_owned());
        assert_eq!(of("a%20b/c.png?raw=1").as_deref(), Some(r"C:\notes\a b\c.png"));
        assert_eq!(of("../other.md#part").as_deref(), Some(r"C:\notes\..\other.md"));
        for bad in ["", "#a", "/etc/a.png", r"\\server\a.png", "//server/a.png", "file:///C:/a.png", "C:/a.png", "%5C%5Cserver/a.png", "a.png%00", "a.txt:b"] {
            assert_eq!(of(bad), None, "{bad}");
        }
        assert!(is_web(" HTTPS://example.org/a.png") && !is_web("httpsa.png"));
    }

    #[test]
    fn folded_rows_are_counted_out() {
        let mut texts = Texts::default();
        texts.folds.extend([(3, 5), (4, 5), (8, 8 + 10)]);
        let hidden = texts.hidden();
        assert_eq!(hidden, [(4, 5), (9, 18)]);
        for (place, row) in [(0, 0), (3, 3), (4, 6), (6, 8), (7, 19)] {
            assert_eq!((Texts::row(&hidden, place), Texts::place_of(&hidden, row)), (row, place));
        }
        texts.unfold(5);
        assert_eq!(texts.hidden(), [(9, 18)]);
    }
}
