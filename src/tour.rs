//! `windows-toolbox --tour folder`: visits every page and saves a picture of each, to check the
//! interface without clicking through it. Words after the folder, in any order: a width and a
//! height, `fa`, `dark`, `quick` to leave out the run of the automatic checks, `apps` for the
//! launcher and its apps alone, with no drive search and no check, and `downloads` or `island` for
//! that page.

use crate::i18n;
use crate::model::TestId;
use crate::pages::{self, Nav};
use crate::prefs::{Language, Prefs, Theme};
use eframe::egui::{self, ColorImage};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
pub struct Stop {
    pub nav: Nav,
    /// Also press the page's main button.
    pub start: bool,
    /// Show it as a step of the guided check.
    pub guided: bool,
    /// Wait for the test to end, instead of showing it half way.
    finish: bool,
    pause: Duration,
}

pub struct Tour {
    pub prefs: Prefs,
    pub size: Option<[f32; 2]>,
    /// Only Watch Together, with made-up friends.
    pub rooms: bool,
    /// The cards in the corner are shown.
    pub cards: bool,
    /// The mouse, held at one place of the window for pictures of what it brings up: `TOOLBOX_POINT=x,y`.
    pub pointer: Option<egui::Pos2>,
    /// The list of downloads opens in a window beside the film.
    pub beside: bool,
    folder: PathBuf,
    stops: Vec<Stop>,
    at: usize,
    arrived: Option<Instant>,
    asked: bool,
    saved: Arc<AtomicUsize>,
}

