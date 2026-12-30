//! The Viewer: one picture, PDF or text at a time, with all that lie beside it a key away. It only shows them. What it can
//! turn and enlarge stays as it is on the drive.

mod choose;
mod find;
mod flow;
mod grid;
mod leaf;
pub mod pane;
mod parts;
mod setting;
pub mod shape;
mod signs;
pub mod sheets;
mod side;
pub mod small;
pub mod stage;
pub mod texts;

use crate::explorer::menu::{self, Of};
use crate::explorer::{What, reveal};
use crate::files::size_text;
use crate::fluent::{self, Words, line, within};
use crate::i18n::{self, farsi, tr};
use crate::icons::{self, Icon};
use crate::job::Later;
use crate::viewer::kind::{ARCHIVED, BASES, MODELS, BOOKS, COMICS, FONTS, Kind, MAILS, SITES, LETTERS, NOVELS, PAPERS, PICTURES, RAWS, SLIDES, TEXTS};
use crate::viewer::office::Sort;
use crate::viewer::reader::How;
use crate::viewer::{Trouble, is_office, is_paper, is_picture, is_written};
use crate::viewer::pdf::Plan;
use crate::viewer::picture::Head;
use crate::viewer::worker::{Wish, beside, once, prepare};
use crate::widths::Pane;
use crate::{places, ui, win};
use eframe::egui::{self, Color32, Context, Key, Modifiers, Rect, ScrollArea, Ui, Vec2, pos2, vec2};
use sheets::Sheets;
use stage::Stage;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use texts::Texts;

#[derive(Default)]
pub struct Viewer {
    files: Vec<PathBuf>,
    at: usize,
    /// When it was changed, and how many bytes it has.
    about: (u64, u64),
    /// The folder of a file that was opened alone, by the file.
    beside: Later<Option<(PathBuf, Vec<PathBuf>)>>,
    /// A picture is in the first, a PDF in the second, and a text in the third.
    stage: Stage,
    sheets: Sheets,
    texts: Texts,
    facts: bool,
    full: bool,
    /// The pictures come one after the other, and this one since then.
    slides: Option<Instant>,
    /// Shown for a while.
    said: Option<(String, Instant)>,
    doing: Later<Option<Result<&'static str, String>>>,
    chosen: Later<Vec<String>>,
    /// The pointer moved last, for the buttons on the full screen.
    moved: Option<Instant>,
    /// It was left with this key, which the window may use when there is nothing to leave.
    pub escaped: bool,
    /// The note above Office files was read, and is not wanted any more.
    note_closed: bool,
    /// Whether this font is to be installed is asked now.
    installs: Option<PathBuf>,
    tour: usize,
}

const TOP: f32 = 48.0;
const FACTS: Pane = Pane::new("viewer-facts", 290.0, 220.0);
/// The picture keeps so much beside the facts, and the pages beside the small ones.
const LEFT: f32 = 300.0;
const PAGES: f32 = 330.0;

fn name_of(file: &Path) -> String {
    file.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// When a file was changed and its size, or nothing for one that is gone.
fn about(file: &Path) -> (u64, u64) {
    let Ok(m) = file.metadata() else { return (0, 0) };
    let time = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
    (time, m.len())
}

/// For the window in which files are chosen.
fn kinds<'a>(all: impl IntoIterator<Item = &'a &'a str>) -> String {
    all.into_iter().map(|e| format!("*.{e}")).collect::<Vec<_>>().join(";")
}

impl Viewer {
    // --- What is shown ---

    /// One brings along all others of its folder. Several stay among themselves.
    pub fn open(&mut self, ctx: &Context, files: Vec<PathBuf>, at: usize) {
        if files.is_empty() {
            return;
        }
        if let [one] = &files[..] {
            let one = one.clone();
            self.beside = Later::default();
            self.beside.look(ctx, move || {
                let all = beside(&one);
                Some((one, all))
            });
        }
        self.files = files;
        self.slides = None;
        self.go(at);
        prepare();
    }

    /// Files that were dropped on the window.
    pub fn take(&mut self, ctx: &Context, files: Vec<PathBuf>) {
        let mut all: Vec<PathBuf> = files.iter().filter(|f| f.is_file()).cloned().collect();
        if let [folder] = &files[..]
            && folder.is_dir()
        {
            // Its pictures, or its texts when it has no pictures.
            all = beside(&folder.join("a"));
            if all.is_empty() {
                all = beside(&folder.join("a.txt"));
            }
        }
        if all.is_empty() {
            return self.say("There is nothing in it that the Viewer knows.");
        }
        self.open(ctx, all, 0);
    }

    fn go(&mut self, at: usize) {
        self.at = at.min(self.files.len().saturating_sub(1));
        if let Some(file) = self.files.get(self.at) {
            self.about = about(file);
            let name = name_of(file);
            if is_paper(&name) {
                self.stage.close();
                self.texts.close();
                self.sheets.keeps = true;
                self.sheets.open(file, self.about.0);
            } else if is_picture(&name) {
                self.sheets.close();
                self.texts.close();
                self.stage.open(file, self.about.0);
            } else {
                // What has a name that says nothing is a text more often than a picture.
                self.sheets.close();
                self.stage.close();
                self.texts.keeps = true;
                self.texts.open(file, self.about.0);
            }
        }
        if self.slides.is_some() {
            self.slides = Some(Instant::now());
        }
    }

    fn step(&mut self, on: bool) {
        let count = self.files.len();
        if count > 1 {
            self.go((self.at + if on { 1 } else { count - 1 }) % count);
        }
    }

    pub fn file(&self) -> Option<&PathBuf> {
        self.files.get(self.at)
    }

    /// Pages are shown, and not a picture.
    fn has_pages(&self) -> bool {
        self.sheets.file().is_some()
    }

    /// One to read, and not a table.
    fn is_book(&self) -> bool {
        self.texts.facts().and_then(|f| f.office.as_ref()).is_some_and(|o| o.sort == Sort::Novel)
    }

    fn has_text(&self) -> bool {
        self.texts.file().is_some()
    }

    /// Pictures only, as pages are not read in a few seconds.
    fn next_picture(&self) -> Option<usize> {
        let count = self.files.len();
        (1..count).map(|n| (self.at + n) % count).find(|n| is_picture(&name_of(&self.files[*n])))
    }

    pub fn fullscreen(&self) -> bool {
        self.full
    }

