//! The pages of a PDF below each other, which can be read, searched and copied from. The Viewer, the preview beside a
//! list and the quick look all show it with this. Nothing here changes a file, and nothing in a file starts anything.

use super::choose::{Caret, Written, address, turned, turned_size};
use super::find::{Find, Hit, MOST};
use super::parts;
use super::side::Side;
use crate::fluent::{self, Words};
use crate::i18n::{self, tr};
use crate::job::Later;
use crate::viewer::kept::{self, Place};
use crate::viewer::paper::{Answer, Paper};
use crate::viewer::pdf::{Lead, Plan};
use crate::viewer::worker::Want;
use crate::viewer::Trouble;
use crate::{ui, win};
use eframe::egui::{self, Color32, Context, CursorIcon, Key, Margin, Mesh, Modifiers, Pos2, Rect, Response, Sense, Shadow, Stroke, StrokeKind, TextEdit, TextureHandle, TextureOptions, Ui, Vec2, epaint::Vertex, pos2, vec2};
use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// Points of the screen for one of the page when it is as large as on paper.
const PAPER: f64 = 96.0 / 72.0;
/// Between two pages, and around all of them.
const GAP: f64 = 12.0;
const EDGE: f64 = 14.0;
const SMALLEST: f64 = 0.1 * PAPER;
const LARGEST: f64 = 10.0 * PAPER;
/// A page is drawn as a whole up to this many points, and beyond that only what is in view.
const WHOLE: f32 = 2600.0;
/// As long as something still changes, nothing is drawn for it.
const REST: Duration = Duration::from_millis(130);

#[derive(Clone, Copy, Debug, PartialEq, Default)]
enum Size {
    /// Nobody has said it: a comic is seen page by page, and all else is wide.
    #[default]
    Usual,
    /// As wide as fits, but no larger than is good to read.
    Wide,
    /// So that a whole page is in view.
    Page,
    By(f64),
}

/// How the pages lie, in points of the page.
#[derive(Default)]
struct Rows {
    /// How high all pages before each one are, and all together at the end.
    above: Vec<f64>,
    /// The usual width and height, and the largest width.
    usual: [f64; 2],
    widest: f64,
}

impl Rows {
    fn new(pages: &[[f32; 2]], turns: u8) -> Self {
        let sizes: Vec<Vec2> = pages.iter().map(|p| turned_size(vec2(p[0], p[1]), turns)).collect();
        let mut sum = 0.0;
        let mut above = vec![0.0];
        above.extend(sizes.iter().map(|s| {
            sum += f64::from(s.y);
            sum
        }));
        // One page that is folded out does not make all others small.
        let middle = |of: fn(&Vec2) -> f32| {
            let mut all: Vec<f32> = sizes.iter().map(of).collect();
            all.sort_by(f32::total_cmp);
            all.get(all.len() / 2).copied().unwrap_or(595.0).into()
        };
        let widest = sizes.iter().fold(0.0f32, |w, s| w.max(s.x)).into();
        Self { usual: [middle(|s| s.x), middle(|s| s.y)], above, widest }
    }

    fn count(&self) -> usize {
        self.above.len().saturating_sub(1)
    }

    fn top(&self, page: usize, zoom: f64) -> f64 {
        EDGE + self.above[page.min(self.count())] * zoom + page as f64 * GAP
    }

    fn high(&self, page: usize, zoom: f64) -> f64 {
        (self.above[page + 1] - self.above[page]) * zoom
    }

    fn all(&self, zoom: f64) -> f64 {
        2.0 * EDGE + self.above[self.count()] * zoom + self.count().saturating_sub(1) as f64 * GAP
    }

    /// The page at a height, or the one before the gap that is there.
    fn at(&self, y: f64, zoom: f64) -> usize {
        let (mut low, mut high) = (0, self.count().saturating_sub(1));
        while low < high {
            let middle = (low + high).div_ceil(2);
            if self.top(middle, zoom) <= y { low = middle } else { high = middle - 1 }
        }
        low
    }

    /// The same as a page and a share of it, which stays right when the size changes.
    fn place(&self, y: f64, zoom: f64) -> (usize, f64) {
        let page = self.at(y, zoom);
        (page, (y - self.top(page, zoom)) / self.high(page, zoom).max(0.001))
    }

    fn height(&self, (page, share): (usize, f64), zoom: f64) -> f64 {
        self.top(page, zoom) + share * self.high(page, zoom)
    }
}

struct Piece {
    whole: [u32; 2],
    part: [u32; 4],
    texture: TextureHandle,
}

#[derive(Default)]
struct Drawn {
    all: Option<Piece>,
    /// What is in view of a page that is too large to be drawn as a whole.
    sharp: Option<Piece>,
}

/// One page as it is on the screen now.
#[derive(Clone, Copy)]
pub(super) struct Seen {
    pub page: u32,
    pub rect: Rect,
    /// As it is without being turned, in points of the page.
    pub size: Vec2,
    pub turns: u8,
}

impl Seen {
    fn screen(&self, at: Pos2) -> Pos2 {
        let at = turned(at, self.turns);
        self.rect.min + at.to_vec2() * self.rect.size()
    }

    fn field(&self, r: Rect) -> Rect {
        Rect::from_two_pos(self.screen(r.min), self.screen(r.max))
    }

    fn share(&self, at: Pos2) -> Pos2 {
        turned(((at - self.rect.min) / self.rect.size()).to_pos2(), 4 - self.turns)
    }
}

#[derive(Default)]
struct Pick {
    from: Caret,
    to: Caret,
}

impl Pick {
    fn both(&self) -> (Caret, Caret) {
        (self.from.min(self.to), self.from.max(self.to))
    }
}

/// Each view has a number of its own, as several may be in one window.
struct Whose(u64);

impl Default for Whose {
    fn default() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self(NEXT.fetch_add(1, Relaxed))
    }
}

/// Text on its way to the clipboard.
struct Copying {
    from: Caret,
    to: Caret,
    /// The page that is still missing, and the text of those before it.
    next: u32,
    text: String,
}

/// So many pages are read ahead for it.
const COPIED: u32 = 40;

#[derive(Default)]
struct Lock {
    typed: String,
    /// This one was not right.
    wrong: bool,
    focus: bool,
}