impl Tour {
    pub fn new(folder: &str, words: &[&str]) -> Self {
        let look = |nav| Stop { nav, start: false, guided: false, finish: false, pause: Duration::from_millis(500) };
        let guided = |nav| Stop { guided: true, ..look(nav) };
        let mut stops = vec![look(Nav::Home), look(Nav::Overview)];
        // The question what to check, then each answer to it.
        stops.extend([Stop { start: true, ..look(Nav::Overview) }; 3]);
        stops.extend([look(Nav::Settings), look(Nav::Space)]);
        // A search of the Windows drive: under way, done, then all but one copy chosen.
        stops.push(Stop { start: true, pause: Duration::from_secs(3), ..look(Nav::Space) });
        stops.push(Stop { finish: true, ..look(Nav::Space) });
        stops.push(Stop { start: true, ..look(Nav::Space) });
        stops.extend([look(Nav::Music), look(Nav::Video)]);
        // With test files: a video with subtitles, the same with its queue open, then in full screen,
        // then with the menu of its subtitles, then a song.
        if std::env::var_os("TOOLBOX_MEDIA").is_some() {
            stops.extend([4, 2, 2, 1].map(|s| Stop { start: true, pause: Duration::from_secs(s), ..look(Nav::Video) }));
            stops.push(Stop { start: true, pause: Duration::from_secs(3), ..look(Nav::Music) });
            stops.push(look(Nav::Home));
        }
        // With a link: the list of what was saved, the link pasted into the field, the film a moment
        // after it was opened, with its download paused, and the list again.
        if std::env::var_os("TOOLBOX_LINK").is_some() {
            stops.extend([1, 1, 2, 2, 1, 1, 1].map(|s| Stop { start: true, pause: Duration::from_secs(s), ..look(Nav::Video) }));
        }
        // Empty, then what a link is, the list as it comes, each part of the details of a link and
        // of a torrent, the settings, and the question before something is deleted.
        stops.push(look(Nav::Search));
        stops.extend([1, 1].map(|s| Stop { start: true, pause: Duration::from_secs(s), ..look(Nav::Search) }));
        stops.push(look(Nav::Wallpaper));
        stops.push(look(Nav::Island));
        stops.push(Stop { start: true, ..look(Nav::Island) });
        stops.push(look(Nav::Downloads));
        stops.extend([2, 2, 3, 1, 1, 1, 2, 1, 1, 1, 1, 1, 1, 1].map(|s| Stop { start: true, pause: Duration::from_secs(s), ..look(Nav::Downloads) }));
        stops.extend(TestId::all().map(|id| look(Nav::Test(id))));
        stops.push(look(Nav::Report));
        // The notice at the top of Get ready needs a moment to look around.
        stops.push(Stop { pause: Duration::from_secs(2), ..guided(Nav::Prepare) });
        if words.contains(&"quick") {
            stops.extend(pages::steps().into_iter().skip(1).map(guided));
        } else {
            stops.push(Stop { start: true, pause: Duration::from_secs(1), ..guided(Nav::Automatic) });
            stops.push(Stop { pause: Duration::from_secs(40), ..look(Nav::Test(TestId::Processor)) });
            stops.push(look(Nav::Overview));
            stops.push(guided(Nav::Test(TestId::Body)));
            // The window draws with the same graphics chip that the run loads, so see it to the end.
            stops.push(Stop { finish: true, ..guided(Nav::Automatic) });
            stops.push(look(Nav::Overview));
            stops.extend([TestId::Speakers, TestId::Camera, TestId::Graphics].map(|id| look(Nav::Test(id))));
        }
        stops.push(Stop { start: true, pause: Duration::from_secs(1), ..look(Nav::Test(TestId::Screen)) });
        // `apps`: the launcher and the apps, without a drive search or a check, so that nothing is
        // read from the drive but the test files of the players.
        if words.contains(&"apps") {
            let search = |s: &Stop| s.nav == Nav::Space && (s.start || s.finish);
            stops.retain(|s| (!s.nav.in_check() || s.nav == Nav::Overview) && !search(s) && !s.guided);
            // Each page once, but every step of the players.
            let mut seen = Vec::new();
            stops.retain(|s| s.start || s.nav == Nav::Home || !seen.contains(&s.nav) && { seen.push(s.nav); true });
        }
        // `archives`: the launcher, the empty page, then the archive of `TOOLBOX_MEDIA`: its list, the
        // preview, the windows for unpacking and packing, the work, and the settings.
        if words.contains(&"archives") {
            stops = vec![look(Nav::Home), look(Nav::Archives)];
            stops.extend([2; 9].map(|s| Stop { start: true, pause: Duration::from_secs(s), ..look(Nav::Archives) }));
        }
        // `viewer`: the empty page, then the pictures of `TOOLBOX_PICTURES`, one after the other.
        if words.contains(&"viewer") {
            let count = std::env::var("TOOLBOX_PICTURES").map_or(0, |f| {
                let all = |name| crate::viewer::worker::beside(&PathBuf::from(&f).join(name)).len();
                if all("a") > 0 { all("a") } else { all("a.txt") }
            });
            stops = vec![look(Nav::Home), look(Nav::Viewer)];
            stops.extend((0..count + 6).map(|_| Stop { start: true, pause: Duration::from_millis(1600), ..look(Nav::Viewer) }));
        }
        if words.contains(&"island") {
            stops.retain(|s| s.nav == Nav::Island);
            stops.insert(0, look(Nav::Home));
        }
        if words.contains(&"downloads") {
            stops.retain(|s| s.nav == Nav::Downloads);
            stops.insert(4, look(Nav::Home));
            stops.insert(0, look(Nav::Home));
        }
        // `site`: the window for a video of `TOOLBOX_LINK`, and that video in the player, then its menu.
        if words.contains(&"site") {
            let stop = |nav, s| Stop { start: true, pause: Duration::from_secs(s), ..look(nav) };
            stops = vec![look(Nav::Home), stop(Nav::Downloads, 7), stop(Nav::Video, 9), stop(Nav::Video, 1)];
        }
        // `together`: the panel of a room in the video player, from its door to a full room.
        if words.contains(&"together") {
            stops = vec![look(Nav::Video)];
            stops.extend([1, 1, 2, 2, 1, 1, 1].map(|s| Stop { start: true, pause: Duration::from_secs(s), ..look(Nav::Video) }));
        }
        // `wallpaper`: the launcher with its card, then the page: the list, one picture in large, and the other sources.
        if words.contains(&"wallpaper") {
            stops = vec![look(Nav::Home), Stop { pause: Duration::from_secs(6), ..look(Nav::Wallpaper) }];
            stops.extend([4, 14, 14, 12, 1].map(|s| Stop { start: true, pause: Duration::from_secs(s), ..look(Nav::Wallpaper) }));
        }
        // `update`: a made-up new version: its card, its window with each thing that can happen, and the settings.
        if words.contains(&"update") {
            stops = vec![look(Nav::Home)];
            stops.extend([Stop { start: true, ..look(Nav::Settings) }; 9]);
        }
        // `cards`: the cards that come once, with help to set it up and for a star on GitHub.
        if words.contains(&"cards") {
            stops = vec![look(Nav::Home)];
            stops.extend([Stop { start: true, ..look(Nav::Settings) }; 3]);
        }
        // `explorer`: Home, then a folder of `TOOLBOX_FILES` in all its views, with its menus, then the settings.
        if words.contains(&"explorer") {
            stops = vec![look(Nav::Files)];
            stops.extend([1; 18].map(|s| Stop { start: true, pause: Duration::from_millis(s * 1100), ..look(Nav::Files) }));
            stops.extend([Nav::Home, Nav::Music, Nav::Archives, Nav::Viewer, Nav::Downloads, Nav::Wallpaper, Nav::Search, Nav::Settings].map(look));
        }
        let numbers: Vec<f32> = words.iter().filter_map(|w| w.parse().ok()).collect();
        Self {
            prefs: Prefs {
                language: Language::of_words(words),
                theme: if words.contains(&"dark") { Theme::Dark } else { Theme::Light },
            },
            size: numbers.try_into().ok(),
            rooms: words.contains(&"together"),
            cards: words.contains(&"cards"),
            pointer: std::env::var("TOOLBOX_POINT").ok().and_then(|at| {
                let (x, y) = at.split_once(',')?;
                Some(egui::pos2(x.trim().parse().ok()?, y.trim().parse().ok()?))
            }),
            beside: words.contains(&"beside"),
            folder: folder.into(),
            stops,
            at: 0,
            arrived: None,
            asked: false,
            saved: Arc::default(),
        }
    }

