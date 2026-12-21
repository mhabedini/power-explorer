//! The columns of the list with details: which there are, how wide each is, and what stands in those that say more of
//! a file than its folder does.

use super::list::{By, Entry};
use super::{What, lock};
use crate::win;
use eframe::egui::Context;
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::UI::Shell::IShellItem2;
use windows::Win32::UI::Shell::PropertiesSystem::PSGetPropertyKeyFromName;
use windows::core::{HSTRING, Interface};

/// All that can be shown, in the order of the menu: its name, and how wide it is at first.
pub const ALL: [(By, &str, f32); 14] = [
    (By::Name, "Name", 320.0),
    // Only shown where the things are not all in one folder.
    (By::From, "Folder", 240.0),
    (By::Changed, "Changed", 150.0),
    (By::Kind, "Kind", 160.0),
    (By::Size, "Size", 96.0),
    (By::Made, "Created", 150.0),
    (By::Opened, "Last opened", 150.0),
    (By::Ending, "Ending", 80.0),
    (By::Length, "Length", 90.0),
    (By::Points, "Points", 120.0),
    (By::Taken, "Taken", 150.0),
    (By::Title, "Title", 200.0),
    (By::Artist, "Artist", 160.0),
    (By::Album, "Album", 160.0),
];

const LEAST: f32 = 50.0;
const LEAST_NAME: f32 = 110.0;

/// Which are shown, from the side where one begins to read, and how wide.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Table {
    all: [(By, f32); ALL.len()],
    count: usize,
}

impl Default for Table {
    fn default() -> Self {
        Self::of(&ALL.map(|(by, _, wide)| (by, wide))[..5])
    }
}

impl Table {
    /// The name is always there and first. What cannot be is left out.
    pub fn of(wanted: &[(By, f32)]) -> Self {
        let mut out = Self { all: [(By::Name, 0.0); ALL.len()], count: 0 };
        for by in [By::Name, By::From].into_iter().chain(wanted.iter().map(|w| w.0)) {
            if !out.has(by) {
                let wide = wanted.iter().find(|w| w.0 == by && w.1.is_finite()).map_or(usual(by), |w| w.1);
                out.all[out.count] = (by, wide.clamp(if by == By::Name { LEAST_NAME } else { LEAST }, 1200.0));
                out.count += 1;
            }
        }
        out
    }

    pub fn shown(&self) -> &[(By, f32)] {
        &self.all[..self.count]
    }

    pub fn has(&self, by: By) -> bool {
        self.shown().iter().any(|c| c.0 == by)
    }

    /// Shows one at the end, or takes it away.
    pub fn turn(&self, by: By) -> Self {
        let mut all = self.shown().to_vec();
        if self.has(by) { all.retain(|c| c.0 != by) } else { all.push((by, usual(by))) }
        Self::of(&all)
    }

    pub fn widened(&self, by: By, wide: f32) -> Self {
        Self::of(&self.shown().iter().map(|c| (c.0, if c.0 == by { wide } else { c.1 })).collect::<Vec<_>>())
    }

    /// The two change places.
    pub fn swapped(&self, one: By, other: By) -> Self {
        Self::of(&self.shown().iter().map(|c| *self.shown().iter().find(|o| o.0 == if c.0 == one { other } else if c.0 == other { one } else { c.0 }).unwrap_or(c)).collect::<Vec<_>>())
    }
}

fn usual(by: By) -> f32 {
    ALL.iter().find(|a| a.0 == by).map_or(120.0, |a| a.2)
}

// --- What Windows knows of a file ---

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Known {
    pub points: Option<[u32; 2]>,
    /// In tenths of a millionth of a second.
    pub length: u64,
    /// Seconds since 1970, or 0.
    pub taken: u64,
    pub title: String,
    pub artist: String,
    pub album: String,
}

fn known(path: &str, keys: &[Option<PROPERTYKEY>; 9]) -> Known {
    let Some(item) = What::file(path).item().ok().and_then(|i| i.cast::<IShellItem2>().ok()) else { return Known::default() };
    let number = |at: usize| unsafe { item.GetUInt32(keys[at].as_ref()?) }.ok().filter(|n| *n > 0);
    let text = |at: usize| keys[at].as_ref().and_then(|k| super::taken(unsafe { item.GetString(k) }.ok()?)).unwrap_or_default();
    let both = |wide, high| Some([number(wide)?, number(high)?]);
    let taken = keys[5].as_ref().and_then(|k| unsafe { item.GetFileTime(k) }.ok()).unwrap_or_default();
    Known {
        points: both(0, 1).or_else(|| both(2, 3)),
        length: keys[4].as_ref().and_then(|k| unsafe { item.GetUInt64(k) }.ok()).unwrap_or(0),
        taken: super::list::seconds((u64::from(taken.dwHighDateTime) << 32) | u64::from(taken.dwLowDateTime)),
        title: text(6),
        artist: text(7),
        album: text(8),
    }
}

/// A file as it was at a time.
type Key = (String, u64);

#[derive(Default)]
struct Queue {
    jobs: Mutex<(Vec<Key>, bool)>,
    news: Condvar,
}

/// Files are asked for what is in them only while a column shows it, and on threads beside the window. What was asked for
/// last comes first.
pub struct Facts {
    known: HashMap<Key, Option<Arc<Known>>>,
    queue: Arc<Queue>,
    tell: Sender<(Key, Known)>,
    news: Receiver<(Key, Known)>,
    started: bool,
    /// So many are on their way.
    pub waiting: usize,
}