    /// The page is left. Nothing goes on out of sight.
    pub fn leave(&mut self) {
        (self.full, self.slides) = (false, None);
    }

    fn say(&mut self, text: impl Into<String>) {
        self.said = Some((text.into(), Instant::now()));
    }

    fn tick(&mut self, ctx: &Context) {
        if let Some((one, all)) = self.beside.get().clone() {
            self.beside = Later::default();
            // The user may have opened another one meanwhile.
            if self.files == [one.clone()]
                && let Some(at) = all.iter().position(|f| *f == one)
            {
                (self.files, self.at) = (all, at);
            }
        }
        if let Some(done) = self.doing.get().clone() {
            self.doing = Later::default();
            match done {
                Ok(text) => self.say(text),
                Err(why) => self.say(why),
            }
        }
        let chosen = self.chosen.get().clone();
        if !chosen.is_empty() {
            self.chosen = Later::default();
            self.open(ctx, chosen.into_iter().map(Into::into).collect(), 0);
        }
        if let Some(file) = self.texts.leads_to.take() {
            return self.open(ctx, vec![file], 0);
        }
        // It was no text after all.
        if self.texts.trouble() == Some(&Trouble::Unknown)
            && let Some(file) = self.file().filter(|f| !is_written(&name_of(f))).cloned()
        {
            self.texts.close();
            self.stage.open(&file, self.about.0);
        }
        const EACH: Duration = Duration::from_secs(5);
        if let Some(since) = self.slides {
            ctx.request_repaint_after(EACH.saturating_sub(since.elapsed()));
            if since.elapsed() > EACH && self.stage.is_ready()
                && let Some(next) = self.next_picture()
            {
                self.go(next);
            }
        }
        // The next one is there before it is wanted.
        if self.files.len() > 1 {
            let next = self.files[(self.at + 1) % self.files.len()].clone();
            if is_picture(&name_of(&next)) {
                let time = about(&next).0;
                self.stage.prepare(ctx, &next, time);
            }
        }
        const LONG: Duration = Duration::from_secs(3);
        if let Some((_, since)) = &self.said {
            if since.elapsed() > LONG { self.said = None } else { ctx.request_repaint_after(LONG) }
        }
    }

    // --- What can be done with it ---

    pub fn choose_to_open(&mut self, ctx: &Context) {
        self.chosen.look(ctx, || {
            let shown = kinds(PICTURES.iter().chain(&RAWS).chain(&PAPERS));
            let texts = kinds(TEXTS);
            let office = kinds(LETTERS.iter().chain(&BOOKS).chain(&SLIDES));
            let books = format!("{};*.fb2.zip", kinds(NOVELS.iter().chain(&COMICS)));
            let mails = kinds(SITES.iter().chain(&ARCHIVED).chain(&MAILS));
            let fonts = kinds(&FONTS);
            let bases = kinds(&BASES);
            let models = kinds(&MODELS);
            let all = [("All that the Viewer shows", format!("{shown};{office};{books};{mails};{fonts};{bases};{models};{texts}")), ("Pictures and PDFs", shown), ("Books and comics", books), ("Office files", office), ("Web pages and mails", mails), ("Fonts", fonts), ("Databases", bases), ("3D models", models), ("Texts and tables", texts), ("All files", "*.*".into())];
            win::open_files(&tr("Open a file"), &all, true)
        });
    }

    fn copy(&mut self, ctx: &Context) {
        if self.has_pages() || self.has_text() {
            if !self.sheets.copy() && !self.texts.copy() {
                self.say(if self.texts.how() == Some(How::Model) { "There is no text in it." } else { "Choose some text first" });
            }
            return;
        }
        let Some(file) = self.file().cloned() else { return };
        let page = self.stage.head().map(|h| h.page);
        self.doing.look(ctx, move || {
            let read = once(&Wish { file: file.clone(), page, most: 0 }, false);
            Some(match read {
                Ok((_, image)) => win::copy_picture(&image, &file).map(|()| "The picture is copied").ok_or_else(|| "The picture could not be copied.".into()),
                Err(why) => Err(why.text().into()),
            })
        });
    }

    /// Windows prints pictures, so it gets one of each page.
    fn print_pages(&mut self, ctx: &Context) {
        const MOST: u32 = 100;
        /// Enough for sharp letters on a sheet of the usual size.
        const POINTS: f32 = 3000.0;
        let Some((file, password)) = self.sheets.for_printer() else { return };
        if self.sheets.count() > MOST {
            return self.say(format!("Only files of up to {MOST} pages can be printed here."));
        }
        self.say("Getting the pages ready to print…");
        self.doing.look(ctx, move || {
            let folder = places::data().join("prints");
            let _ = std::fs::remove_dir_all(&folder);
            let name = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let mut all = Vec::new();
            let made = std::fs::create_dir_all(&folder).map_err(|e| e.to_string()).and_then(|()| {
                crate::viewer::paper::pictures(&file, &password, POINTS, |page, image| {
                    let copy = folder.join(format!("{name} {:03}.png", page + 1));
                    crate::tour::write_png(&copy, &image).map_err(|e| e.to_string())?;
                    all.push(What::file(copy.to_string_lossy()));
                    Ok(())
                })
            });
            match made {
                Ok(()) => {
                    menu::verb(Of::Things(all), "print");
                    None
                }
                Err(why) => Some(Err(why)),
            }
        });
    }

    /// The program that Windows has for plain texts prints them, so it gets a copy with a name that it knows.
    fn print_text(&mut self, ctx: &Context) {
        const MOST: u64 = 8 << 20;
        let Some(file) = self.file().cloned() else { return };
        match self.texts.facts().and_then(|f| f.office.as_ref()).map(|o| o.sort) {
            Some(Sort::Novel) => return self.say("The Viewer does not print books."),
            Some(Sort::Site) => return self.say("The browser can print this page. A button above it opens it there."),
            Some(Sort::Font) => return self.say("The Viewer does not print fonts."),
            Some(Sort::Base) => return self.say("The Viewer does not print databases."),
            _ if self.texts.how() == Some(How::Model) => return self.say("The Viewer does not print models."),
            _ => {}
        }
        if self.texts.facts().is_some_and(|f| f.office.is_some()) {
            // Only that program knows how it looks on paper.
            return match win::has_program(&crate::viewer::ending(&name_of(&file))) {
                true => menu::verb(Of::Things(vec![What::file(file.to_string_lossy())]), "print"),
                false => self.say("There is no program for these files on this computer. It would be needed to print them."),
            };
        }
        if self.about.1 > MOST {
            return self.say("This text is too long to be printed.");
        }
        self.doing.look(ctx, move || {
            let folder = places::data().join("prints");
            let _ = std::fs::remove_dir_all(&folder);
            let copy = folder.join(format!("{}.txt", name_of(&file).trim_end_matches(".txt")));
            match std::fs::create_dir_all(&folder).and_then(|()| std::fs::read(&file)).and_then(|bytes| std::fs::write(&copy, bytes)) {
                Ok(()) => {
                    menu::verb(Of::Things(vec![What::file(copy.to_string_lossy())]), "print");
                    None
                }
                Err(why) => Some(Err(why.to_string())),
            }
        });
    }