#[derive(Default)]
pub struct Sheets {
    whose: Whose,
    of: Option<(PathBuf, u64)>,
    since: Option<Instant>,
    paper: Option<Paper>,
    password: String,
    lock: Lock,
    trouble: Option<Trouble>,
    /// It was there and is not any more.
    gone: Option<Trouble>,
    pub(super) plan: Option<Plan>,
    rows: Rows,
    size: Size,
    turns: u8,
    /// How large it was drawn last, and since when.
    zoom: f64,
    rested: Option<Instant>,
    /// The upper edge of the view, and how far its middle is from that of the pages.
    down: f64,
    aside: f64,
    /// How high and wide the view is, and points of the screen in one of the window.
    room: Vec2,
    #[cfg(test)]
    corner: Pos2,
    scale: f32,
    pages: HashMap<u32, Drawn>,
    pub(super) small: HashMap<u32, TextureHandle>,
    /// How long the side of a small page is, in points of the screen.
    pub(super) small_side: u32,
    pub(super) small_wanted: Vec<u32>,
    /// Pages that are to be read for the search.
    words_wanted: Vec<u32>,
    bad: HashMap<u32, Trouble>,
    waits: HashMap<u32, Instant>,
    written: HashMap<u32, Arc<Written>>,
    pick: Option<Pick>,
    /// The pointer went down on text, and its button is still held.
    picking: bool,
    /// The last click was on the pages, so that Ctrl+C means the text and not the file.
    pub is_meant: bool,
    /// The number of a page that is being typed.
    number: String,
    /// The field for it is to be typed in.
    number_focus: bool,
    /// It is copied once all pages of it are read.
    copying: Option<Copying>,
    pub find: Find,
    /// A place that was found, to be shown once its page is read again.
    found: Option<Hit>,
    pub side: Side,
    /// Where the reader was before a link was followed.
    came: Vec<(usize, f64)>,
    /// The bar at the side is held, and where.
    held: Option<f32>,
    moved: Option<Instant>,
    said: Option<(String, Instant)>,
    /// Where the link under the pointer leads.
    leads: Option<String>,
    /// The place is kept for the next time.
    pub keeps: bool,
    /// Links to the web are not opened from here, see `Texts::stays`.
    pub stays: bool,
    /// So much of the upper edge is covered by something else.
    pub covered: f32,
    known: Later<Option<Option<Place>>>,
    saved: Option<Place>,
}

impl Sheets {
    // --- The file ---

    pub fn open(&mut self, file: &Path, time: u64) {
        if self.of.as_ref().is_some_and(|o| o.0 == file && o.1 == time) {
            return;
        }
        self.close();
        self.of = Some((file.into(), time));
        self.since = Some(Instant::now());
    }

    /// Shows nothing any more. How it is looked at stays for the next one.
    pub fn close(&mut self) {
        self.save(false);
        let mut next = Self::default();
        (next.keeps, next.stays, next.side) = (self.keeps, self.stays, self.side.again());
        if self.size == Size::Page {
            next.size = Size::Page;
        }
        *self = next;
    }

    pub(super) fn whose(&self) -> u64 {
        self.whose.0
    }

    pub(super) fn turns(&self) -> u8 {
        self.turns
    }

    pub fn file(&self) -> Option<&Path> {
        Some(&self.of.as_ref()?.0)
    }

    pub fn trouble(&self) -> Option<&Trouble> {
        self.trouble.as_ref()
    }

    pub fn plan(&self) -> Option<&Plan> {
        self.plan.as_ref()
    }

    /// All that is in view is there.
    #[cfg(test)]
    pub fn is_ready(&self) -> bool {
        self.trouble.is_some() || self.plan.is_some() && self.waits.is_empty() && !self.pages.is_empty()
    }

    /// Something is being typed in it, so keys are letters.
    pub fn is_typing(&self, ctx: &Context) -> bool {
        self.of.is_some() && ctx.memory(|m| m.focused()).is_some_and(|f| ["password", "find", "page"].iter().any(|w| self.id(w) == f))
    }

    fn id(&self, what: &str) -> egui::Id {
        egui::Id::unique(("sheets", what, self.whose.0))
    }

    fn begin(&mut self, ctx: &Context) {
        let Some((file, _)) = &self.of else { return };
        if self.keeps && self.moved.is_none() {
            let file = file.clone();
            self.known.look(ctx, move || Some(kept::find(&file)));
        }
        let wake = ctx.clone();
        self.paper = Some(Paper::open(file.clone(), self.password.clone(), move || wake.request_repaint()));
    }

    fn arrive(&mut self, ctx: &Context) {
        let Some(paper) = &self.paper else { return };
        for answer in paper.take() {
            match answer {
                Answer::Plan(Ok(plan)) => {
                    let again = self.plan.is_some();
                    self.rows = Rows::new(&plan.pages, self.turns);
                    self.pages.clear();
                    self.small.clear();
                    self.written.clear();
                    self.bad.clear();
                    (self.pick, self.copying) = (None, None);
                    self.find.close();
                    self.side.begin(&plan);
                    self.plan = Some(plan);
                    self.trouble = None;
                    self.lock = Lock::default();
                    if again {
                        // The one who told of it has ended.
                        self.paper = None;
                        return self.begin_again(ctx);
                    }
                }
                Answer::Plan(Err(Trouble::Locked)) => {
                    self.lock = Lock { wrong: !self.password.is_empty(), focus: self.keeps || !self.password.is_empty(), typed: String::new() };
                    self.trouble = Some(Trouble::Locked);
                    self.paper = None;
                    return;
                }
                Answer::Plan(Err(why)) => {
                    // What is in view may stay when only the file is gone.
                    if self.plan.is_none() { self.trouble = Some(why) } else { self.gone = Some(why) }
                    self.paper = None;
                    return;
                }
                Answer::Drawn(want, made) => self.take(ctx, want, made),
                Answer::Read(page, read) => {
                    self.written.insert(page, Arc::new(read.map(Written::from).unwrap_or_default()));
                    self.let_go_of_words();
                }
            }
        }
    }

    /// The words of a whole library would not fit in memory. Those that are far away are read again when they are wanted.
    fn let_go_of_words(&mut self) {
        const MOST: u64 = 5_000_000;
        const NEAR: u32 = 30;
        if self.written.values().map(|w| u64::from(w.len()) + 500).sum::<u64>() <= MOST {
            return;
        }
        let (here, count) = (self.page(), self.count());
        let (find, copying) = (&self.find, &self.copying);
        let copied = |page: u32| copying.as_ref().is_some_and(|c| (c.next..c.next + 2 * COPIED).contains(&page));
        self.written.retain(|p, _| p.abs_diff(here) <= NEAR || copied(*p) || find.needs(*p, count));
    }

    fn begin_again(&mut self, ctx: &Context) {
        self.plan = None;
        self.begin(ctx);
    }

