//! One tab of folders: where it is, where it was, what lies there, and what is chosen.

use crate::explorer::columns::Facts;
use crate::explorer::list::{By, Entry, Finder, News, Ordered, Reader, Trouble, Wanted, order, starts_with};
use crate::explorer::place::Place;
use crate::explorer::settings::{self, Face, How, View};
use crate::explorer::{What, folder_of, last_name};
use crate::media::library;
use crate::pages::archives::look::Look;
use eframe::egui::{Context, Pos2, Rect, Vec2, pos2, vec2};
use std::collections::{BTreeSet, HashSet};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// A name that is being typed anew.
pub struct Renaming {
    pub path: String,
    pub text: String,
    /// The part to choose, when the field opens.
    pub begin: bool,
    pub wrong: Option<&'static str>,
}

/// Choosing by drawing a frame around things.
pub struct Marquee {
    /// In the list, and not on the screen.
    pub from: Pos2,
    pub to: Pos2,
    before: BTreeSet<String>,
}

#[derive(Default)]
pub struct Browse {
    pub place: Place,
    past: Vec<(Place, Option<String>)>,
    ahead: Vec<(Place, Option<String>)>,
    reader: Option<Reader>,
    /// Everything that lies there, or was found.
    pub all: Vec<Entry>,
    pub trouble: Option<Trouble>,
    /// All of it was read.
    pub ready: bool,
    since: Option<Instant>,
    /// Looked at again a few times from then on, as nothing tells when it has changed.
    pub reread: Option<Instant>,
    pub view: Option<View>,
    /// It was not chosen for this folder, but fits what is in it.
    fitting: Option<How>,
    /// What is typed in the field for the search.
    pub typed: String,
    typed_at: Option<Instant>,
    pub finder: Option<Finder>,
    found: Vec<Entry>,
    /// The groups, and the places of their things in `all` or in what was found.
    pub groups: Ordered,
    pub flat: Vec<usize>,
    dirty: bool,
    seen: Option<(Face, View)>,
    pub chosen: BTreeSet<String>,
    /// The one with the frame of the keys, and where a range begins.
    pub last: Option<String>,
    anchor: Option<String>,
    pub scroll_to: Option<String>,
    pub renaming: Option<Renaming>,
    /// Chosen as soon as they are there.
    waited: Option<(Vec<String>, Instant, bool)>,
    /// When the user last chose something.
    pub chose: Option<Instant>,
    /// Something new is about to come, and gets its name then.
    new_from: Option<(HashSet<String>, Instant)>,
    letters: (String, Option<Instant>),
    /// The address, while it is typed.
    pub address: Option<String>,
    pub focus_address: bool,
    pub focus_search: bool,
    pub marquee: Option<Marquee>,
    /// The button of the mouse has just chosen it, as it went down.
    pub fresh: bool,
    pub grid: Grid,
    /// So far the columns were moved sideways, and which rows are in view.
    pub aside: f32,
    pub in_view: Vec<usize>,
    pub facts: Facts,
    /// When it was last put in order by what files say of themselves.
    sorted: Option<Instant>,
    /// Changes with the place, so that each has a list that begins at its top.
    pub visit: u64,
    pub preview: super::preview::Preview,
}

impl Browse {
    pub fn new(ctx: &Context, place: Place) -> Self {
        let mut new = Self::default();
        new.enter(ctx, place);
        new
    }

    fn enter(&mut self, ctx: &Context, place: Place) {
        self.place = place;
        self.view = settings::view_of(&self.place);
        self.typed.clear();
        self.stop_finding();
        self.all.clear();
        self.chosen.clear();
        (self.fitting, self.last, self.anchor, self.renaming, self.address, self.marquee, self.waited, self.new_from, self.reread) = Default::default();
        self.visit += 1;
        self.aside = 0.0;
        self.facts.clear();
        self.read(ctx);
    }

    /// Reads it anew, and goes on showing what was there until then.
    pub fn read(&mut self, ctx: &Context) {
        (self.trouble, self.ready, self.since) = (None, self.place == Place::Home, Some(Instant::now()));
        self.reader = if self.place == Place::Home { None } else { Reader::new(ctx, &self.place) };
        self.dirty = true;
    }

    // --- The way back ---

