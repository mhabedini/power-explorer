//! The icons of files, and small pictures of what is in them. Windows makes both, on threads beside the
//! window. What was asked for last comes first, as that is in view.

use super::list::Entry;
use super::{What, lock};
use crate::media::tags;
use crate::search::things;
use crate::win;
use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{DeleteObject, HGDIOBJ};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHIL_EXTRALARGE, SHIL_JUMBO, SHIL_LARGE, SHIL_SMALL, SIIGBF, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY, SIIGBF_RESIZETOFIT, SIIGBF_THUMBNAILONLY,
};
use windows::core::Interface;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Of {
    /// By the ending alone, so that the file is not touched.
    Ending(String),
    Folder,
    /// The icon of just this one, and when it was changed.
    One(What, u64),
    /// What is in it.
    Inside(What, u64),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Key {
    of: Of,
    side: u16,
}

#[derive(Default)]
struct Queue {
    jobs: Mutex<(Vec<Key>, bool)>,
    news: Condvar,
}

type Answer = (Key, Option<ColorImage>);

pub struct Pictures {
    ready: HashMap<Key, (Option<TextureHandle>, u64)>,
    asked: HashSet<Key>,
    queue: Arc<Queue>,
    tell: Sender<Answer>,
    news: Receiver<Answer>,
    started: bool,
    turn: u64,
}

const WORKERS: usize = 3;
const MOST_WAITING: usize = 600;
const MOST_READY: usize = 1500;

impl Default for Pictures {
    fn default() -> Self {
        let (tell, news) = channel();
        Self { ready: HashMap::new(), asked: HashSet::new(), queue: Arc::default(), tell, news, started: false, turn: 0 }
    }
}

impl Drop for Pictures {
    fn drop(&mut self) {
        lock(&self.queue.jobs).1 = true;
        self.queue.news.notify_all();
    }
}

/// Files that carry an icon of their own.
fn has_own(entry: &Entry) -> bool {
    entry.id.is_some() || entry.own || matches!(entry.ending().as_str(), "exe" | "lnk" | "ico" | "url" | "cur" | "ani" | "scr" | "msc" | "appref-ms" | "cpl")
}

impl Pictures {
    fn start(&mut self, ctx: &egui::Context) {
        if std::mem::replace(&mut self.started, true) {
            return;
        }
        for _ in 0..WORKERS {
            let (queue, tell, ctx) = (self.queue.clone(), self.tell.clone(), ctx.clone());
            std::thread::spawn(move || {
                win::with_shell(|| {
                    loop {
                        let key = {
                            let mut jobs = lock(&queue.jobs);
                            loop {
                                if jobs.1 {
                                    return;
                                }
                                match jobs.0.pop() {
                                    Some(key) => break key,
                                    None => jobs = queue.news.wait(jobs).unwrap_or_else(|e| e.into_inner()),
                                }
                            }
                        };
                        let image = made(&key);
                        if tell.send((key, image)).is_err() {
                            return;
                        }
                        ctx.request_repaint();
                    }
                });
            });
        }
    }

    /// Once for each picture of the window.
    pub fn tick(&mut self, ctx: &egui::Context) {
        self.turn += 1;
        // A few at a time, so that scrolling stays smooth.
        for (key, image) in self.news.try_iter().take(48).collect::<Vec<_>>() {
            let texture = image.map(|i| ctx.load_texture("file", i, TextureOptions::LINEAR));
            self.asked.remove(&key);
            self.ready.insert(key, (texture, self.turn));
        }
        if self.ready.len() > MOST_READY {
            let mut ages: Vec<u64> = self.ready.values().map(|v| v.1).collect();
            ages.sort_unstable();
            let old = ages[ages.len() / 3];
            let now = self.turn;
            self.ready.retain(|_, v| v.1 > old || v.1 == now);
        }
    }

    /// `None` while it is not there. Then it is asked for.
    fn get(&mut self, ctx: &egui::Context, key: Key) -> Option<Option<TextureHandle>> {
        if let Some((texture, used)) = self.ready.get_mut(&key) {
            *used = self.turn;
            return Some(texture.clone());
        }
        if self.asked.insert(key.clone()) {
            self.start(ctx);
            let mut jobs = lock(&self.queue.jobs);
            jobs.0.push(key);
            if jobs.0.len() > MOST_WAITING {
                // Far out of view by now. It is asked for again when it comes back.
                for old in jobs.0.drain(..MOST_WAITING / 2) {
                    self.asked.remove(&old);
                }
            }
            drop(jobs);
            self.queue.news.notify_one();
        }
        None
    }

    /// The icon, `side` points wide. That of its kind stands in for its own while that is on its way.
    pub fn icon(&mut self, ctx: &egui::Context, entry: &Entry, side: f32) -> Option<TextureHandle> {
        let side = (side * ctx.pixels_per_point()).round() as u16;
        if has_own(entry)
            && let Some(Some(own)) = self.get(ctx, Key { of: Of::One(entry.what(), entry.time), side })
        {
            return Some(own);
        }
        let of = if entry.dir { Of::Folder } else { Of::Ending(entry.ending()) };
        self.get(ctx, Key { of, side }).flatten()
    }

    /// A small picture of what is in it, when Windows can make one.
    pub fn inside(&mut self, ctx: &egui::Context, entry: &Entry, side: f32) -> Option<TextureHandle> {
        // Reading what is in the cloud would fetch it.
        if entry.far || entry.id.is_some() || entry.size == 0 && !entry.dir {
            return None;
        }
        let pixels = (side * ctx.pixels_per_point()) as u16;
        // Few sizes, so that a small change of the size does not make all anew.
        let side = [64, 96, 128, 192, 256, 384, 512, 768, 1024].into_iter().find(|s| *s >= pixels).unwrap_or(1024);
        self.get(ctx, Key { of: Of::Inside(entry.what(), entry.time), side }).flatten()
    }
}

fn made(key: &Key) -> Option<ColorImage> {
    let list = match key.side {
        ..=24 => SHIL_SMALL,
        25..=40 => SHIL_LARGE,
        41..=64 => SHIL_EXTRALARGE,
        _ => SHIL_JUMBO,
    };
    match &key.of {
        Of::Ending(end) => things::by_name(&if end.is_empty() { "a".to_owned() } else { format!("a.{end}") }, false, list),
        Of::Folder => things::by_name("folder", true, list),
        Of::One(what, _) => of_windows(what, key.side, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK),
        // A folder shows what is in it, as in Explorer.
        Of::Inside(what, _) => {
            let is_folder = std::path::Path::new(&what.path).is_dir();
            of_windows(what, key.side, if is_folder { SIIGBF_RESIZETOFIT } else { SIIGBF_THUMBNAILONLY }).or_else(|| {
                // Windows knows fewer kinds than the Viewer.
                let ours = !is_folder && what.id.is_none() && crate::viewer::is_shown(&what.path) && (!crate::viewer::is_written(&what.path) || crate::viewer::is_novel(&what.path) || crate::viewer::is_font(&what.path) || crate::viewer::is_model(&what.path));
                let wish = crate::viewer::worker::Wish { file: what.path.clone().into(), page: None, most: key.side.into() };
                ours.then(|| crate::viewer::worker::once(&wish, true).ok()).flatten().map(|r| r.1)
            })
        }
    }
}

fn of_windows(what: &What, side: u16, how: SIIGBF) -> Option<ColorImage> {
    unsafe {
        let item: IShellItemImageFactory = what.item().ok()?.cast().ok()?;
        let bitmap = item.GetImage(SIZE { cx: i32::from(side), cy: i32::from(side) }, how).ok()?;
        let image = tags::pixels(bitmap);
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
        image
    }
}

/// What Windows knows of a picture, film or song.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct About {
    pub points: Option<[u32; 2]>,
    /// Seconds.
    pub length: Option<f64>,
}