impl Default for Facts {
    fn default() -> Self {
        let (tell, news) = channel();
        Self { known: HashMap::new(), queue: Arc::default(), tell, news, started: false, waiting: 0 }
    }
}

impl Drop for Facts {
    fn drop(&mut self) {
        let mut jobs = lock(&self.queue.jobs);
        *jobs = (Vec::new(), true);
        self.queue.news.notify_all();
    }
}

impl Facts {
    fn start(&mut self, ctx: &Context) {
        const THREADS: usize = 3;
        if std::mem::replace(&mut self.started, true) {
            return;
        }
        for _ in 0..THREADS {
            let (queue, tell, ctx) = (self.queue.clone(), self.tell.clone(), ctx.clone());
            std::thread::spawn(move || {
                win::with_shell(|| {
                    let keys = ["System.Image.HorizontalSize", "System.Image.VerticalSize", "System.Video.FrameWidth", "System.Video.FrameHeight", "System.Media.Duration", "System.Photo.DateTaken", "System.Title", "System.Music.Artist", "System.Music.AlbumTitle"].map(|name| {
                        let mut key = PROPERTYKEY::default();
                        unsafe { PSGetPropertyKeyFromName(&HSTRING::from(name), &mut key) }.ok().map(|()| key)
                    });
                    loop {
                        let key = {
                            let mut jobs = lock(&queue.jobs);
                            loop {
                                match jobs.0.pop() {
                                    _ if jobs.1 => return,
                                    Some(key) => break key,
                                    None => jobs = queue.news.wait(jobs).unwrap_or_else(|e| e.into_inner()),
                                }
                            }
                        };
                        let known = known(&key.0, &keys);
                        if tell.send((key, known)).is_err() {
                            return;
                        }
                        ctx.request_repaint_after(std::time::Duration::from_millis(30));
                    }
                });
            });
        }
    }

    /// Those of another folder are not wanted any more.
    pub fn clear(&mut self) {
        let left = lock(&self.queue.jobs).0.drain(..).count();
        self.waiting -= left.min(self.waiting);
        self.known.clear();
    }

    /// True when something new came.
    pub fn tick(&mut self) -> bool {
        let mut any = false;
        for (key, known) in self.news.try_iter() {
            self.waiting = self.waiting.saturating_sub(1);
            self.known.insert(key, Some(Arc::new(known)));
            any = true;
        }
        any
    }

    pub fn get(&self, entry: &Entry) -> Option<&Arc<Known>> {
        // Looked for by a key of its own, as a borrowed pair cannot be.
        self.known.get(&(entry.path.clone(), entry.time))?.as_ref()
    }

    /// Asks for one that is not known yet. A file in the cloud would be fetched for it, and folders have nothing.
    pub fn ask(&mut self, ctx: &Context, entry: &Entry) {
        if entry.dir || entry.far || entry.id.is_some() {
            return;
        }
        let key = (entry.path.clone(), entry.time);
        if self.known.contains_key(&key) {
            return;
        }
        self.known.insert(key.clone(), None);
        self.waiting += 1;
        self.start(ctx);
        lock(&self.queue.jobs).0.push(key);
        self.queue.news.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;
    use std::time::{Duration, Instant};

    #[test]
    fn columns_come_go_and_change_places() {
        let table = Table::default();
        let names = |t: &Table| t.shown().iter().map(|c| c.0).collect::<Vec<_>>();
        assert_eq!(names(&table), [By::Name, By::From, By::Changed, By::Kind, By::Size]);
        let more = table.turn(By::Artist);
        assert_eq!((names(&more).last(), more.turn(By::Artist)), (Some(&By::Artist), table));
        assert_eq!(names(&table.turn(By::Name)), names(&table), "the name stays");
        assert_eq!(names(&table.swapped(By::Changed, By::Size)), [By::Name, By::From, By::Size, By::Kind, By::Changed]);
        assert_eq!(table.widened(By::Kind, 1.0).shown()[3], (By::Kind, LEAST));
        assert_eq!(Table::of(&[(By::Size, f32::NAN), (By::Size, 3.0)]).shown()[2].0, By::Size);
        let all = ALL.iter().fold(table, |t, a| if t.has(a.0) { t } else { t.turn(a.0) });
        assert_eq!(all.shown().len(), ALL.len());
    }

    #[test]
    fn files_are_asked_beside_the_window() {
        let folder = Scratch::new("explorer columns");
        let file = folder.join("a.png");
        crate::tour::write_png(&file, &eframe::egui::ColorImage::filled([300, 200], eframe::egui::Color32::RED)).unwrap();
        let entry = super::super::list::entry_of(&file).unwrap();
        let mut facts = Facts::default();
        assert!(facts.get(&entry).is_none());
        facts.ask(&Context::default(), &entry);
        facts.ask(&Context::default(), &entry);
        assert_eq!(facts.waiting, 1);
        let since = Instant::now();
        while !facts.tick() {
            assert!(since.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!((facts.get(&entry).unwrap().points, facts.waiting), (Some([300, 200]), 0));
        assert!(entry.made > 1_600_000_000 && entry.opened > 1_600_000_000);
    }
}