    pub fn go(&mut self, ctx: &Context, place: Place) {
        if place == self.place {
            // The address of the same folder means to look again.
            self.address = None;
            return self.read(ctx);
        }
        self.past.push((self.place.clone(), self.last.clone()));
        self.ahead.clear();
        self.enter(ctx, place);
    }

    pub fn can_go(&self) -> [bool; 2] {
        [!self.past.is_empty(), !self.ahead.is_empty()]
    }

    pub fn back(&mut self, ctx: &Context) {
        if let Some((place, last)) = self.past.pop() {
            self.ahead.push((self.place.clone(), self.last.clone()));
            self.enter(ctx, place);
            self.wait_for(last.into_iter().collect(), false);
        }
    }

    pub fn forward(&mut self, ctx: &Context) {
        if let Some((place, last)) = self.ahead.pop() {
            self.past.push((self.place.clone(), self.last.clone()));
            self.enter(ctx, place);
            self.wait_for(last.into_iter().collect(), false);
        }
    }

    /// Nothing is before this place.
    pub fn forget_way(&mut self) {
        self.past.clear();
    }

    /// To the folder above, where this one is chosen.
    pub fn up(&mut self, ctx: &Context) {
        if let Some(above) = self.place.above() {
            let from = match &self.place {
                Place::Folder(path) | Place::Shell(path, _) => path.clone(),
                Place::Home => String::new(),
            };
            self.go(ctx, above);
            self.wait_for(vec![from], false);
        }
    }

    /// Chooses these when they come, and lets the first be named.
    pub fn wait_for(&mut self, paths: Vec<String>, name: bool) {
        if !paths.is_empty() {
            self.waited = Some((paths, Instant::now(), name));
            self.dirty = true;
        }
    }

    /// The next thing that appears was made by the user, who may want to name it.
    pub fn expect_new(&mut self) {
        self.new_from = Some((self.all.iter().map(|e| e.path.clone()).collect(), Instant::now()));
    }

    // --- What lies there ---

    pub fn is_finding(&self) -> bool {
        !self.typed.trim().is_empty()
    }

    /// Whether the search goes below the folder. Elsewhere it only looks at what is shown.
    pub fn goes_below(&self) -> bool {
        self.is_finding() && self.place.folder().is_some()
    }

    fn stop_finding(&mut self) {
        self.finder = None;
        self.typed_at = None;
        self.found.clear();
        self.dirty = true;
    }

    /// The text of the search was changed.
    pub fn typed_anew(&mut self) {
        self.stop_finding();
        self.typed_at = Some(Instant::now());
        self.chosen.clear();
        self.last = None;
        self.visit += 1;
    }

    pub fn entries(&self) -> &[Entry] {
        if self.goes_below() { &self.found } else { &self.all }
    }

    /// It takes long enough to say so.
    pub fn is_slow(&self) -> bool {
        !self.ready && self.trouble.is_none() && self.since.is_some_and(|s| s.elapsed() > Duration::from_millis(250))
    }

    pub fn view(&self, face: &Face) -> View {
        let mut view = self.view.unwrap_or(face.view);
        if self.view.is_none()
            && let Some(how) = self.fitting
        {
            view.how = how;
        }
        // The place is worth more than pictures, when it can be any.
        if self.goes_below() && !matches!(view.how, How::Details) {
            view.how = How::Details;
        }
        view
    }

    pub fn set_view(&mut self, face: &Face, change: impl FnOnce(&mut View)) {
        let mut view = self.view(face);
        change(&mut view);
        self.view = Some(view);
        settings::keep_view(&self.place, view);
        self.scroll_to = self.last.clone();
    }