    fn print(&mut self, ctx: &Context) {
        if self.has_pages() {
            return self.print_pages(ctx);
        }
        if self.has_text() {
            return self.print_text(ctx);
        }
        let Some(file) = self.file().cloned() else { return };
        let Some(head) = self.stage.head().cloned() else { return };
        // Windows itself prints these.
        if matches!(head.kind, Kind::Jpeg | Kind::Png | Kind::Bmp | Kind::Tiff | Kind::Gif) {
            return menu::verb(Of::Things(vec![What::file(file.to_string_lossy())]), "print");
        }
        self.doing.look(ctx, move || {
            // For the others it gets a copy that it knows.
            let folder = places::data().join("prints");
            let _ = std::fs::remove_dir_all(&folder);
            let copy = folder.join(format!("{}.png", file.file_stem().unwrap_or_default().to_string_lossy()));
            let made = once(&Wish { file, page: Some(head.page), most: 4096 }, false).map_err(|why| why.text().to_owned()).and_then(|(_, image)| {
                std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
                crate::tour::write_png(&copy, &image).map_err(|e| e.to_string())
            });
            match made {
                Ok(()) => {
                    menu::verb(Of::Things(vec![What::file(copy.to_string_lossy())]), "print");
                    None
                }
                Err(why) => Some(Err(why)),
            }
        });
    }

    fn outside(&mut self, ctx: &Context, does: impl FnOnce(&Path) -> Result<(), String> + Send + 'static) {
        let Some(file) = self.file().cloned() else { return };
        self.doing.look(ctx, move || does(&file).err().map(Err));
    }

    fn slide_show(&mut self) {
        self.slides = if self.slides.is_none() && !self.has_pages() && !self.has_text() && self.next_picture().is_some() { Some(Instant::now()) } else { None };
        self.full |= self.slides.is_some();
    }