    fn take(&mut self, ctx: &Context, want: Want, made: crate::viewer::Result<egui::ColorImage>) {
        let Want::Draw { page, whole, part } = want else { return };
        let is_small = whole[0].max(whole[1]) == self.small_side && part == [0, 0, whole[0], whole[1]];
        let image = match made {
            Ok(image) => image,
            Err(why) => {
                self.waits.remove(&page);
                self.bad.insert(page, why);
                return;
            }
        };
        let texture = ctx.load_texture("page", image, TextureOptions::LINEAR);
        if is_small {
            self.small.insert(page, texture.clone());
        }
        // Far away from the pages, they may be as small as those at the side.
        if self.waits.remove(&page).is_none() && is_small {
            return;
        }
        let drawn = self.pages.entry(page).or_default();
        let piece = Piece { whole, part, texture };
        if part == [0, 0, whole[0], whole[1]] { drawn.all = Some(piece) } else { drawn.sharp = Some(piece) }
    }

    /// `wait` when the program ends, which would not let it finish.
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

    pub fn count(&self) -> u32 {
        self.rows.count() as u32
    }

    /// The page that fills most of the view.
    pub fn page(&self) -> u32 {
        if self.count() == 0 || self.zoom <= 0.0 {
            return 0;
        }
        let high = f64::from(self.room.y);
        // At the end, short pages would never have their turn otherwise.
        if self.down + high >= self.rows.all(self.zoom) - 1.0 && self.down > 0.0 {
            return self.count() - 1;
        }
        self.rows.at(self.down + high * 0.4, self.zoom) as u32
    }

    /// The upper edge of the view, to come back to.
    fn place(&self) -> Option<Place> {
        (self.count() > 0 && self.zoom > 0.0).then(|| {
            let (page, share) = self.rows.place(self.down, self.zoom);
            (page as u32, share.clamp(0.0, 1.0) as f32)
        })
    }

    pub fn go(&mut self, page: u32, share: f32) {
        if self.count() == 0 {
            return;
        }
        let page = page.min(self.count() - 1) as usize;
        self.down = self.rows.height((page, f64::from(share)), self.zoom) - if share > 0.0 { 24.0 } else { GAP };
        self.moved = Some(Instant::now());
    }

    /// Follows a link or a chapter inside the file.
    pub(super) fn follow(&mut self, page: u32, share: f32) {
        self.came.push(self.rows.place(self.down, self.zoom));
        self.go(page, share);
    }

    pub fn can_go_back(&self) -> bool {
        !self.came.is_empty()
    }

    pub fn go_back(&mut self) {
        if let Some(place) = self.came.pop() {
            self.down = self.rows.height(place, self.zoom);
            self.moved = Some(Instant::now());
        }
    }

    fn roll(&mut self, by: f32) {
        self.down += f64::from(by);
        self.moved = Some(Instant::now());
    }

    // --- How large ---

    /// 1 is as large as on paper.
    pub fn zoom(&self) -> Option<f32> {
        (self.plan.is_some() && self.zoom > 0.0).then_some((self.zoom / PAPER) as f32)
    }

    pub fn is_wide(&self) -> bool {
        self.size() == Size::Wide
    }

    pub fn zoom_by(&mut self, by: f32) {
        if self.zoom > 0.0 {
            self.size = Size::By((self.zoom * f64::from(by)).clamp(SMALLEST, LARGEST));
        }
    }

    pub fn wide(&mut self) {
        (self.size, self.aside) = (Size::Wide, 0.0);
    }

    pub fn whole_page(&mut self) {
        (self.size, self.aside) = (Size::Page, 0.0);
    }

    pub fn own_size(&mut self) {
        self.size = Size::By(PAPER);
    }

    pub fn turn(&mut self, right: bool) {
        let Some(plan) = &self.plan else { return };
        let page = self.page();
        self.turns = (self.turns + if right { 1 } else { 3 }) % 4;
        self.rows = Rows::new(&plan.pages, self.turns);
        self.go(page, 0.0);
    }

    fn is_comic(&self) -> bool {
        self.plan.as_ref().is_some_and(|p| p.comic.is_some())
    }

    fn size(&self) -> Size {
        // Strips that go on from one picture to the next are rolled down.
        let is_strip = self.rows.usual[1] > self.rows.usual[0] * 2.2;
        match self.size {
            Size::Usual if self.is_comic() && !is_strip => Size::Page,
            Size::Usual => Size::Wide,
            other => other,
        }
    }

    fn wanted_zoom(&self, room: Vec2) -> f64 {
        /// Wider lines than on a sheet of this size are hard to follow.
        const WIDE: f64 = 1.6 * PAPER;
        let (wide, high) = (f64::from(room.x) - 2.0 * EDGE - 6.0, f64::from(room.y) - 2.0 * EDGE);
        let by_width = (wide / self.rows.usual[0]).min(WIDE);
        match self.size() {
            Size::Usual | Size::Wide => by_width,
            Size::Page => by_width.min(high / self.rows.usual[1]),
            Size::By(zoom) => zoom,
        }
        .clamp(SMALLEST, LARGEST)
    }

    // --- Text ---

    pub fn has_choice(&self) -> bool {
        self.pick.as_ref().is_some_and(|p| p.from != p.to)
    }

    pub fn choose_all(&mut self) {
        if self.count() > 0 {
            self.pick = Some(Pick { from: (0, 0), to: (self.count() - 1, u32::MAX) });
        }
    }

    pub(super) fn choose_page(&mut self) {
        let page = self.page();
        self.pick = Some(Pick { from: (page, 0), to: (page, u32::MAX) });
    }

    /// Copies what is chosen. False when nothing is.
    pub fn copy(&mut self) -> bool {
        let chosen = self.has_choice();
        if chosen {
            self.copying = self.pick.as_ref().map(Pick::both).map(|(from, to)| Copying { from, to, next: from.0, text: String::new() });
        }
        chosen
    }

    fn finish_copy(&mut self, ctx: &Context) {
        let Some(copying) = &mut self.copying else { return };
        let (from, to) = (copying.from, copying.to);
        while let Some(words) = self.written.get(&copying.next).filter(|_| copying.next <= to.0) {
            if copying.next > from.0 {
                copying.text.push('\n');
            }
            let page = copying.next;
            copying.text += &words.text(if page == from.0 { from.1 } else { 0 }, if page == to.0 { to.1 } else { u32::MAX });
            copying.next += 1;
        }
        if copying.next <= to.0 {
            const SOON: Duration = Duration::from_millis(400);
            if self.said.is_none() {
                self.say("Reading the pages to copy…");
            }
            return ctx.request_repaint_after(SOON);
        }
        let text = std::mem::take(&mut copying.text);
        self.copying = None;
        if text.trim().is_empty() {
            return self.say("There is no text in it. The page may be a picture.");
        }
        ctx.copy_text(text);
        self.say("The text is copied");
    }