    /// Takes in what the threads have found, and puts it in order.
    pub fn tick(&mut self, ctx: &Context, face: &Face) {
        if let Some(news) = self.reader.as_ref().and_then(Reader::news) {
            match news {
                News::Some(part) if !self.ready => self.all = part,
                News::Some(_) => {}
                News::All(all) => {
                    if !self.ready && self.view.is_none() {
                        self.fitting = fitting(&self.place, &all);
                    }
                    (self.all, self.ready, self.trouble) = (all, true, None);
                }
                News::Trouble(why) => {
                    self.trouble = Some(why);
                    self.all.clear();
                }
            }
            self.dirty = true;
        }
        if let Some(at) = self.reread {
            const EACH: Duration = Duration::from_millis(500);
            let asked = self.since.is_some_and(|s| s > at && s.elapsed() < EACH);
            if at.elapsed() > Duration::from_secs(8) {
                self.reread = None;
            } else if at.elapsed() > EACH && !asked && self.ready {
                self.reader = Reader::new(ctx, &self.place);
                self.since = Some(Instant::now());
            }
            ctx.request_repaint_after(EACH);
        }
        const PAUSE: Duration = Duration::from_millis(220);
        if let Some(at) = self.typed_at {
            if at.elapsed() < PAUSE {
                ctx.request_repaint_after(PAUSE);
            } else {
                self.typed_at = None;
                if let Some(folder) = self.place.folder().filter(|_| self.is_finding()) {
                    self.finder = Some(Finder::new(ctx, folder, &self.typed, face.hidden));
                }
            }
        }
        if let Some(finder) = &mut self.finder {
            let news = finder.news();
            if !finder.done {
                ctx.request_repaint_after(Duration::from_millis(200));
            }
            if !news.is_empty() {
                self.found.extend(news);
                self.dirty = true;
            }
        }
        let now = (*face, self.view(face));
        if self.seen != Some(now) {
            self.seen = Some(now);
            self.dirty = true;
        }
        // Whoever sorts by what is in the files needs it of all of them. They take their places as it comes.
        let new = self.facts.tick();
        if self.view(face).by.is_inside() {
            const EACH: Duration = Duration::from_millis(400);
            if self.dirty {
                let Self { facts, all, found, .. } = self;
                for entry in all.iter().chain(&*found) {
                    facts.ask(ctx, entry);
                }
            }
            if new || self.sorted.is_some() {
                let since = *self.sorted.get_or_insert_with(Instant::now);
                if self.facts.waiting == 0 || since.elapsed() > EACH {
                    (self.dirty, self.sorted) = (true, None);
                } else {
                    ctx.request_repaint_after(EACH);
                }
            }
        }
        if std::mem::take(&mut self.dirty) {
            self.arrange(face);
        }
    }

    fn arrange(&mut self, face: &Face) {
        let view = self.view(face);
        let wanted = (self.is_finding() && !self.goes_below()).then(|| Wanted::new(&self.typed));
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let shown = |e: &Entry| (face.hidden || !e.hidden) && wanted.as_ref().is_none_or(|w| w.fits(&e.name));
        self.groups = order(self.entries(), shown, |e| self.facts.get(e).map(|k| &**k), view.by, view.down, view.group, now);
        self.flat = self.groups.iter().flat_map(|g| g.1.iter().copied()).collect();
        let there: HashSet<&str> = self.flat.iter().map(|i| self.entries()[*i].path.as_str()).collect();
        let gone: Vec<String> = self.chosen.iter().filter(|c| !there.contains(c.as_str())).cloned().collect();
        let found = self.waited.as_ref().map(|(paths, ..)| paths.iter().filter_map(|p| there.iter().find(|t| t.eq_ignore_ascii_case(p)).map(|t| (*t).to_owned())).collect::<Vec<_>>());
        let new = self.new_from.as_ref().and_then(|(before, _)| there.iter().find(|t| !before.contains(**t)).map(|t| (*t).to_owned()));
        for path in gone {
            self.chosen.remove(&path);
        }
        const PATIENCE: Duration = Duration::from_secs(6);
        if let Some(found) = found
            && !found.is_empty()
            && let Some((_, _, name)) = self.waited.take()
        {
            self.choose_these(found.clone());
            if name {
                self.rename(&found[0], face);
            }
        } else if self.waited.as_ref().is_some_and(|w| w.1.elapsed() > PATIENCE) {
            self.waited = None;
        }
        if let Some(new) = new {
            self.new_from = None;
            self.choose_these(vec![new.clone()]);
            self.rename(&new, face);
        } else if self.new_from.as_ref().is_some_and(|n| n.1.elapsed() > PATIENCE) {
            self.new_from = None;
        }
    }

    pub fn at(&self, n: usize) -> Option<&Entry> {
        self.entries().get(*self.flat.get(n)?)
    }

    pub fn place_of(&self, path: &str) -> Option<usize> {
        self.flat.iter().position(|i| self.entries()[*i].path == path)
    }

    /// What is chosen, in the order it is shown.
    pub fn picked(&self) -> Vec<Entry> {
        if self.chosen.is_empty() {
            return Vec::new();
        }
        self.flat.iter().map(|i| &self.entries()[*i]).filter(|e| self.chosen.contains(&e.path)).cloned().collect()
    }