    fn keys(&mut self, ctx: &Context) {
        self.escaped = false;
        if ctx.memory(|m| m.focused()).is_some() || egui::Popup::is_any_open(ctx) {
            return;
        }
        const NONE: Modifiers = Modifiers::NONE;
        const CTRL: Modifiers = Modifiers::COMMAND;
        let any = |keys: &[(Modifiers, Key)]| ctx.input_mut(|i| keys.iter().any(|(m, k)| i.consume_key(*m, *k)));
        if any(&[(CTRL, Key::O)]) {
            return self.choose_to_open(ctx);
        }
        let pages = self.has_pages();
        if pages && self.sheets.keys(ctx, true) || self.has_text() && self.texts.keys(ctx, true) {
            return;
        }
        if any(&[(NONE, Key::Escape)]) {
            self.escaped = !self.full;
            return self.leave();
        }
        if self.files.is_empty() {
            return;
        }
        let several = self.stage.head().filter(|h| h.pages > 1).map(|h| h.page);
        // To where one reads on.
        let (back, on) = if farsi() { (Key::ArrowRight, Key::ArrowLeft) } else { (Key::ArrowLeft, Key::ArrowRight) };
        match () {
            _ if pages && any(&[(Modifiers::SHIFT, Key::R)]) => self.sheets.turn(false),
            _ if pages && any(&[(NONE, Key::R)]) => self.sheets.turn(true),
            _ if any(&[(NONE, on)]) => self.step(true),
            _ if any(&[(NONE, back), (NONE, Key::Backspace)]) => self.step(false),
            _ if any(&[(NONE, Key::PageDown)]) => match several {
                Some(page) => self.stage.page(page + 1),
                None => self.step(true),
            },
            _ if any(&[(NONE, Key::PageUp)]) => match several {
                Some(page) => self.stage.page(page.wrapping_sub(1)),
                None => self.step(false),
            },
            _ if any(&[(NONE, Key::Home)]) => self.go(0),
            _ if any(&[(NONE, Key::End)]) => self.go(usize::MAX),
            _ if any(&[(NONE, Key::Space)]) => {
                if self.stage.moves() { self.stage.paused = !self.stage.paused } else { self.step(true) }
            }
            _ if any(&[(NONE, Key::Plus), (NONE, Key::Equals), (Modifiers::SHIFT, Key::Plus), (CTRL, Key::Plus), (CTRL, Key::Equals), (NONE, Key::ArrowUp)]) => self.stage.zoom_by(1.25),
            _ if any(&[(NONE, Key::Minus), (CTRL, Key::Minus), (NONE, Key::ArrowDown)]) => self.stage.zoom_by(0.8),
            _ if any(&[(NONE, Key::Num0), (CTRL, Key::Num0)]) => self.stage.fit(),
            _ if any(&[(NONE, Key::Num1)]) => self.stage.whole(),
            // The one with more keys first, as the other would take it too.
            _ if any(&[(Modifiers::SHIFT, Key::R)]) => self.stage.turn(false),
            _ if any(&[(NONE, Key::R)]) => self.stage.turn(true),
            _ if any(&[(NONE, Key::M)]) => self.stage.mirror(),
            _ if any(&[(NONE, Key::I), (Modifiers::ALT, Key::Enter)]) => self.facts = !self.facts,
            _ if self.has_text() && any(&[(NONE, Key::F5)]) => self.go(self.at),
            _ if any(&[(NONE, Key::F5)]) => self.slide_show(),
            _ if any(&[(NONE, Key::F11), (NONE, Key::F)]) => self.full = !self.full,
            _ if any(&[(CTRL, Key::P)]) => self.print(ctx),
            _ if ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Copy))) => self.copy(ctx),
            _ => {}
        }
    }

    // --- How it looks ---

    pub fn show(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.tick(&ctx);
        self.keys(&ctx);
        let whole = ui.max_rect();
        if self.files.is_empty() {
            return self.welcome(ui, whole);
        }
        let top = whole.with_max_y(whole.top() + TOP);
        self.bar(ui, top);
        let p = ui::c();
        let mut rest = whole.with_min_y(top.bottom());
        // The handles lie on top of all that is drawn.
        let mut handles = Vec::new();
        if self.has_pages() && self.sheets.side.open && self.sheets.plan().is_some() && rest.width() > side::WIDE.least + PAGES {
            let room = rest.width();
            let wide = side::WIDE.wide(room, PAGES);
            let list = ui::part(rest, 8.0, wide - 8.0).with_max_y(rest.bottom() - 8.0);
            handles.push((side::WIDE, ui::part(rest, 0.0, wide), false, room, PAGES));
            ui.painter().rect(list, fluent::ROUND, p.card, egui::Stroke::new(1.0, p.card_line), egui::StrokeKind::Inside);
            self.sheets.show_side(ui, list);
            rest = ui::part(rest, wide, room - wide);
        }
        if self.facts && rest.width() > FACTS.least + LEFT {
            let room = rest.width();
            let wide = FACTS.wide(room, LEFT);
            let side = ui::part(rest, room - wide, wide - 8.0).with_max_y(rest.bottom() - 8.0);
            handles.push((FACTS, ui::part(rest, room - wide, wide), true, room, LEFT));
            rest = ui::part(rest, 0.0, room - wide);
            ui.painter().rect(side, fluent::ROUND, p.card, egui::Stroke::new(1.0, p.card_line), egui::StrokeKind::Inside);
            within(ui, side.shrink2(vec2(18.0, 16.0)), ui::column(), |ui| self.facts_of(ui));
        }
        self.ask_to_install(&ctx);
        let rest = self.note(ui, rest, &ctx);
        self.picture(ui, rest, &ctx);
        for (pane, at, far, room, left) in handles {
            pane.handle(ui, at, far, room, left);
        }
    }

    /// Above an Office file: that this is not all of it, and a way to the program that shows that. Gives what is left.
    fn note(&mut self, ui: &mut Ui, rect: Rect, ctx: &Context) -> Rect {
        const HIGH: f32 = 38.0;
        let locked = self.texts.trouble() == Some(&Trouble::Locked) && self.file().is_some_and(|f| is_office(&name_of(f)));
        let is_packed = self.file().is_some_and(|f| crate::viewer::ending(&name_of(f)).starts_with("woff"));
        let sort = self.texts.facts().and_then(|f| f.office.as_ref()).map(|o| o.sort);
        if !self.has_text() || self.is_book() || self.note_closed && !locked || sort.is_none() && !locked || rect.width() < 420.0 {
            return rect;
        }
        let p = ui::c();
        let strip = rect.with_max_y(rect.top() + HIGH - 6.0).shrink2(vec2(8.0, 0.0));
        ui.painter().rect_filled(strip, 6.0, ui::mix(p.card, p.accent, if p.dark { 0.14 } else { 0.08 }));
        let (mut open, mut close, mut fetch, mut used) = (false, false, false, 0.0);
        let (button, about) = match sort {
            Some(Sort::Site) => ("Open in the browser", "Opens this file in the browser, where its scripts run and it may go on the web"),
            Some(Sort::Font) => ("Install", "Makes this font known to all programs"),
            _ => ("Open in its program", "Opens this file in the program that Windows has for it"),
        };
        within(ui, strip.shrink2(vec2(4.0, 0.0)), ui::from_far(), |ui| {
            close = !locked && fluent::icon_button(ui, '\u{E711}', "Close this note", false).clicked();
            if !(sort == Some(Sort::Font) && is_packed) {
                open = ui::quiet(ui, Some(if sort == Some(Sort::Font) { '\u{E896}' } else { '\u{E8A7}' }), button, about).clicked();
            }
            if matches!(sort, Some(Sort::Site | Sort::Mail)) && self.texts.has_web_pictures() && strip.width() > 620.0 {
                fetch = ui::quiet(ui, Some('\u{EB9F}'), "Fetch the pictures", "Fetch the pictures of this page from the web").clicked();
            }
            used = ui.min_rect().width();
        });
        let words = match sort {
            _ if locked => "This file has a password. Only its own program can open it.",
            Some(Sort::Tables) => "The results that were saved in the file, without charts and pictures.",
            Some(Sort::Base) => "This is only opened for reading, so nothing in it can change.",
            Some(Sort::Site) => "This page is for reading. No scripts run, and nothing is fetched from the web.",
            Some(Sort::Mail) => "Nothing is fetched from the web, so nobody learns that this mail was read.",
            Some(Sort::Font) if is_packed => "Web pages bring this font along. Windows cannot install one of this kind.",
            Some(Sort::Font) => "Other programs can write with this font once it is installed.",
            _ => "This is for reading. The exact look on paper is only in its own program.",
        };
        let place = Rect::from_center_size(strip.center(), vec2(strip.width(), ui.fonts_mut(|f| f.row_height(&ui::font(12.5, false)))));
        line(ui, ui::part(place, 12.0, strip.width() - used - 28.0), &Words::ours(words), 12.5, false, p.ink);
        self.note_closed |= close;
        if fetch {
            self.texts.fetch_pictures();
        }
        if open && sort == Some(Sort::Font) {
            self.installs = self.file().cloned();
        } else if open {
            self.outside(ctx, |file| match win::has_program(&crate::viewer::ending(&name_of(file))) {
                true => win::open_file(&file.to_string_lossy()),
                false => win::open_with(file),
            });
        }
        rect.with_min_y(rect.top() + HIGH)
    }

    /// Nothing becomes known to Windows before the user has said so once more.
    fn ask_to_install(&mut self, ctx: &Context) {
        let Some(file) = self.installs.clone() else { return };
        let name = self.texts.facts().and_then(|f| f.office.as_ref()).map(|o| o.title.clone()).unwrap_or_default();
        let (mut yes, mut no) = (false, false);
        let closed = fluent::dialog(ctx, "install a font", 420.0, |ui| {
            let p = ui::c();
            ui::text(ui, "Install this font?", 17.0, true, p.ink);
            ui.add_space(6.0);
            let (g, rtl) = ui::own_way_galley(ui, &name, 14.0, p.ink, ui.available_width());
            let (at, _) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y), egui::Sense::hover());
            ui::draw_as_is(ui, at, (g, rtl));
            ui.add_space(6.0);
            ui::paragraph(ui, "Windows adds it for you, and all programs can write with it then. It can be taken away again in the settings of Windows, under Fonts.");
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                yes = ui::primary(ui, "Install").clicked();
                no = ui::secondary(ui, "Cancel").clicked();
            });
        });
        if yes {
            menu::verb(Of::Things(vec![What::file(file.to_string_lossy())]), "install");
        }
        if yes || no || closed {
            self.installs = None;
        }
    }

    pub fn show_fullscreen(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.tick(&ctx);
        self.keys(&ctx);
        let whole = ui.max_rect();
        ui::in_dark(Color32::BLACK, || {
            ui::color_fields(ui);
            ui.painter().rect_filled(whole, 0.0, Color32::BLACK);
            self.picture(ui, whole, &ctx);
            // The buttons are there while the pointer moves.
            const LONG: Duration = Duration::from_millis(2200);
            if ctx.input(|i| i.pointer.delta() != Vec2::ZERO) {
                self.moved = Some(Instant::now());
            }
            let top = whole.with_max_y(whole.top() + TOP);
            let over = ctx.input(|i| i.pointer.hover_pos()).is_some_and(|at| top.contains(at));
            if over || egui::Popup::is_any_open(&ctx) || self.moved.is_some_and(|m| m.elapsed() < LONG) {
                ui.painter().rect_filled(top, 0.0, Color32::from_black_alpha(170));
                self.bar(ui, top);
                ctx.request_repaint_after(LONG);
            } else {
                ctx.set_cursor_icon(egui::CursorIcon::None);
            }
        });
    }

    /// Below the reason why a file is not shown: what can be done now.
    fn ways_on(&mut self, ui: &mut Ui, rect: Rect, ctx: &Context) {
        let trouble = if self.has_pages() { self.sheets.trouble() } else if self.has_text() { self.texts.trouble() } else { self.stage.trouble() };
        let Some(trouble) = trouble.cloned().filter(|t| !matches!(t, Trouble::Locked) || self.has_text()) else { return };
        if rect.height() < 240.0 || rect.width() < 260.0 {
            return;
        }
        // Another program does not help with a file that is gone.
        let is_there = !matches!(trouble, Trouble::Missing);
        let may_pass = matches!(trouble, Trouble::Missing | Trouble::Denied | Trouble::TooLong | Trouble::Crashed | Trouble::Parts);
        let (mut other, mut again, mut choose) = (false, false, false);
        fluent::middle(ui, "ways", rect.center() + vec2(0.0, 84.0), 36.0, |ui| {
            other = is_there && ui::secondary(ui, "Open with").clicked();
            again = may_pass && ui::secondary(ui, "Try again").clicked();
            choose = !is_there && ui::secondary(ui, "Open a file").clicked();
        });
        if other {
            self.outside(ctx, |file| win::open_with(file));
        }
        if again {
            self.go(self.at);
        }
        if choose {
            self.choose_to_open(ctx);
        }
    }

    fn picture(&mut self, ui: &mut Ui, rect: Rect, ctx: &Context) {
        self.show_file(ui, rect, ctx);
        self.ways_on(ui, rect, ctx);
    }

    fn show_file(&mut self, ui: &mut Ui, rect: Rect, ctx: &Context) {
        if self.has_pages() {
            self.sheets.covered = if self.full { TOP } else { 0.0 };
            self.sheets.show(ui, rect, Duration::ZERO);
            if let Some((said, _)) = &self.said {
                ui::floating_hint(ui, pos2(rect.center().x, rect.bottom() - 48.0), said, 0.92);
            }
            return;
        }
        if self.has_text() {
            self.texts.covered = if self.full { TOP } else { 0.0 };
            ui.painter().rect_filled(rect, 0.0, ui::c().card);
            self.texts.show(ui, rect, Duration::ZERO);
            if let Some((said, _)) = &self.said {
                ui::floating_hint(ui, pos2(rect.center().x, rect.bottom() - 48.0), said, 0.92);
            }
            return;
        }
        if self.stage.show(ui, rect, Duration::ZERO) {
            if self.stage.fits() && self.stage.zoom().is_some_and(|z| (z - 1.0).abs() > 0.001) { self.stage.whole() } else { self.stage.fit() }
        }
        // At both sides, where the pointer is.
        let pointer = ctx.input(|i| i.pointer.hover_pos()).filter(|at| rect.contains(*at));
        if self.files.len() > 1
            && let Some(at) = pointer
        {
            const NEAR: f32 = 110.0;
            for on in [false, true] {
                let right = on != farsi();
                let x = if right { rect.right() - 34.0 } else { rect.left() + 34.0 };
                if (at.x - x).abs() > NEAR {
                    continue;
                }
                let place = Rect::from_center_size(pos2(x, rect.center().y), vec2(40.0, 64.0));
                ui.painter().rect_filled(place, fluent::ROUND, Color32::from_black_alpha(120));
                let (sign, hint) = (if right { '\u{E76C}' } else { '\u{E76B}' }, if on { "The next picture" } else { "The picture before" });
                let clicked = ui::in_dark(Color32::BLACK, || fluent::icon_at(ui, place, ui.scope_id().with(("step", on)), sign, hint).clicked());
                if clicked {
                    self.step(on);
                }
            }
        }
        let said = self.said.as_ref().map(|s| s.0.clone()).or_else(|| {
            let head = self.stage.head()?;
            let first = self.stage.zoom().is_some() && head.cut;
            first.then(|| "The end of this file is missing".to_owned())
        });
        if let Some(said) = said {
            ui::floating_hint(ui, pos2(rect.center().x, rect.bottom() - 48.0), &said, 0.92);
        }
    }

    fn bar(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui::c();
        let ctx = ui.ctx().clone();
        let buttons = rect.shrink2(vec2(8.0, 0.0));
        let mut used = 0.0;
        within(ui, buttons, ui::from_far(), |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let more = fluent::icon_button(ui, '\u{E712}', "More", false);
            fluent::menu(&more, false, |ui| self.more(ui, &ctx));
            let (sign, hint) = if self.full { ('\u{E73F}', "Leave the full screen (Esc)") } else { ('\u{E740}', "Full screen (F11)") };
            if fluent::icon_button(ui, sign, hint, false).clicked() {
                self.full = !self.full;
                self.slides = None;
            }
            if !self.full && fluent::icon_button(ui, '\u{E946}', "About this file (I)", self.facts).clicked() {
                self.facts = !self.facts;
            }
            if self.has_pages() {
                self.bar_of_pages(ui, rect.width());
                used = ui.min_rect().width();
                return;
            }
            if self.has_text() {
                self.bar_of_text(ui, rect.width());
                used = ui.min_rect().width();
                return;
            }
            if self.next_picture().is_some() {
                let (sign, hint) = if self.slides.is_some() { ('\u{E769}', "Stop the slide show (F5)") } else { ('\u{E786}', "Slide show (F5)") };
                if fluent::icon_button(ui, sign, hint, self.slides.is_some()).clicked() {
                    self.slide_show();
                }
            }
            if self.stage.moves() {
                let (sign, hint) = if self.stage.paused { ('\u{E768}', "Go on (Space)") } else { ('\u{E769}', "Pause (Space)") };
                if fluent::icon_button(ui, sign, hint, false).clicked() {
                    self.stage.paused = !self.stage.paused;
                }
            }
            ui.add_space(8.0);
            if fluent::icon_button(ui, '\u{E8AB}', "Change left and right (M)", false).clicked() {
                self.stage.mirror();
            }
            if fluent::icon_button(ui, '\u{E7AD}', "Turn to the right (R)", false).clicked() {
                self.stage.turn(true);
            }
            ui.add_space(8.0);
            if fluent::icon_button(ui, '\u{E8A3}', "Larger (+)", false).clicked() {
                self.stage.zoom_by(1.25);
            }
            let whole = self.stage.fits() && self.stage.zoom().is_some_and(|z| (z - 1.0).abs() > 0.001);
            if fluent::figure_button(ui, &percent(self.stage.zoom()), if whole { "In its own size (1)" } else { "As large as fits (0)" }).clicked() {
                if whole { self.stage.whole() } else { self.stage.fit() }
            }
            if fluent::icon_button(ui, '\u{E71F}', "Smaller (-)", false).clicked() {
                self.stage.zoom_by(0.8);
            }
            if let Some((page, pages)) = self.stage.head().map(|h| (h.page, h.pages)).filter(|h| h.1 > 1) {
                ui.add_space(8.0);
                let (before, after) = if farsi() { ('\u{E76C}', '\u{E76B}') } else { ('\u{E76B}', '\u{E76C}') };
                if fluent::icon_button(ui, after, "The next page (Page Down)", false).clicked() {
                    self.stage.page(page + 1);
                }
                ui::text(ui, &format!("Page {} of {pages}", page + 1), 13.0, false, p.ink);
                if fluent::icon_button(ui, before, "The page before (Page Up)", false).clicked() && page > 0 {
                    self.stage.page(page - 1);
                }
            }
            used = ui.min_rect().width();
        });
        let words = ui::part(rect, 18.0, rect.width() - used - 44.0);
        if words.width() > 60.0
            && let Some(file) = self.file()
        {
            let name = Words::Name(i18n::whole(&name_of(file)));
            line(ui, words.with_min_y(rect.top() + 6.0), &name, 14.0, true, p.ink);
            let folder = file.parent().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
            let note = if self.files.len() > 1 && !self.is_book() { format!("{}  ·  {folder}", tr(&format!("{} of {}", self.at + 1, self.files.len()))) } else { folder };
            // One after the other, as each may be written in a direction of its own.
            let mut room = words.with_min_y(rect.top() + 26.0);
            for piece in self.texts.read_so_far().unwrap_or_default().into_iter().flat_map(|piece| [piece, "·".into()]).chain([note]) {
                if room.width() > 30.0 {
                    let used = line(ui, room, &Words::Name(piece), 12.0, false, p.muted).width() + 6.0;
                    room = ui::part(room, used, room.width() - used);
                }
            }
        }
    }

    /// The buttons for a text.
    fn bar_of_text(&mut self, ui: &mut Ui, wide: f32) {
        let Some(facts) = self.texts.facts().cloned() else { return };
        if facts.how == How::Model {
            return self.bar_of_model(ui, facts.other.is_some());
        }
        if fluent::icon_button(ui, '\u{E721}', "Find in this file (Ctrl+F)", self.texts.find.open).clicked() {
            if self.texts.find.open { self.texts.find.close() } else { self.texts.look_for_words() }
        }
        self.texts.headings(ui);
        self.texts.ground_menu(ui);
        if let Some(other) = facts.other {
            let hint = if matches!(other, How::Page | How::Model) { "As it is written" } else { "As lines of text" };
            if fluent::icon_button(ui, '\u{E943}', hint, facts.how == How::Lines).clicked() {
                self.texts.change_how();
            }
        }
        if facts.how == How::Lines && facts.can_arrange && fluent::icon_button(ui, '\u{E8A4}', "With a line for each part", facts.arranged).clicked() {
            self.texts.arrange();
        }
        if self.texts.has_web_pictures() && fluent::icon_button(ui, '\u{EB9F}', "Fetch the pictures of this page from the web", false).clicked() {
            self.texts.fetch_pictures();
        }
        if wide > 700.0 && facts.how != How::Page && facts.office.is_none() {
            self.texts.letters_menu(ui);
        }
        ui.add_space(6.0);
        if fluent::icon_button(ui, '\u{E8A3}', "Larger (+)", false).clicked() {
            self.texts.zoom_by(1.1);
        }
        if fluent::figure_button(ui, &percent(Some(self.texts.zoom())), "In the usual size (0)").clicked() {
            self.texts.usual_size();
        }
        if fluent::icon_button(ui, '\u{E71F}', "Smaller (-)", false).clicked() {
            self.texts.zoom_by(1.0 / 1.1);
        }
        if wide > 560.0 {
            ui.add_space(6.0);
            self.texts.line_field(ui);
        }
        if self.texts.can_go_back() {
            let sign = if farsi() { '\u{E72A}' } else { '\u{E72B}' };
            if fluent::icon_button(ui, sign, "Back to where you were (Backspace)", false).clicked() {
                self.texts.go_back();
            }
        }
    }

    /// The buttons for a model.
    fn bar_of_model(&mut self, ui: &mut Ui, is_told: bool) {
        if self.texts.shapes.known().is_none() {
            return;
        }
        if is_told && fluent::icon_button(ui, '\u{E943}', "As it is written", false).clicked() {
            return self.texts.change_how();
        }
        let shapes = &mut self.texts.shapes;
        let button = fluent::icon_button(ui, '\u{E890}', "From where it is seen (1 to 6)", false);
        fluent::menu(&button, false, |ui| {
            ui.set_width(200.0);
            for (name, turn, up) in shape::VIEWS {
                let is_now = (shapes.look.turn, shapes.look.up) == (turn, up);
                if fluent::item(ui, Some(if is_now { '\u{E73E}' } else { ' ' }), &Words::ours(name)) {
                    shapes.see(turn, up);
                }
            }
        });
        if fluent::icon_button(ui, '\u{E7AD}', "Put it upright, or down again (U)", shapes.upright).clicked() {
            shapes.stand();
        }
        if shapes.can_edge() && fluent::icon_button(ui, '\u{E80A}', "The edges of its triangles (E)", shapes.edges).clicked() {
            shapes.edges = !shapes.edges;
        }
        ui.add_space(6.0);
        if fluent::icon_button(ui, '\u{E8A3}', "Larger (+)", false).clicked() {
            shapes.zoom_by(1.25);
        }
        if fluent::figure_button(ui, &percent(Some(shapes.zoom())), "All of it (0)").clicked() {
            shapes.whole();
        }
        if fluent::icon_button(ui, '\u{E71F}', "Smaller (-)", false).clicked() {
            shapes.zoom_by(0.8);
        }
    }

    /// The buttons for a PDF.
    fn bar_of_pages(&mut self, ui: &mut Ui, wide: f32) {
        if self.sheets.plan().is_none() {
            return;
        }
        if self.sheets.has_letters() && fluent::icon_button(ui, '\u{E721}', "Find in this file (Ctrl+F)", self.sheets.find.open).clicked() {
            if self.sheets.find.open { self.sheets.find.close() } else { self.sheets.look_for_words() }
        }
        if !self.full && fluent::icon_button(ui, '\u{E8FD}', "Pages and chapters (F4)", self.sheets.side.open).clicked() {
            self.sheets.side.open = !self.sheets.side.open;
        }
        if wide > 700.0 && fluent::icon_button(ui, '\u{E7AD}', "Turn to the right (R)", false).clicked() {
            self.sheets.turn(true);
        }
        ui.add_space(6.0);
        if fluent::icon_button(ui, '\u{E8A3}', "Larger (+)", false).clicked() {
            self.sheets.zoom_by(1.2);
        }
        let is_wide = self.sheets.is_wide();
        if fluent::figure_button(ui, &percent(self.sheets.zoom()), if is_wide { "A whole page (2)" } else { "As wide as fits (0)" }).clicked() {
            if is_wide { self.sheets.whole_page() } else { self.sheets.wide() }
        }
        if fluent::icon_button(ui, '\u{E71F}', "Smaller (-)", false).clicked() {
            self.sheets.zoom_by(1.0 / 1.2);
        }
        ui.add_space(6.0);
        self.sheets.page_field(ui);
        if self.sheets.can_go_back() {
            let sign = if farsi() { '\u{E72A}' } else { '\u{E72B}' };
            if fluent::icon_button(ui, sign, "Back to where you were (Backspace)", false).clicked() {
                self.sheets.go_back();
            }
        }
    }

    fn more(&mut self, ui: &mut Ui, ctx: &Context) {
        let (pages, text) = (self.has_pages(), self.has_text());
        let mut item = |sign, text: &str| fluent::item(ui, Some(sign), &Words::ours(text));
        if item('\u{E8E5}', "Open a file") {
            self.choose_to_open(ctx);
        }
        if item('\u{E8C8}', "Copy (Ctrl+C)") {
            self.copy(ctx);
        }
        if item('\u{E749}', "Print (Ctrl+P)") {
            self.print(ctx);
        }
        if text && self.texts.how() == Some(How::Lines) {
            if item(if self.texts.wraps() { '\u{E73E}' } else { ' ' }, "Wrap long lines (Alt+Z)") {
                self.texts.change_wrap();
            }
        }
        if text && item('\u{E72C}', "Read it again (F5)") {
            self.go(self.at);
        }
        if (pages || text) && self.files.len() > 1 {
            // Pictures have arrows at both sides for this. Here they would lie on the text.
            if item(if farsi() { '\u{E76B}' } else { '\u{E76C}' }, "The next file") {
                self.step(true);
            }
            if item(if farsi() { '\u{E76C}' } else { '\u{E76B}' }, "The file before") {
                self.step(false);
            }
        }
        if item('\u{E7AC}', "Open with") {
            self.outside(ctx, |file| win::open_with(file));
        }
        if item('\u{E838}', "Show in its folder") {
            self.outside(ctx, |file| reveal(&file.to_string_lossy()));
        }
        if !text && item('\u{E7A7}', "Turn to the left (Shift+R)") {
            if pages { self.sheets.turn(false) } else { self.stage.turn(false) }
        }
    }

    fn facts_of(&mut self, ui: &mut Ui) {
        let Some(file) = self.file().cloned() else { return };
        let head = self.stage.head().cloned();
        ScrollArea::vertical().id_salt("facts").auto_shrink(false).show(ui, |ui| {
            let p = ui::c();
            let wide = ui.available_width() - 8.0;
            let (g, rtl) = ui::as_is_galley(ui, &i18n::whole(&name_of(&file)), 15.0, true, p.ink, wide);
            let (rect, _) = ui.allocate_exact_size(vec2(wide, g.size().y + 8.0), egui::Sense::hover());
            ui::draw_as_is(ui, rect, (g, rtl));
            let mut all = head.as_ref().map(facts).or_else(|| self.sheets.plan().map(facts_of_pages)).unwrap_or_else(|| self.texts.known_of());
            if self.about.1 > 0 {
                all.push(("Size", tr(&size_text(self.about.1))));
                all.push(("Changed", i18n::numerals(&win::local_time(self.about.0))));
            }
            show_facts(ui, &all, 92.0);
            if head.is_some_and(|h| h.of_camera) {
                ui.add_space(8.0);
                ui::paragraph(ui, "This is the picture that the camera made of it, not what its sensor saw.");
            }
        });
    }

    fn welcome(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui::c();
        let ctx = ui.ctx().clone();
        let at = rect.center() - vec2(0.0, 52.0);
        icons::paint(ui, Icon::AppViewer, Rect::from_center_size(at - vec2(0.0, 66.0), Vec2::splat(76.0)));
        ui::centered(ui, at + vec2(0.0, 4.0), "Open a picture, a document or a book, or drop it here", 20.0, true, p.ink);
        // Three lines, with room above and below them.
        ui::centered_in(ui, at + vec2(0.0, 58.0), "Photos of cameras and phones, drawings, PDFs, Office files, books, comics, web pages, mails, fonts, 3D models, databases, notes, code and tables. Nothing here changes a file.", 13.5, p.muted, (rect.width() - 60.0).min(460.0));
        let mut asked = false;
        fluent::middle(ui, "open", at + vec2(0.0, 122.0), 36.0, |ui| asked = ui::primary(ui, "Open a file").clicked());
        if asked {
            self.choose_to_open(&ctx);
        }
        if let Some((said, _)) = &self.said {
            ui::floating_hint(ui, pos2(rect.center().x, rect.bottom() - 48.0), said, 0.92);
        }
    }
}