    pub(super) fn say(&mut self, text: impl Into<String>) {
        self.said = Some((text.into(), Instant::now()));
    }

    pub(super) fn follow_link(&mut self, to: &Lead) {
        match to {
            Lead::Page(page, share) => self.follow(*page, *share),
            Lead::Web(link) => match address(link) {
                Some(_) if self.stays => self.say(parts::STAYS),
                Some(link) => {
                    std::thread::spawn(move || win::shell_open(&link));
                }
                None => self.say("This link leads to a program or a file. The Viewer does not open those."),
            },
            Lead::Outside => self.say("This link leads to a program or a file. The Viewer does not open those."),
        }
    }

    fn show_hit(&mut self, hit: Hit) {
        let Some(words) = self.written.get(&hit.0) else {
            self.found = Some(hit);
            return self.go(hit.0, 0.0);
        };
        self.found = None;
        let Some(top) = words.fields(hit.1, hit.2).first().copied() else { return };
        let corner = [turned(top.min, self.turns), turned(top.max, self.turns)].map(|p| f64::from(p.y));
        let at = |share: f64| self.rows.height((hit.0 as usize, share), self.zoom);
        let (upper, lower) = (at(corner[0].min(corner[1])), at(corner[0].max(corner[1])));
        let high = f64::from(self.room.y);
        // One that is in view already does not make the page jump.
        if upper < self.down + 60.0 + f64::from(self.covered) || lower > self.down + high - 40.0 {
            self.down = upper - high * 0.35;
            self.moved = Some(Instant::now());
        }
        let wide = f64::from(self.room.x);
        if self.rows.widest * self.zoom > wide {
            let middle = f64::from(turned(top.center(), self.turns).x) - 0.5;
            self.aside = -middle * self.rows.usual[0] * self.zoom;
        }
    }

    pub fn step_hit(&mut self, on: bool) {
        if let Some(hit) = self.find.step(on) {
            self.show_hit(hit);
        }
    }

    /// The pages of a comic are only pictures.
    pub fn has_letters(&self) -> bool {
        self.plan.is_some() && !self.is_comic()
    }

    pub fn look_for_words(&mut self) {
        if self.has_letters() {
            (self.find.open, self.find.focus) = (true, true);
        }
    }

    // --- Keys ---