    /// The pictures and PDFs in the order of the list, as the Viewer goes through them.
    pub fn pictures(&self) -> Vec<&Entry> {
        self.shown(false)
    }

    /// The same, or the texts, which are gone through among themselves.
    pub fn shown(&self, texts: bool) -> Vec<&Entry> {
        let shown = |e: &&Entry| !e.dir && !e.far && e.id.is_none() && crate::viewer::is_shown(&e.name) && crate::viewer::is_written(&e.name) == texts;
        (0..self.flat.len()).filter_map(|n| self.at(n)).filter(shown).collect()
    }

    /// The next thing in the list, or the one before, however the list looks.
    pub fn step_one(&mut self, on: bool) {
        let count = self.flat.len();
        if let Some(now) = self.last.as_deref().and_then(|l| self.place_of(l)) {
            self.choose(if on { (now + 1).min(count - 1) } else { now.saturating_sub(1) }, false, false);
            self.scroll_to = self.last.clone();
        }
    }

    /// A name is being typed, in which a space is a letter.
    pub fn is_typing(&self) -> bool {
        self.letters.1.is_some_and(|t| t.elapsed() < Duration::from_secs(1))
    }

    pub fn whats(&self) -> Vec<What> {
        self.picked().iter().map(Entry::what).collect()
    }

    // --- Choosing ---

    pub fn choose_these(&mut self, paths: Vec<String>) {
        self.last = paths.first().cloned();
        self.anchor = self.last.clone();
        self.scroll_to = self.last.clone();
        self.chosen = paths.into_iter().collect();
    }

    /// As in Explorer: one, one more with Ctrl, or all up to there with Shift.
    pub fn choose(&mut self, n: usize, add: bool, range: bool) {
        let Some(path) = self.at(n).map(|e| e.path.clone()) else { return };
        self.keep_choice();
        let from = self.anchor.as_deref().and_then(|a| self.place_of(a));
        match from {
            Some(from) if range => {
                if !add {
                    self.chosen.clear();
                }
                let all: Vec<String> = (from.min(n)..=from.max(n)).filter_map(|i| self.at(i)).map(|e| e.path.clone()).collect();
                self.chosen.extend(all);
            }
            _ if add => {
                if !self.chosen.remove(&path) {
                    self.chosen.insert(path.clone());
                }
                self.anchor = Some(path.clone());
            }
            _ => {
                self.chosen = BTreeSet::from([path.clone()]);
                self.anchor = Some(path.clone());
            }
        }
        self.last = Some(path);
    }

    /// From now on nothing that was begun before chooses something else. The next key might delete it.
    fn keep_choice(&mut self) {
        (self.chose, self.waited) = (Some(Instant::now()), None);
    }

    pub fn choose_all(&mut self) {
        self.keep_choice();
        self.chosen = self.flat.iter().map(|i| self.entries()[*i].path.clone()).collect();
    }

    pub fn choose_others(&mut self) {
        self.chosen = self.flat.iter().map(|i| self.entries()[*i].path.clone()).filter(|p| !self.chosen.contains(p)).collect();
    }

    /// Moves the frame of the keys by so many things.
    pub fn step(&mut self, by: Step, add: bool, range: bool) {
        let count = self.flat.len();
        if count == 0 {
            return;
        }
        let now = self.last.as_deref().and_then(|l| self.place_of(l));
        let to = match now {
            Some(now) => self.grid.step(now, by),
            None if by == Step::End => count - 1,
            None => 0,
        };
        if range {
            self.choose(to, add, true);
        } else if add {
            // Only the frame moves. The space bar chooses.
            self.last = self.at(to).map(|e| e.path.clone());
        } else {
            self.choose(to, false, false);
        }
        self.scroll_to = self.last.clone();
    }