/// How large something is shown, or nothing while that is not known.
fn percent(zoom: Option<f32>) -> String {
    zoom.map_or_else(String::new, |z| i18n::numerals(&format!("{:.0}%", z * 100.0)))
}

/// What is known of a picture, as names and values that are ready to be shown.
pub fn facts(head: &Head) -> Vec<(&'static str, String)> {
    let shot = &head.shot;
    let number = |n: f64| i18n::numerals(&if n.fract().abs() < 0.05 { format!("{n:.0}") } else { format!("{n:.1}") });
    let mut all = vec![("Kind", if head.kind == Kind::Raw { tr("Photo as the sensor saw it") } else { tr(head.kind.name()) })];
    all.push(("Points", i18n::numerals(&format!("{} × {}", head.full[0], head.full[1]))));
    if head.pages > 1 {
        all.push(("Pages", i18n::numerals(&head.pages.to_string())));
    }
    let mut add = |name, value: Option<String>| all.extend(value.filter(|v| !v.is_empty()).map(|v| (name, v)));
    add("Taken", Some(i18n::numerals(&shot.taken)));
    add("Camera", Some(shot.camera.clone()));
    add("Lens", Some(shot.lens.clone()));
    add("Exposure", shot.exposure_text().map(|t| i18n::numerals(&tr(&t))));
    add("Aperture", shot.aperture.map(|n| format!("f/{}", number(n))));
    add("ISO", shot.iso.map(|n| i18n::numerals(&n.to_string())));
    add("Focal length", shot.focal.map(|n| tr(&format!("{} mm", number(n)))));
    add("Place", shot.place.map(|(north, east)| i18n::numerals(&format!("{north:.5}, {east:.5}"))));
    all
}