    /// True when a key was meant for the pages. Without `all` of them, those that go through a list are left to it.
    pub fn keys(&mut self, ctx: &Context, all: bool) -> bool {
        if self.plan.is_none() {
            return false;
        }
        const NONE: Modifiers = Modifiers::NONE;
        const CTRL: Modifiers = Modifiers::COMMAND;
        const SHIFT: Modifiers = Modifiers::SHIFT;
        let any = |keys: &[(Modifiers, Key)]| ctx.input_mut(|i| keys.iter().any(|(m, k)| i.consume_key(*m, *k)));
        let page = self.room.y * 0.9;
        const LINE: f32 = 64.0;
        let sideways = matches!(self.size, Size::By(_)) && self.rows.widest * self.zoom > f64::from(self.room.x);
        match () {
            _ if (self.find.open || self.has_choice()) && any(&[(NONE, Key::Escape)]) => {
                if self.find.open { self.find.close() } else { self.pick = None }
            }
            _ if any(&[(CTRL, Key::F)]) => self.look_for_words(),
            _ if any(&[(SHIFT, Key::F3)]) => self.step_hit(false),
            _ if any(&[(NONE, Key::F3)]) => if self.find.open { self.step_hit(true) } else { self.look_for_words() },
            _ if any(&[(CTRL, Key::A)]) => self.choose_all(),
            _ if self.has_choice() && ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Copy))) => _ = self.copy(),
            _ if any(&[(CTRL, Key::G)]) => self.number_focus = true,
            _ if any(&[(Modifiers::ALT, Key::ArrowLeft), (NONE, Key::Backspace)]) => self.go_back(),
            // The one with more keys first, as the other would take it too.
            _ if any(&[(NONE, Key::PageUp)]) || all && any(&[(SHIFT, Key::Space)]) => self.roll(-page),
            _ if any(&[(NONE, Key::PageDown)]) || all && any(&[(NONE, Key::Space)]) => self.roll(page),
            _ if all && any(&[(NONE, Key::ArrowDown)]) => self.roll(LINE),
            _ if all && any(&[(NONE, Key::ArrowUp)]) => self.roll(-LINE),
            _ if any(&[(NONE, Key::Home), (CTRL, Key::Home)]) => self.go(0, 0.0),
            _ if any(&[(NONE, Key::End), (CTRL, Key::End)]) => {
                self.down = f64::MAX;
                self.moved = Some(Instant::now());
            }
            _ if all && sideways && any(&[(NONE, Key::ArrowLeft)]) => self.aside += f64::from(LINE),
            _ if all && sideways && any(&[(NONE, Key::ArrowRight)]) => self.aside -= f64::from(LINE),
            _ if any(&[(NONE, Key::Plus), (NONE, Key::Equals), (SHIFT, Key::Plus), (CTRL, Key::Plus), (CTRL, Key::Equals)]) => self.zoom_by(1.2),
            _ if any(&[(NONE, Key::Minus), (CTRL, Key::Minus)]) => self.zoom_by(1.0 / 1.2),
            _ if any(&[(NONE, Key::Num0), (CTRL, Key::Num0)]) => self.wide(),
            _ if any(&[(NONE, Key::Num1)]) => self.own_size(),
            _ if any(&[(NONE, Key::Num2)]) => self.whole_page(),
            _ if all && any(&[(NONE, Key::F4)]) => self.side.open = !self.side.open,
            _ => return false,
        }
        true
    }

    // --- How it looks ---

    /// `wait` is for a list that the user goes through quickly.
    pub fn show(&mut self, ui: &mut Ui, rect: Rect, wait: Duration) {
        let ctx = ui.ctx().clone();
        if self.of.is_none() {
            return;
        }
        if self.paper.is_none() && self.plan.is_none() && self.trouble.is_none() {
            let since = self.since.map_or(wait, |s| s.elapsed());
            if since < wait {
                return ctx.request_repaint_after(wait - since);
            }
            self.begin(&ctx);
        }
        self.arrive(&ctx);
        if self.plan.is_none() {
            return self.not_yet(ui, rect);
        }
        let response = ui.interact(rect, self.id("pages"), Sense::click_and_drag());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Document, true, tr("Pages")));
        let old = std::mem::replace(&mut self.room, rect.size());
        self.scale = ctx.pixels_per_point();
        #[cfg(test)]
        {
            self.corner = rect.min;
        }
        self.come_back(&ctx);
        self.move_about(ui, &response, rect, old);
        let seen = self.lay(rect);
        self.search(&ctx);
        self.point(ui, &response, rect, &seen);
        let painter = ui.painter_at(rect);
        for one in &seen {
            self.sheet(ui, &painter, one);
        }
        self.ask(&ctx, rect, &seen);
        self.scroll_bar(ui, rect);
        self.finish_copy(&ctx);
        let leads = self.leads.take();
        parts::tell(ui, rect, leads, &mut self.said);
        self.menu(&response);
        self.find_bar(ui, rect);
    }

    fn find_bar(&mut self, ui: &mut Ui, rect: Rect) {
        let (id, count) = (self.id("find"), self.hits_text());
        if let Some(on) = parts::find_bar(ui, rect, self.covered, id, &mut self.find, count).step {
            self.step_hit(on);
        }
    }

    /// The number of the page, which can be typed in, and how many there are.
    pub fn page_field(&mut self, ui: &mut Ui) {
        let (id, count, here) = (self.id("page"), self.count(), self.page());
        if let Some(page) = parts::number_field(ui, id, &mut self.number, &mut self.number_focus, here + 1, &format!("of {count}"), "Go to a page (Ctrl+G)", 44.0) {
            self.follow(page.clamp(1, count.max(1)) - 1, 0.0);
        }
    }

    /// While it is being opened, or when that is not possible.
    fn not_yet(&mut self, ui: &mut Ui, rect: Rect) {
        match &self.trouble {
            Some(Trouble::Locked) => self.locked(ui, rect),
            other => parts::not_yet(ui, rect, other.as_ref().map(|t| t.text()), self.since),
        }
    }

    fn locked(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui::c();
        let at = rect.center();
        ui::glyph(ui, at - vec2(0.0, 74.0), '\u{E72E}', 34.0, p.muted);
        ui::centered_in(ui, at - vec2(0.0, 30.0), "The file is locked with a password.", 14.5, p.ink, rect.width() - 24.0);
        let wide = (rect.width() - 40.0).clamp(80.0, 260.0);
        let (id, mut tried) = (self.id("password"), false);
        fluent::within(ui, Rect::from_center_size(at + vec2(0.0, 12.0), vec2(wide, 34.0)), ui::column(), |ui| {
            let near = egui::Align2([ui::near(), egui::Align::Center]);
            let field = TextEdit::singleline(&mut self.lock.typed).id(id).password(true).hint_text(tr("Password")).align(near).margin(Margin::symmetric(10, 7)).desired_width(wide);
            let response = ui.add(field);
            if std::mem::take(&mut self.lock.focus) {
                response.request_focus();
            }
            tried = response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        });
        if self.lock.wrong {
            ui::centered_in(ui, at + vec2(0.0, 44.0), "That is not the right password.", 12.5, p.fail, rect.width() - 24.0);
        }
        fluent::middle(ui, "unlock", at + vec2(0.0, 80.0), 36.0, |ui| tried |= ui::primary(ui, "Show the file").clicked());
        if tried && !self.lock.typed.is_empty() {
            self.password = std::mem::take(&mut self.lock.typed);
            (self.trouble, self.since) = (None, Some(Instant::now()));
            self.begin(ui.ctx());
        }
    }

    /// To where the reader stopped the last time.
    fn come_back(&mut self, ctx: &Context) {
        if let Some(found) = *self.known.get() {
            self.known = Later::default();
            self.saved = found;
            if let Some((page, share)) = found.filter(|f| f.0 < self.count() && self.moved.is_none()) {
                self.zoom = self.wanted_zoom(self.room);
                self.down = self.rows.height((page as usize, f64::from(share)), self.zoom);
                self.moved = Some(Instant::now());
                if page > 0 {
                    self.say(format!("Page {}, where you stopped", page + 1));
                }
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

    /// The wheel, a change of size, and the edges.
    fn move_about(&mut self, ui: &Ui, response: &Response, rect: Rect, old: Vec2) {
        let ctx = ui.ctx();
        // What stays where it is while the size changes: what is pointed at, or the upper edge.
        let mut still = vec2(0.0, 0.0);
        let before = self.zoom;
        let over = response.contains_pointer() && !egui::Popup::is_any_open(ctx);
        if let Some(at) = ui.input(|i| i.pointer.hover_pos()).filter(|_| over) {
            let (pinch, turned, moved) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta(), i.any_touches()));
            if pinch != 1.0 {
                self.zoom_by(pinch);
                still = at - pos2(rect.center().x, rect.top());
            } else if turned != Vec2::ZERO {
                self.down -= f64::from(turned.y);
                self.aside += f64::from(turned.x);
                self.moved = Some(Instant::now());
            }
            if moved && response.dragged() {
                self.down -= f64::from(response.drag_delta().y);
                self.aside += f64::from(response.drag_delta().x);
            }
        }
        let zoom = self.wanted_zoom(rect.size());
        if zoom != before {
            if before > 0.0 {
                let place = self.rows.place(self.down + f64::from(still.y), before);
                self.down = self.rows.height(place, zoom) - f64::from(still.y);
                self.aside = f64::from(still.x) - (f64::from(still.x) - self.aside) * zoom / before;
            }
            (self.zoom, self.rested) = (zoom, Some(Instant::now()));
        } else if old != rect.size() {
            self.rested = Some(Instant::now());
        }
        self.down = self.down.min(self.rows.all(zoom) - f64::from(rect.height())).max(0.0);
        let room = ((self.rows.widest * zoom + 2.0 * EDGE - f64::from(rect.width())) / 2.0).max(0.0);
        self.aside = self.aside.clamp(-room, room);
    }

    /// The pages in view.
    fn lay(&self, rect: Rect) -> Vec<Seen> {
        let Some(plan) = &self.plan else { return Vec::new() };
        let scale = self.scale;
        let first = self.rows.at(self.down, self.zoom);
        let round = |n: f64| (n * f64::from(scale)).round() as f32 / scale;
        (first..self.rows.count())
            .map(|n| (n, self.rows.top(n, self.zoom) - self.down))
            .take_while(|(_, top)| *top < f64::from(rect.height()))
            .map(|(n, top)| {
                let size = vec2(plan.pages[n][0], plan.pages[n][1]);
                let shown = turned_size(size, self.turns);
                let [wide, high] = [shown.x, shown.y].map(|s| f64::from(s) * self.zoom);
                // On whole points, or the letters would be blurred.
                let corner = pos2(round(f64::from(rect.center().x) + self.aside - wide / 2.0), round(f64::from(rect.top()) + top));
                Seen { page: n as u32, rect: Rect::from_min_size(corner, vec2(round(wide), round(high))), size, turns: self.turns }
            })
            .filter(|s| s.rect.bottom() > rect.top())
            .collect()
    }

    fn sheet(&self, ui: &Ui, painter: &egui::Painter, one: &Seen) {
        let p = ui::c();
        painter.add(Shadow { offset: [0, 2], blur: 8, spread: 0, color: Color32::from_black_alpha(if p.dark { 110 } else { 40 }) }.as_shape(one.rect, 0.0));
        painter.rect_filled(one.rect, 0.0, Color32::WHITE);
        let drawn = self.pages.get(&one.page);
        let all = drawn.and_then(|d| d.all.as_ref());
        match all.map(|a| &a.texture).or_else(|| self.small.get(&one.page)) {
            Some(texture) => {
                painter.add(piece(one, texture, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0))));
            }
            None => {
                let middle = one.rect.intersect(painter.clip_rect()).center();
                if let Some(why) = self.bad.get(&one.page) {
                    ui::in_theme(|| ui::centered_in(ui, middle, &format!("This page cannot be shown. {}", why.text()), 13.0, Color32::from_gray(90), one.rect.width() - 30.0));
                } else if self.waits.get(&one.page).is_some_and(|w| w.elapsed() > Duration::from_millis(350)) {
                    ui::spinner_at(ui, middle, 26.0);
                }
            }
        }
        if let Some(sharp) = drawn.and_then(|d| d.sharp.as_ref()).filter(|s| near(self.points(one), s.whole)) {
            let [w, h] = sharp.whole.map(|n| n as f32);
            let [x, y, wide, high] = sharp.part.map(|n| n as f32);
            painter.add(piece(one, &sharp.texture, Rect::from_min_size(pos2(x / w, y / h), vec2(wide / w, high / h))));
        }
        painter.rect_stroke(one.rect, 0.0, Stroke::new(1.0, Color32::from_black_alpha(35)), StrokeKind::Outside);

        let Some(words) = self.written.get(&one.page) else { return };
        let fields = |from: u32, to: u32, color: Color32| {
            for field in words.fields(from, to) {
                painter.rect_filled(one.field(field), 1.0, color);
            }
        };
        if self.find.is_asked() {
            for hit in self.find.on(one.page) {
                let now = self.find.now == Some(*hit);
                fields(hit.1, hit.2, if now { Color32::from_rgba_unmultiplied(255, 120, 0, 130) } else { Color32::from_rgba_unmultiplied(255, 205, 0, 100) });
            }
        }
        if let Some((from, to)) = self.pick.as_ref().map(Pick::both).filter(|(a, b)| a != b && (a.0..=b.0).contains(&one.page)) {
            let part = part_of((from, to), one.page, words.len());
            fields(part.start, part.end, Color32::from_rgba_unmultiplied(0, 105, 230, 85));
        }
    }

    /// The size of a page in points of the screen, before it is turned.
    fn points(&self, one: &Seen) -> [u32; 2] {
        let size = turned_size(one.rect.size(), one.turns) * self.scale;
        [size.x, size.y].map(|n| (n.round() as u32).max(1))
    }

    /// What is to be drawn and read next.
    fn ask(&mut self, ctx: &Context, rect: Rect, seen: &[Seen]) {
        let scale = self.scale;
        let Some(plan) = &self.plan else { return };
        if let Some(why) = &self.gone {
            for one in seen.iter().filter(|s| !self.pages.contains_key(&s.page)) {
                self.bad.insert(one.page, why.clone());
            }
        }
        let most = ctx.input(|i| i.raw.max_texture_side).unwrap_or(2048) as u32;
        let rests = self.rested.is_none_or(|r| r.elapsed() > REST);
        if !rests {
            ctx.request_repaint_after(REST);
        }
        let limit = WHOLE.min(most as f32);
        let count = plan.pages.len() as u32;
        // The whole page, a little less sharp when it is very large.
        let whole = |page: u32| {
            let [w, h] = plan.pages[page as usize].map(|n| (f64::from(n) * self.zoom * f64::from(scale)) as f32);
            let less = (limit / w.max(h)).min(1.0);
            [w, h].map(|n| ((n * less).round() as u32).clamp(1, most))
        };
        let all = |page: u32| {
            let whole = whole(page);
            Want::Draw { page, whole, part: [0, 0, whole[0], whole[1]] }
        };
        let bad = |page: u32| self.bad.contains_key(&page);
        let has = |page: u32| self.pages.get(&page).and_then(|d| d.all.as_ref());
        let mut wants = Vec::new();
        for one in seen.iter().filter(|s| has(s.page).is_none() && !bad(s.page)) {
            wants.push(all(one.page));
            self.waits.entry(one.page).or_insert_with(Instant::now);
        }
        self.waits.retain(|p, _| seen.iter().any(|s| s.page == *p));
        if !self.waits.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(360));
        }
        if rests {
            for one in seen.iter().filter(|s| !bad(s.page)) {
                let full = self.points(one);
                if full[0].max(full[1]) as f32 <= limit {
                    if has(one.page).is_some_and(|a| !near(a.whole, whole(one.page))) {
                        wants.push(all(one.page));
                    }
                    continue;
                }
                let view = in_view(one, rect, full);
                let there = self.pages.get(&one.page).and_then(|d| d.sharp.as_ref());
                if view[2] == 0 || view[3] == 0 || there.is_some_and(|s| near(s.whole, full) && holds(s.part, view)) {
                    continue;
                }
                wants.push(Want::Draw { page: one.page, whole: full, part: wider(view, full, most) });
            }
        }
        let read = |page: u32| (!self.written.contains_key(&page)).then_some(Want::Read(page));
        wants.extend(seen.iter().filter_map(|s| read(s.page)));
        let (first, last) = (seen.first().map_or(0, |s| s.page), seen.last().map_or(0, |s| s.page));
        let beside = [last + 1, first.wrapping_sub(1), last + 2];
        let beside = beside.into_iter().filter(|p| *p < count);
        if rests {
            wants.extend(beside.clone().filter(|p| !bad(*p) && has(*p).is_none_or(|a| !near(a.whole, whole(*p)))).map(all));
        }
        wants.extend(beside.filter_map(read));
        if let Some(copying) = &self.copying {
            wants.extend((copying.next..=copying.to.0.min(count - 1)).take(COPIED as usize).filter_map(read));
        }
        let small = std::mem::take(&mut self.small_wanted);
        wants.extend(small.into_iter().filter(|p| !bad(*p) && *p < count).map(|page| {
            let whole = crate::viewer::pdf::points(plan.pages[page as usize], self.small_side as f32);
            Want::Draw { page, whole, part: [0, 0, whole[0], whole[1]] }
        }));
        wants.extend(std::mem::take(&mut self.words_wanted).into_iter().filter_map(read));

        // What is far away goes, as pages need much memory.
        const FAR: u32 = 3;
        self.pages.retain(|p, _| *p + FAR >= first && *p <= last + FAR);
        for (page, drawn) in &mut self.pages {
            if !(first..=last).contains(page) {
                drawn.sharp = None;
            }
        }
        const SMALL: usize = 400;
        if self.small.len() > SMALL {
            let here = self.page();
            self.small.retain(|p, _| p.abs_diff(here) < SMALL as u32 / 4);
        }

        if let Some(paper) = &self.paper {
            paper.want(wants);
        }
    }

    fn search(&mut self, ctx: &Context) {
        let here = self.page();
        if self.find.open {
            self.find.ask(here);
        }
        let count = self.count();
        let (missing, first) = self.find.work(count, &self.written);
        if self.find.is_asked() && !self.find.is_done(count) && missing.is_empty() {
            ctx.request_repaint();
        }
        self.words_wanted = missing;
        if first && let Some(hit) = self.find.now {
            self.show_hit(hit);
        } else if let Some(hit) = self.found.filter(|h| self.written.contains_key(&h.0)) {
            self.show_hit(hit);
        }
    }

    // --- The pointer ---

    fn caret(&self, at: Pos2, seen: &[Seen]) -> Option<Caret> {
        let far = |s: &Seen| (s.rect.top() - at.y).max(at.y - s.rect.bottom()).max(0.0);
        let one = seen.iter().filter(|s| self.written.get(&s.page).is_some_and(|w| w.len() > 0)).min_by(|a, b| far(a).total_cmp(&far(b)))?;
        Some((one.page, self.written[&one.page].near(one.share(at), one.size)?))
    }

    fn point(&mut self, ui: &Ui, response: &Response, rect: Rect, seen: &[Seen]) {
        let ctx = ui.ctx().clone();
        let (at, touches) = ui.input(|i| (i.pointer.latest_pos(), i.any_touches()));
        let Some(at) = at else { return };
        let under = seen.iter().find(|s| s.rect.contains(at)).copied();
        let words = under.and_then(|s| Some((s, self.written.get(&s.page)?.clone())));
        if ui.input(|i| i.pointer.any_pressed()) {
            self.is_meant = response.contains_pointer();
        }
        let link = words.as_ref().filter(|_| response.contains_pointer() && !self.picking).and_then(|(s, w)| {
            let share = s.share(at);
            w.links.iter().find(|l| Rect::from_min_max(pos2(l.at[0], l.at[1]), pos2(l.at[2], l.at[3])).contains(share)).cloned()
        });
        let over_words = words.as_ref().is_some_and(|(s, w)| w.is_over(s.share(at)));

        if response.drag_started_by(egui::PointerButton::Primary) && !touches {
            let begun = ui.input(|i| i.pointer.press_origin()).unwrap_or(at);
            if ui.input(|i| i.modifiers.shift) && self.pick.is_some() {
                self.picking = true;
            } else if let Some(from) = self.caret(begun, seen) {
                self.pick = Some(Pick { from, to: from });
                self.picking = true;
            }
        }
        if self.picking {
            if !ui.input(|i| i.pointer.primary_down()) {
                self.picking = false;
            }
            if let (Some(to), Some(pick)) = (self.caret(at, seen), &mut self.pick) {
                pick.to = to;
            }
            // Past the edge, the pages go on.
            let past = (at.y - rect.bottom() + 12.0).max(0.0) - (rect.top() + 12.0 - at.y).max(0.0);
            if past != 0.0 {
                self.roll((past * 0.4).clamp(-40.0, 40.0));
                ctx.request_repaint();
            }
        } else if response.triple_clicked() || response.double_clicked() {
            if let Some((page, n)) = self.caret(at, seen).filter(|_| over_words) {
                let words = &self.written[&page];
                let (from, to) = if response.triple_clicked() { words.line(n) } else { words.word(n) };
                self.pick = Some(Pick { from: (page, from), to: (page, to) });
            }
        } else if response.clicked() {
            let shift = ui.input(|i| i.modifiers.shift);
            match &link {
                Some(link) => {
                    self.pick = None;
                    self.follow_link(&link.to);
                }
                None if shift && self.pick.is_some() => {
                    if let (Some(to), Some(pick)) = (self.caret(at, seen), &mut self.pick) {
                        pick.to = to;
                    }
                }
                None => self.pick = self.caret(at, seen).map(|c| Pick { from: c, to: c }),
            }
        }

        if response.contains_pointer() || self.picking {
            match &link {
                Some(link) => {
                    ctx.set_cursor_icon(CursorIcon::PointingHand);
                    // Where it leads is told before anybody follows it.
                    let to = match &link.to {
                        Lead::Page(page, _) => tr(&format!("To page {}", page + 1)),
                        Lead::Web(link) => i18n::whole(link),
                        Lead::Outside => tr("To a program or a file"),
                    };
                    self.leads = Some(to);
                }
                None if over_words || self.picking => ctx.set_cursor_icon(CursorIcon::Text),
                None => {}
            }
        }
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
                if item(None, "Choose this page") {
                    self.choose_page();
                }
                if item(Some('\u{E8B3}'), "Choose all (Ctrl+A)") {
                    self.choose_all();
                }
            });
        });
    }

    fn scroll_bar(&mut self, ui: &mut Ui, rect: Rect) {
        let all = self.rows.all(self.zoom);
        let high = f64::from(rect.height());
        if all <= high + 1.0 {
            return;
        }
        let track = Rect::from_min_max(pos2(rect.right() - 14.0, rect.top() + 2.0), rect.right_bottom() - vec2(0.0, 2.0));
        let (id, at) = (self.id("bar"), (self.down / (all - high)) as f32);
        if let Some(to) = parts::scroll_bar(ui, track, id, &mut self.held, (high / all) as f32, at) {
            self.down = f64::from(to) * (all - high);
            self.moved = Some(Instant::now());
            let label = tr(&format!("Page {} of {}", self.page() + 1, self.count()));
            let y = ui.input(|i| i.pointer.latest_pos()).map_or(rect.top(), |p| p.y);
            parts::scroll_label(ui, rect, y, &label);
        }
    }


    /// What a copy for the printer needs: the file, and its password.
    pub fn for_printer(&self) -> Option<(PathBuf, String)> {
        self.plan.as_ref()?;
        Some((self.of.as_ref()?.0.clone(), self.password.clone()))
    }

    pub fn hits_text(&self) -> Option<String> {
        if !self.find.is_asked() {
            return None;
        }
        let (count, done) = (self.find.hits.len(), self.find.is_done(self.count()));
        Some(match self.find.place() {
            Some(place) if count >= MOST => format!("{} of more than {count}", place + 1),
            Some(place) => format!("{} of {count}", place + 1),
            None if !done => String::new(),
            None if self.find.any => "Not found".into(),
            None => "There is no text in this file".into(),
        })
    }

    /// Where a share of a page is now, for the hand of the tests.
    #[cfg(test)]
    pub fn on_screen(&self, page: u32, share: [f32; 2]) -> Pos2 {
        let seen = self.lay(Rect::from_min_size(self.corner, self.room));
        seen.iter().find(|s| s.page == page).unwrap().screen(share.into())
    }

    #[cfg(test)]
    pub fn has_words(&self, page: u32) -> bool {
        self.written.contains_key(&page)
    }

    /// As when many pages were read since.
    #[cfg(test)]
    pub fn forget_words(&mut self) {
        self.written.clear();
    }

    #[cfg(test)]
    pub fn type_password(&mut self) {
        self.lock.focus = true;
    }

    #[cfg(test)]
    pub fn told(&self) -> Option<&str> {
        self.said.as_ref().map(|s| s.0.as_str())
    }

    #[cfg(test)]
    pub fn chosen_text(&self) -> String {
        let Some((from, to)) = self.pick.as_ref().map(Pick::both) else { return String::new() };
        (from.0..=to.0).filter_map(|p| self.written.get(&p).map(|w| (p, w))).map(|(p, w)| { let r = part_of((from, to), p, w.len()); w.text(r.start, r.end) }).collect()
    }
}