    /// Goes to the next name that begins with what was typed.
    pub fn type_ahead(&mut self, text: &str) {
        const PAUSE: Duration = Duration::from_secs(1);
        if self.letters.1.is_none_or(|t| t.elapsed() > PAUSE) {
            self.letters.0.clear();
        }
        self.letters.1 = Some(Instant::now());
        self.letters.0 += text;
        let typed = self.letters.0.clone();
        // The same letter again goes to the next one.
        let mut letters = typed.chars();
        let first = letters.next();
        let same = letters.all(|c| Some(c) == first);
        let wanted = if same { first.map(String::from).unwrap_or_default() } else { typed.clone() };
        let now = self.last.as_deref().and_then(|l| self.place_of(l));
        let start = now.map_or(0, |n| if same { n + 1 } else { n });
        let count = self.flat.len();
        let hit = (0..count).map(|d| (start + d) % count).find(|n| self.at(*n).is_some_and(|e| starts_with(&e.name, &wanted)));
        if let Some(n) = hit {
            self.choose(n, false, false);
            self.scroll_to = self.last.clone();
        }
    }

    // --- The frame around things ---

    pub fn begin_marquee(&mut self, at: Pos2, add: bool) {
        self.keep_choice();
        if !add {
            self.chosen.clear();
        }
        self.marquee = Some(Marquee { from: at, to: at, before: self.chosen.clone() });
    }

    pub fn move_marquee(&mut self, to: Pos2) {
        let Some(marquee) = &mut self.marquee else { return };
        marquee.to = to;
        let frame = Rect::from_two_pos(marquee.from, to);
        let mut chosen = marquee.before.clone();
        let within = self.grid.within(frame);
        chosen.extend(within.into_iter().filter_map(|n| self.at(n)).map(|e| e.path.clone()));
        self.chosen = chosen;
    }

    // --- Names ---

    pub fn rename(&mut self, path: &str, face: &Face) {
        if let Some(entry) = self.entries().iter().find(|e| e.path == path) {
            self.renaming = Some(Renaming { path: path.to_owned(), text: entry.shown(face.endings).to_owned(), begin: true, wrong: None });
            self.scroll_to = Some(path.to_owned());
        }
    }

    /// The new names, when they are right. With several they get numbers.
    pub fn renamed(&mut self, face: &Face) -> Option<Vec<(What, String)>> {
        let renaming = self.renaming.as_ref()?;
        let entry = self.entries().iter().find(|e| e.path == renaming.path)?.clone();
        let typed = renaming.text.trim().to_owned();
        if typed == entry.shown(face.endings) {
            self.renaming = None;
            return None;
        }
        if let Some(wrong) = crate::explorer::work::wrong_name(&typed) {
            self.renaming.as_mut()?.wrong = Some(wrong);
            return None;
        }
        // An end that is not shown stays as it is.
        let hidden_end = entry.name.strip_prefix(entry.shown(face.endings)).unwrap_or_default().to_owned();
        let whole = format!("{typed}{hidden_end}");
        self.renaming = None;
        let mut all = self.picked();
        if all.len() < 2 || !all.iter().any(|e| e.path == entry.path) {
            return Some(vec![(entry.what(), whole)]);
        }
        // The one that was typed at comes first.
        all.sort_by_key(|e| e.path != entry.path);
        Some(all.iter().zip(numbered(&whole, &all)).map(|(e, name)| (e.what(), name)).collect())
    }

    /// The folder that new things go to.
    pub fn target(&self) -> Option<String> {
        self.place.folder().map(str::to_owned)
    }

    /// The folder a thing is in, seen from this one, as the way down to here is the same for all.
    pub fn from_here(&self, entry: &Entry) -> String {
        let folder = if entry.from.is_empty() { folder_of(&entry.path).unwrap_or_default() } else { entry.from.clone() };
        let Some(here) = self.place.folder().map(|h| h.trim_end_matches('\\')) else { return folder };
        match folder.to_lowercase().strip_prefix(&here.to_lowercase()) {
            Some("" | "\\") => self.title(),
            // Small letters can take more or less room, but not in the same way down.
            Some(rest) if rest.starts_with('\\') => folder.get(here.len() + 1..).unwrap_or(&folder).to_owned(),
            _ => folder,
        }
    }

    pub fn title(&self) -> String {
        self.place.name()
    }
}

/// "trip.jpg", "trip (1).jpg" and so on, each with the end that it had.
fn numbered(name: &str, all: &[Entry]) -> Vec<String> {
    let stem = match name.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() && !all[0].dir => stem,
        _ => name,
    };
    all.iter()
        .enumerate()
        .map(|(i, e)| {
            let end = match last_name(&e.name).rsplit_once('.') {
                Some((s, end)) if !s.is_empty() && !e.dir => format!(".{end}"),
                _ => String::new(),
            };
            match i {
                0 => name.to_owned(),
                _ => format!("{stem} ({i}){end}"),
            }
        })
        .collect()
}