    /// A player's memory during the tour, kept apart from the real one. Starts empty, or as the file
    /// of that name in the folder `TOOLBOX_MEMORY`.
    pub fn media_file(&self, name: &str) -> PathBuf {
        let file = self.folder.join(format!("{name}.json"));
        let _ = std::fs::remove_file(&file);
        if let Some(seed) = std::env::var_os("TOOLBOX_MEMORY") {
            let _ = std::fs::copy(PathBuf::from(seed).join(format!("{name}.json")), &file);
        }
        file
    }

    pub fn done(&self) -> bool {
        self.saved.load(Relaxed) == self.stops.len()
    }

    /// Returns the stop to open next, if it is time to move on.
    pub fn step(&mut self, ctx: &egui::Context, ready: bool, busy: bool) -> Option<Stop> {
        ctx.request_repaint_after(Duration::from_millis(100));
        if !ready || self.at >= self.stops.len() {
            return None;
        }
        let here = self.stops[self.at];
        if here.finish && busy {
            return None;
        }
        let arrived = *self.arrived.get_or_insert_with(Instant::now);
        if !self.asked && arrived.elapsed() > here.pause {
            self.asked = true;
            let suffix = match here {
                Stop { finish: true, .. } => "-finished",
                Stop { start: true, .. } => "-running",
                Stop { guided: true, .. } => "-guided",
                _ => "",
            };
            let name = format!("{:02}-{}{suffix}.png", self.at, label(here.nav));
            let (saved, path) = (self.saved.clone(), self.folder.join(name));
            ctx.request_screenshot(move |image| {
                if let Err(e) = write_png(&path, &image) {
                    eprintln!("{}: {e}", path.display());
                }
                saved.fetch_add(1, Relaxed);
            });
        }
        if self.asked && self.saved.load(Relaxed) > self.at {
            self.at += 1;
            self.arrived = None;
            self.asked = false;
            return self.stops.get(self.at).copied();
        }
        None
    }

    pub fn save_report(&self, page: &str) {
        let _ = std::fs::write(self.folder.join("report.html"), page);
        let _ = std::fs::write(self.folder.join("untranslated.txt"), i18n::missing().join("\n"));
        let _ = std::fs::write(self.folder.join("cut.txt"), i18n::cut().join("\n"));
    }
}

fn label(nav: Nav) -> String {
    match nav {
        Nav::Test(id) => format!("{id:?}").to_lowercase(),
        nav => format!("{nav:?}").to_lowercase(),
    }
}

pub fn write_png(path: &Path, image: &ColorImage) -> Result<(), Box<dyn std::error::Error>> {
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    let [width, height] = image.resolution();
    let mut encoder = png::Encoder::new(file, width as u32, height as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(image.as_raw())?;
    Ok(())
}