impl Drop for Sheets {
    fn drop(&mut self) {
        self.save(true);
    }
}

/// Which letters of a page are between two places.
fn part_of((from, to): (Caret, Caret), page: u32, count: u32) -> Range<u32> {
    let start = if page == from.0 { from.1.min(count) } else { 0 };
    let end = if page == to.0 { to.1.min(count) } else { count };
    start..end.max(start)
}

/// Rounding may make a difference of one point.
fn near(a: [u32; 2], b: [u32; 2]) -> bool {
    a[0].abs_diff(b[0]) <= 1 && a[1].abs_diff(b[1]) <= 1
}

/// What is seen of a page that has `full` points, as left, top, width and height.
fn in_view(one: &Seen, rect: Rect, full: [u32; 2]) -> [u32; 4] {
    let view = one.rect.intersect(rect);
    if !view.is_positive() {
        return [0; 4];
    }
    let view = Rect::from_two_pos(one.share(view.min), one.share(view.max));
    let [w, h] = full.map(|n| n as f32);
    // Shares are not exact, and a hundredth of a point is nothing.
    let from = |n: f32| (n + 0.01).floor().max(0.0) as u32;
    let to = |n: f32| (n - 0.01).ceil().max(0.0) as u32;
    let (left, top) = (from(view.left() * w), from(view.top() * h));
    let (right, bottom) = (to(view.right() * w).min(full[0]), to(view.bottom() * h).min(full[1]));
    [left, top, right.saturating_sub(left), bottom.saturating_sub(top)]
}