/// A folder of pictures or films shows them.
fn fitting(place: &Place, all: &[Entry]) -> Option<How> {
    let shown: Vec<&Entry> = all.iter().filter(|e| !e.hidden).collect();
    let files = shown.iter().filter(|e| !e.dir).count();
    let seen = |e: &&&Entry| !e.dir && (Look::of(&e.name) == Look::Picture || library::is_media(&e.name) && !library::is_audio(&e.name));
    match () {
        _ if matches!(place, Place::Shell(p, _) if p == crate::explorer::place::NETWORK) => Some(How::Icons(64)),
        _ if files >= 3 && shown.iter().filter(seen).count() * 10 >= shown.len() * 7 => Some(How::Icons(128)),
        _ => None,
    }
}

// --- Where things stand ---

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Left,
    Right,
    Up,
    Down,
    Page(bool),
    Begin,
    End,
}

/// The places of all things in the list, without going through them. Counted from the reading side,
/// so that it is the same in both languages.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Grid {
    pub columns: usize,
    pub cell: Vec2,
    /// Between the cells, and at the sides.
    pub gap: f32,
    pub head: f32,
    pub groups: Vec<Part>,
    pub height: f32,
    /// How much of it is seen at once.
    pub seen: f32,
    pub width: f32,
    pub farsi: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub top: f32,
    pub first: usize,
    pub count: usize,
}

impl Grid {
    /// `cell` is the least width of one. They grow to fill the row, but for pictures, which only move apart.
    pub fn new(groups: &Ordered, width: f32, seen: f32, cell: Vec2, gap: f32, one: bool, farsi: bool) -> Self {
        let columns = if one { 1 } else { (((width - gap) / (cell.x + gap)).floor() as usize).max(1) };
        let wide = (width - gap * (columns + 1) as f32) / columns as f32;
        let head = if groups.len() > 1 || groups.first().is_some_and(|g| !g.0.is_empty()) { 38.0 } else { 0.0 };
        let mut grid = Self { columns, cell: vec2(wide, cell.y), gap, head, groups: Vec::with_capacity(groups.len()), height: gap, seen, width, farsi };
        let mut first = 0;
        for (_, list) in groups {
            grid.groups.push(Part { top: grid.height, first, count: list.len() });
            grid.height += head + list.len().div_ceil(columns) as f32 * (cell.y + gap);
            first += list.len();
        }
        grid
    }

    fn count(&self) -> usize {
        self.groups.last().map_or(0, |g| g.first + g.count)
    }

    fn group_of(&self, n: usize) -> Option<usize> {
        self.groups.partition_point(|g| g.first <= n).checked_sub(1).filter(|_| n < self.count())
    }

    /// Where a thing stands, from the top left corner of the list.
    pub fn rect(&self, n: usize) -> Option<Rect> {
        let group = &self.groups[self.group_of(n)?];
        let (row, column) = ((n - group.first) / self.columns, (n - group.first) % self.columns);
        let x = self.gap + column as f32 * (self.cell.x + self.gap);
        let x = if self.farsi { self.width - x - self.cell.x } else { x };
        Some(Rect::from_min_size(pos2(x, group.top + self.head + row as f32 * (self.cell.y + self.gap)), self.cell))
    }

    /// The things of all rows between two heights.
    pub fn rows_between(&self, top: f32, bottom: f32) -> Vec<usize> {
        let mut all = Vec::new();
        let start = self.groups.partition_point(|g| g.top <= top).saturating_sub(1);
        for group in &self.groups[start..] {
            if group.top > bottom {
                break;
            }
            let each = self.cell.y + self.gap;
            let begin = group.top + self.head;
            let first = ((top - begin) / each).floor().max(0.0) as usize * self.columns;
            let last = (((bottom - begin) / each).ceil().max(0.0) as usize * self.columns).min(group.count);
            all.extend((first..last).map(|i| group.first + i));
        }
        all
    }

    /// Those that a frame touches.
    pub fn within(&self, frame: Rect) -> Vec<usize> {
        self.rows_between(frame.top(), frame.bottom()).into_iter().filter(|n| self.rect(*n).is_some_and(|r| r.intersects(frame))).collect()
    }