/// The same for a PDF.
pub fn facts_of_pages(plan: &Plan) -> Vec<(&'static str, String)> {
    let kind = match plan.comic.as_deref() {
        // 7-Zip has a name of its own for the newer kind.
        Some(format) => format!("{} ({})", tr("Comic"), format.to_uppercase().trim_end_matches('5')),
        None => tr(Kind::Pdf.name()),
    };
    let mut all = vec![("Kind", kind)];
    all.extend([("Title", &plan.title), ("Author", &plan.author)].into_iter().filter(|f| !f.1.trim().is_empty()).map(|(name, text)| (name, i18n::own_way(text.trim()))));
    all.push(("Pages", i18n::numerals(&plan.pages.len().to_string())));
    if let Some([w, h]) = plan.pages.first().filter(|_| plan.comic.is_none()).map(|p| p.map(|n| n * 25.4 / 72.0)) {
        all.push(("Page size", tr(&format!("{w:.0} × {h:.0} mm"))));
    }
    all
}

/// Names and values below each other. `first` is the room for the names.
pub fn show_facts(ui: &mut Ui, facts: &[(&'static str, String)], first: f32) {
    let p = ui::c();
    let wide = ui.available_width() - 6.0;
    for (name, value) in facts.iter().filter(|f| !f.1.is_empty()) {
        let (g, rtl) = ui::as_is_galley(ui, value, 12.5, false, p.ink, wide - first);
        let (row, _) = ui.allocate_exact_size(vec2(wide, (g.size().y + 6.0).max(22.0)), egui::Sense::hover());
        let row = row.with_min_y(row.top() + 3.0);
        line(ui, ui::part(row, 0.0, first - 6.0), &Words::ours(*name), 12.5, false, p.muted);
        // Numbers and Latin names also begin at the reading side.
        let place = ui::part(row, first, if farsi() == rtl { wide - first } else { g.size().x });
        ui::draw_as_is(ui, place, (g, rtl));
    }
}

// --- The picture tour ---

impl Viewer {
    /// One step at a time, with the files of `TOOLBOX_PICTURES`.
    pub fn tour_step(&mut self, ctx: &Context) {
        let Ok(folder) = std::env::var("TOOLBOX_PICTURES") else { return };
        let step = self.tour;
        self.tour += 1;
        match step {
            0 => self.take(ctx, vec![folder.into()]),
            1 => self.facts = true,
            2 => {
                (0..5).for_each(|_| self.stage.zoom_by(1.25));
                self.stage.turn(true);
            }
            // Each of the others once.
            _ if step < 3 + self.files.len() => {
                self.facts = false;
                self.go(step - 2);
            }
            // The first PDF once more, with its chapters, and words that are looked for.
            _ if step == 3 + self.files.len() => {
                if let Some(at) = self.files.iter().position(|f| is_paper(&name_of(f))) {
                    self.go(at);
                    self.facts = true;
                    self.sheets.tour("");
                } else if self.has_text() {
                    self.texts.tour_chapters(ctx);
                }
            }
            _ if step == 4 + self.files.len() => {
                self.facts = false;
                let words = std::env::var("TOOLBOX_WORDS").unwrap_or_else(|_| "the".into());
                if self.has_text() { self.texts.tour(&words) } else { self.sheets.tour(&words) }
            }
            _ => self.full = true,
        }
    }
}

#[cfg(test)]
mod tests;