fn holds(part: [u32; 4], view: [u32; 4]) -> bool {
    part[0] <= view[0] && part[1] <= view[1] && part[0] + part[2] >= view[0] + view[2] && part[1] + part[3] >= view[1] + view[3]
}

/// With some more around it, so that not every move asks for another one.
fn wider([x, y, w, h]: [u32; 4], full: [u32; 2], most: u32) -> [u32; 4] {
    let one = |at: u32, long: u32, full: u32| {
        let more = (long / 4).min(most.saturating_sub(long) / 2);
        let from = at.saturating_sub(more);
        (from, (at + long + more).min(full).saturating_sub(from).min(most))
    };
    let ((x, w), (y, h)) = (one(x, w, full[0]), one(y, h, full[1]));
    [x, y, w, h]
}

/// A picture on a part of the page.
pub(super) fn piece(one: &Seen, texture: &TextureHandle, part: Rect) -> Mesh {
    let mut mesh = Mesh::with_texture(texture.id());
    let corners = |r: Rect| [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()];
    let whole = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
    mesh.vertices = corners(part).into_iter().zip(corners(whole)).map(|(at, uv)| Vertex { pos: one.screen(at), uv, color: Color32::WHITE }).collect();
    mesh.indices = vec![0, 1, 2, 0, 2, 3];
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_stays_when_the_size_changes() {
        let rows = Rows::new(&[[600.0, 800.0], [600.0, 800.0], [1200.0, 400.0]], 0);
        assert_eq!((rows.usual, rows.widest, rows.count()), ([600.0, 800.0], 1200.0, 3));
        for zoom in [0.3, 1.0, 7.0] {
            for y in [0.0, 100.0, 900.0, 1700.0] {
                let place = rows.place(y, zoom);
                assert!((rows.height(place, zoom) - y).abs() < 0.001);
            }
            assert_eq!(rows.at(rows.top(2, zoom), zoom), 2);
            assert_eq!(rows.at(rows.top(2, zoom) - 1.0, zoom), 1);
            assert_eq!(rows.at(f64::MAX, zoom), 2);
        }
        assert_eq!(rows.all(1.0), 2.0 * EDGE + 2.0 * GAP + 2000.0);
        assert_eq!(Rows::new(&[[600.0, 800.0]], 1).usual, [800.0, 600.0]);
    }

    #[test]
    fn only_what_is_in_view_is_drawn_of_a_large_page() {
        let one = Seen { page: 0, rect: Rect::from_min_size(pos2(-1000.0, -500.0), vec2(3000.0, 4000.0)), size: vec2(300.0, 400.0), turns: 0 };
        let view = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0));
        let part = in_view(&one, view, [6000, 8000]);
        assert_eq!(part, [2000, 1000, 1600, 1200]);
        let more = wider(part, [6000, 8000], 8192);
        assert_eq!(more, [1600, 700, 2400, 1800]);
        assert!(holds(more, part) && !holds(part, more));
        assert_eq!(wider([0, 0, 1600, 1200], [1700, 8000], 1700), [0, 0, 1650, 1450]);
        // Turned to the right, the upper left corner of the screen shows the lower left one of the page.
        let turned = Seen { turns: 1, rect: Rect::from_min_size(Pos2::ZERO, vec2(4000.0, 3000.0)), ..one };
        assert_eq!(in_view(&turned, view, [3000, 4000]), [0, 3200, 600, 800]);
    }
}