    pub fn step(&self, now: usize, by: Step) -> usize {
        let count = self.count();
        let last = count.saturating_sub(1);
        let on = |down: bool, rows: usize| {
            let Some(at) = self.group_of(now) else { return now };
            let group = &self.groups[at];
            let column = (now - group.first) % self.columns;
            let row = (now - group.first) / self.columns;
            if down {
                let rows_here = group.count.div_ceil(self.columns);
                match self.groups.get(at + 1) {
                    _ if row + rows < rows_here => (now + rows * self.columns).min(group.first + group.count - 1),
                    Some(next) => next.first + column.min(next.count.saturating_sub(1)),
                    None => if self.columns == 1 { last } else { now },
                }
            } else if row >= rows {
                now - rows * self.columns
            } else {
                match at.checked_sub(1).map(|a| &self.groups[a]) {
                    Some(above) if above.count > 0 => {
                        let start = above.first + (above.count - 1) / self.columns * self.columns;
                        (start + column).min(above.first + above.count - 1)
                    }
                    _ => if self.columns == 1 { 0 } else { now },
                }
            }
        };
        let page = ((self.seen / (self.cell.y + self.gap)).floor() as usize).saturating_sub(1).max(1);
        // The arrows go where they point, also when the list begins at the right.
        let next = |forward: bool| if forward { (now + 1).min(last) } else { now.saturating_sub(1) };
        match by {
            Step::Up => on(false, 1),
            Step::Down => on(true, 1),
            Step::Left => next(self.farsi),
            Step::Right => next(!self.farsi),
            Step::Page(down) => on(down, page),
            Step::Begin => 0,
            Step::End => last,
        }
    }
}