pub fn about(path: &str) -> About {
    use windows::Win32::UI::Shell::IShellItem2;
    use windows::Win32::UI::Shell::PropertiesSystem::PSGetPropertyKeyFromName;
    use windows::core::w;
    unsafe {
        let Some(item) = What::file(path).item().ok().and_then(|i| i.cast::<IShellItem2>().ok()) else { return About::default() };
        let number = |name| {
            let mut key = Default::default();
            PSGetPropertyKeyFromName(name, &mut key).ok()?;
            item.GetUInt32(&key).ok().filter(|n| *n > 0)
        };
        let both = |wide, high| Some([number(wide)?, number(high)?]);
        let points = both(w!("System.Image.HorizontalSize"), w!("System.Image.VerticalSize")).or_else(|| both(w!("System.Video.FrameWidth"), w!("System.Video.FrameHeight")));
        let mut key = Default::default();
        let length = PSGetPropertyKeyFromName(w!("System.Media.Duration"), &mut key).and_then(|()| item.GetUInt64(&key)).ok();
        // It counts in tenths of a millionth.
        About { points, length: length.filter(|l| *l > 0).map(|l| l as f64 / 1e7) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    #[test]
    fn files_have_icons_and_pictures() {
        let folder = Scratch::new("explorer pictures");
        let file = folder.join("a.png");
        crate::tour::write_png(&file, &ColorImage::filled([300, 200], egui::Color32::RED)).unwrap();
        let what = What::file(file.to_string_lossy());
        win::with_shell(|| {
            let side = |of: Of, side| made(&Key { of, side }).map(|i| i.width().max(i.height()));
            assert!(side(Of::Ending("txt".into()), 16).is_some_and(|w| w <= 32));
            assert!(side(Of::Folder, 256).is_some_and(|w| w >= 48));
            assert!(side(Of::One(What::file(r"C:\Windows\explorer.exe"), 0), 64).is_some());
            let small = made(&Key { of: Of::Inside(what, 0), side: 96 }).unwrap();
            assert_eq!(small.width(), 96);
            assert_eq!(small.pixels()[small.pixels().len() / 2].r(), 255);
            assert_eq!(about(&file.to_string_lossy()), About { points: Some([300, 200]), length: None });
            assert_eq!(side(Of::Inside(What::file(folder.join("no.png").to_string_lossy()), 0), 96), None);
        });
    }
}