/// The order that a click on the title of a column gives. The newest and the biggest come first.
pub fn clicked(view: &mut View, by: By) {
    view.down = if view.by == by { !view.down } else { by.begins_down() };
    view.by = by;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    fn grid(counts: &[usize], columns: usize, farsi: bool) -> Grid {
        let mut n = 0;
        let groups = counts.iter().map(|c| (format!("g{c}"), { n += c; (n - c..n).collect() })).collect();
        Grid::new(&groups, columns as f32 * 110.0 + 10.0, 400.0, vec2(100.0, 50.0), 10.0, columns == 1, farsi)
    }

    #[test]
    fn things_stand_in_rows() {
        let g = grid(&[5, 2], 3, false);
        assert_eq!((g.columns, g.cell), (3, vec2(100.0, 50.0)));
        assert_eq!(g.rect(0).unwrap().min, pos2(10.0, 48.0));
        assert_eq!(g.rect(4).unwrap().min, pos2(120.0, 108.0));
        // Below the heading of the next group.
        assert_eq!(g.rect(5).unwrap().min, pos2(10.0, 168.0 + 38.0));
        assert_eq!(g.rect(7), None);
        assert_eq!(g.height, 266.0);
        assert_eq!(grid(&[5, 2], 3, true).rect(0).unwrap().right(), 330.0);
        assert_eq!(g.rows_between(0.0, 60.0), [0, 1, 2]);
        assert_eq!(g.rows_between(110.0, 400.0), [3, 4, 5, 6]);
        assert_eq!(g.within(Rect::from_min_max(pos2(130.0, 60.0), pos2(200.0, 120.0))), [1, 4]);
    }

    #[test]
    fn the_arrows_go_where_they_point() {
        let g = grid(&[5, 2], 3, false);
        assert_eq!(g.step(0, Step::Down), 3);
        assert_eq!(g.step(2, Step::Down), 4);
        assert_eq!(g.step(4, Step::Down), 6);
        assert_eq!(g.step(6, Step::Up), 4);
        assert_eq!(g.step(5, Step::Up), 3);
        assert_eq!((g.step(0, Step::Right), g.step(0, Step::Left), g.step(6, Step::Right)), (1, 0, 6));
        assert_eq!(grid(&[5], 3, true).step(0, Step::Left), 1);
        let one = grid(&[40], 1, false);
        assert_eq!((one.step(39, Step::Page(false)), one.step(0, Step::Page(true)), one.step(38, Step::Page(true))), (34, 5, 39));
    }

    #[test]
    fn a_tab_goes_through_folders() {
        let folder = Scratch::new("explorer tab");
        for name in ["b.txt", "a.txt", "c.jpg"] {
            std::fs::write(folder.join(name), name).unwrap();
        }
        std::fs::create_dir(folder.join("deep")).unwrap();
        std::fs::write(folder.join(r"deep\apple.txt"), "x").unwrap();
        let (ctx, face) = (Context::default(), Face { hidden: false, endings: true, ours: true, preview: false, side: true, table: None, view: View::default() });
        let path = |p: &str| folder.join(p).to_string_lossy().into_owned();
        let top = Place::Folder(folder.to_string_lossy().into_owned());
        let mut tab = Browse::new(&ctx, top.clone());
        let wait = |tab: &mut Browse, what: &dyn Fn(&Browse) -> bool| {
            let since = Instant::now();
            while !what(tab) {
                tab.tick(&ctx, &face);
                assert!(since.elapsed() < Duration::from_secs(10), "it never came");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let names = |tab: &Browse| (0..tab.flat.len()).map(|n| tab.at(n).unwrap().name.clone()).collect::<Vec<_>>();
        wait(&mut tab, &|t| t.ready);
        assert_eq!(names(&tab), ["deep", "a.txt", "b.txt", "c.jpg"]);

        tab.choose(1, false, false);
        tab.choose(3, false, true);
        assert_eq!(tab.picked().len(), 3);
        tab.choose(2, true, false);
        assert_eq!(tab.picked().iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["a.txt", "c.jpg"]);
        tab.type_ahead("b");
        assert_eq!(tab.chosen.iter().collect::<Vec<_>>(), [&path("b.txt")]);

        // Into the folder and up again, where it is chosen.
        tab.go(&ctx, Place::Folder(path("deep")));
        wait(&mut tab, &|t| t.ready && !t.flat.is_empty());
        assert_eq!(names(&tab), ["apple.txt"]);
        tab.up(&ctx);
        wait(&mut tab, &|t| !t.chosen.is_empty());
        assert_eq!((tab.place.clone(), tab.chosen.first().cloned()), (top, Some(path("deep"))));
        assert_eq!(tab.can_go(), [true, false]);
        tab.back(&ctx);
        assert_eq!((tab.place.folder().map(str::to_owned), tab.can_go()), (Some(path("deep")), [true, true]));
        tab.back(&ctx);
        wait(&mut tab, &|t| t.ready);

        // Names below are found too.
        tab.typed = "ap".into();
        tab.typed_anew();
        wait(&mut tab, &|t| t.finder.as_ref().is_some_and(|f| f.done) && !t.flat.is_empty());
        assert_eq!(names(&tab), ["apple.txt"]);
        tab.typed.clear();
        tab.typed_anew();
        tab.tick(&ctx, &face);
        assert_eq!(names(&tab).len(), 4);

        // A new file is chosen, and its name can be typed at once.
        tab.expect_new();
        std::fs::write(folder.join("new.txt"), "").unwrap();
        wait(&mut tab, &|t| t.renaming.is_some());
        let renaming = tab.renaming.as_mut().unwrap();
        assert_eq!((renaming.path.as_str(), renaming.text.as_str()), (path("new.txt").as_str(), "new.txt"));
        renaming.text = "x/y".into();
        assert!(tab.renamed(&face).is_none() && tab.renaming.as_ref().unwrap().wrong.is_some());
        tab.renaming.as_mut().unwrap().text = "z.txt".into();
        assert_eq!(tab.renamed(&face).unwrap()[0].1, "z.txt");
    }

    #[test]
    fn several_get_numbers() {
        let of = |n: &str, dir| Entry { name: n.into(), dir, ..Entry::default() };
        assert_eq!(numbered("trip.jpg", &[of("a.jpg", false), of("b.png", false), of("c", true)]), ["trip.jpg", "trip (1).png", "trip (2)"]);
        assert_eq!(numbered("v1.2", &[of("a", true), of("b", true)]), ["v1.2", "v1.2 (1)"]);
    }

    #[test]
    fn pictures_are_shown_as_pictures() {
        let of = |n: &str| Entry { name: n.into(), ..Entry::default() };
        let place = Place::Folder("C:\\x".into());
        assert_eq!(fitting(&place, &[of("a.jpg"), of("b.png"), of("c.mp4"), of("d.txt")]), Some(How::Icons(128)));
        assert_eq!(fitting(&place, &[of("a.jpg"), of("b.txt"), of("c.txt")]), None);
    }
}
