//! The file explorer: folders in tabs, with a side, a list, a preview and menus. What it does with files
//! is in `crate::explorer`.

mod bars;
mod browse;
mod home;
mod inside;
mod menus;
pub mod playing;
mod popup;
mod preview;
pub mod settings;
mod side;
mod view;

use crate::archives::make::Kind as PackKind;
use crate::archives::shell::Act;
use crate::explorer::drag::{self, How as Dropped, Over, Target};
use crate::explorer::list::{By, Entry, Group};
use crate::explorer::menu::{self, Of};
use crate::explorer::pictures::Pictures;
use crate::explorer::pins::{self, Drive, Quick};
use crate::explorer::place::{self, Meant, Place};
use crate::explorer::settings::{Face, How, face};
use crate::explorer::work::{self, Deed};
use crate::explorer::{What, clip, device, folder_of, hand, last_name};
use crate::fluent::{Words, within};
use crate::i18n::tr;
use crate::icons::Icon;
use crate::job::Later;
use crate::media::{library, links};
use crate::pages::{Nav, archives};
use crate::widths::Pane;
use crate::{frame, ui, win};
use browse::{Browse, Step};
use eframe::egui::{self, Context, Event, Key, Modifiers, Pos2, Rect, Ui};
use menus::Menu;
use popup::Row;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Everything that a menu, a button or a key can do.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    Nothing,
    Open,
    /// In the Viewer, although it has another program.
    View,
    OpenTabs,
    OpenWindow,
    OpenWhere,
    GoTo(Place),
    Tab(Place),
    Window(String),
    PinThis(String),
    UnpinThis(String),
    PropertiesOf(String),
    OpenThis(String),
    /// In its folder, chosen.
    ShowThis(String),
    /// In Explorer itself.
    Outside,
    Cut,
    Copy,
    Paste,
    CopyPath,
    Shortcuts,
    Rename,
    Bin,
    Destroy,
    Share,
    Properties,
    Pin,
    Unpin,
    NewFolder,
    Undo,
    Redo,
    Refresh,
    All,
    Others,
    Show(How),
    By(By),
    Down(bool),
    Group(Group),
    /// Shows this column, or takes it away.
    Column(By),
    /// The columns as they were at first.
    Columns,
    Hidden,
    Endings,
    Side,
    Preview,
    Restore,
    EmptyBin,
    Archive(Act),
    Drop(Vec<String>, String, Dropped),
    /// A line of the menu of Windows. With `true` it makes something new.
    Windows(u64, u32, bool),
    /// The menu of Windows itself.
    More,
}

/// What the window has to do for it.
#[derive(Clone, Debug, PartialEq)]
pub enum Wish {
    /// A new tab, in front or behind this one.
    Tab(Place, bool),
    Window(String),
    Go(Nav),
    Play(Vec<String>),
    Archive(PathBuf),
    /// Pictures, and which of them first.
    View(Vec<PathBuf>, usize),
    Torrents(Vec<String>),
    Search,
}

/// An app of the program, as Home and the side show it.
#[derive(Clone)]
pub struct App {
    pub nav: Nav,
    pub note: Words,
    /// Working now.
    pub live: bool,
}

/// Something about a file that went wrong, for a while at the bottom.
struct Told {
    text: String,
    since: Instant,
}

#[derive(Default)]
pub struct Explorer {
    tabs: BTreeMap<u64, Browse>,
    pub pictures: Pictures,
    quick: Later<Quick>,
    drives: Later<Vec<Drive>>,
    /// Phones and cameras, which have no letter, and those that the tabs know of.
    devices: Later<Vec<Place>>,
    devices_before: Vec<Place>,
    looked: Option<Instant>,
    /// The folders that are open in the tree at the side, and what is in them.
    tree: BTreeMap<String, Later<Option<Vec<(String, String)>>>>,
    linux: Later<bool>,
    menu: Option<Menu>,
    /// The quick look: what is chosen, large over the window.
    large: Option<preview::Preview>,
    /// The film or song that is chosen. There is one, wherever it is shown.
    pub playing: playing::Small,
    /// The list of the archive that is chosen.
    inside: inside::Inside,
    /// Work on files, with the tab that waits for it, and whether the new thing gets a name.
    works: Vec<(u64, u64, bool, Instant)>,
    told: Option<Told>,
    wishes: Vec<Wish>,
    cut: HashSet<String>,
    over: Option<Over>,
    /// What would take the files that are dragged now.
    pub target: Target,
    pub apps: Vec<App>,
    /// The keys to paste were pressed.
    pub pasted: bool,
    /// The picture tour goes through its steps.
    tour: usize,
}

const TOP: f32 = 46.0;
const COMMANDS: f32 = 44.0;
const FOOT: f32 = 30.0;
const SIDE: Pane = Pane::new("explorer-side", 230.0, 140.0);
/// The list keeps so much beside it.
const LEFT: f32 = 460.0;
const PREVIEW: Pane = Pane::new("explorer-preview", 300.0, 200.0);
const LIST: f32 = 320.0;

fn same_path(a: &str, b: &str) -> bool {
    a.trim_end_matches('\\').eq_ignore_ascii_case(b.trim_end_matches('\\'))
}

/// Opens it with the program that belongs to it, and says when there is none.
fn open_outside(path: String) {
    std::thread::spawn(move || {
        win::with_shell(|| {
            if let Err(why) = win::open_file(&path) {
                *crate::explorer::lock(&WRONG) = Some(why);
                crate::tray::wake();
            }
        });
    });
}

static WRONG: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

impl Explorer {
    // --- For the tabs of the window ---

    pub fn open(&mut self, ctx: &Context, tab: u64, place: Place) {
        match self.tabs.get_mut(&tab) {
            Some(browse) => browse.go(ctx, place),
            None => {
                self.tabs.insert(tab, Browse::new(ctx, place));
            }
        }
    }

    /// The folder of a file, with the file chosen.
    pub fn show_file(&mut self, ctx: &Context, tab: u64, file: &str) {
        self.open(ctx, tab, folder_of(file).map_or_else(Place::pc, Place::Folder));
        if let Some(browse) = self.tabs.get_mut(&tab) {
            browse.wait_for(vec![file.to_owned()], false);
        }
    }

    pub fn forget_way(&mut self, tab: u64) {
        if let Some(browse) = self.tabs.get_mut(&tab) {
            browse.forget_way();
        }
    }

    pub fn close(&mut self, tab: u64) {
        self.tabs.remove(&tab);
        if self.menu.as_ref().is_some_and(|m| m.tab == tab) {
            self.menu = None;
        }
    }

    pub fn place(&self, tab: u64) -> Option<&Place> {
        self.tabs.get(&tab).map(|b| &b.place)
    }

    pub fn can_go(&self, tab: u64) -> [bool; 2] {
        self.tabs.get(&tab).map_or([false; 2], Browse::can_go)
    }

    pub fn step(&mut self, ctx: &Context, tab: u64, back: bool) {
        (self.menu, self.large) = (None, None);
        if let Some(browse) = self.tabs.get_mut(&tab) {
            if back { browse.back(ctx) } else { browse.forward(ctx) }
        }
    }

    /// The name of a tab, and an icon when the place has one of its own.
    pub fn face_of(&mut self, ctx: &Context, tab: u64) -> (String, Option<egui::TextureHandle>) {
        let Some(place) = self.tabs.get(&tab).map(|b| b.place.clone()) else { return Default::default() };
        let icon = self.icon_of(ctx, &place, 16.0);
        (place.name(), icon)
    }

    /// The icon of a place. Home has none, as that is one of ours.
    pub fn icon_of(&mut self, ctx: &Context, place: &Place, side: f32) -> Option<egui::TextureHandle> {
        // The folders at the side, such as Pictures, have a face of their own.
        let own = place.folder().is_some_and(|f| f.len() < 4 || self.quick.get().pins.iter().any(|p| p.path == f));
        let entry = match place {
            Place::Home => return None,
            Place::Folder(path) => Entry { name: last_name(path).into(), path: path.clone(), dir: true, own, ..Entry::default() },
            Place::Shell(path, name) => Entry { name: name.clone(), path: path.clone(), dir: true, own: true, ..Entry::default() },
        };
        self.pictures.icon(ctx, &entry, side)
    }

    /// The files that are dragged can be let go here. True while they are over it.
    pub fn offer(&mut self, rect: Rect, folder: &str) -> bool {
        let Some(over) = self.over.as_ref().filter(|o| rect.contains(o.at)) else { return false };
        // Nothing goes into itself.
        if over.files.iter().any(|f| same_path(f, folder)) {
            return false;
        }
        self.target = Target::Folder(folder.to_owned());
        true
    }

    /// Another app is in view now, or none.
    pub fn leave(&mut self) {
        self.playing.close();
        self.inside.close();
    }

    /// Before the window is drawn.
    pub fn begin(&mut self) {
        self.over = drag::over();
        self.target = Target::Nothing;
    }

    pub fn over(&self) -> Option<Pos2> {
        self.over.as_ref().map(|o| o.at)
    }

    /// Looks again at the drives and pinned folders, but not all the time.
    fn look_around(&mut self, ctx: &Context) {
        const OFTEN: Duration = Duration::from_secs(4);
        if self.looked.is_none_or(|l| l.elapsed() > OFTEN) {
            if self.looked.is_none() {
                self.linux.look(ctx, pins::has_linux);
            }
            self.looked = Some(Instant::now());
            self.quick.look(ctx, pins::quick);
            self.drives.look(ctx, pins::drives);
            self.devices.look(ctx, device::all);
        }
        let devices = self.devices.get();
        if *devices != self.devices_before {
            self.devices_before = devices.clone();
            // One came or went, also when a phone was unlocked. Nothing else tells the tabs of it.
            for browse in self.tabs.values_mut().filter(|b| b.place == Place::pc() || b.all.is_empty() && matches!(&b.place, Place::Shell(p, _) if device::is_inside(p))) {
                browse.read(ctx);
            }
        }
    }

    fn tick(&mut self, ctx: &Context, tab: u64) {
        self.pictures.tick(ctx);
        self.look_around(ctx);
        self.cut = clip::cut_ones();
        self.works.extend(drag::works().into_iter().map(|id| (id, tab, false, Instant::now())));
        for (id, tab, name, begun) in std::mem::take(&mut self.works) {
            match work::done(id) {
                None => self.works.push((id, tab, name, begun)),
                Some(done) => {
                    if let Some(why) = done.trouble {
                        self.tell(why);
                    }
                    if let Some(browse) = self.tabs.get_mut(&tab).filter(|b| b.place.folder().is_some_and(|f| done.made.first().and_then(|m| folder_of(m)).is_some_and(|m| same_path(&m, f)))) {
                        // What the user chose meanwhile stays chosen.
                        if browse.chose.is_none_or(|c| c < begun) {
                            browse.wait_for(done.made, name);
                        }
                    }
                }
            }
        }
        if let Some(why) = crate::explorer::lock(&WRONG).take() {
            self.tell(why);
        }
        const LONG: Duration = Duration::from_secs(8);
        if let Some(told) = &self.told {
            if told.since.elapsed() > LONG {
                self.told = None;
            } else {
                ctx.request_repaint_after(LONG);
            }
        }
    }

    fn tell(&mut self, text: impl Into<String>) {
        self.told = Some(Told { text: text.into(), since: Instant::now() });
    }

    // --- One tab ---

    pub fn show(&mut self, ui: &mut Ui, tab: u64) -> Vec<Wish> {
        let ctx = ui.ctx().clone();
        self.tick(&ctx, tab);
        let Some(mut browse) = self.tabs.remove(&tab) else { return Vec::new() };
        let face = face();
        browse.tick(&ctx, &face);
        self.mouse_buttons(&ctx, &mut browse);
        if self.large.is_some() {
            self.large_keys(&ctx, tab, &mut browse);
        } else if self.menu.is_none() {
            self.keys(&ctx, tab, &mut browse, &face);
        }

        let whole = ui.max_rect();
        let home = browse.place == Place::Home;
        let mut rest = whole;
        let top = rest.with_max_y(rest.top() + TOP);
        rest.min.y = top.max.y;
        self.address_row(ui, top, tab, &mut browse, &face);
        // The handles lie on top of all that is drawn.
        let mut handles = Vec::new();
        if face.side {
            let room = rest.width();
            let wide = SIDE.wide(room, LEFT);
            let side = ui::part(rest, 0.0, wide);
            self.side(ui, side.shrink2(egui::vec2(8.0, 0.0)), tab, &mut browse);
            rest = ui::part(rest, wide, room - wide);
            handles.push((SIDE, side, false, room, LEFT));
        }
        if home {
            let page = rest.with_min_y(rest.top() + 2.0);
            within(ui, page, ui::column(), |ui| self.home(ui, tab, &mut browse));
        } else {
            let p = ui::c();
            // The list stands on a sheet of its own, as in Windows 11.
            let sheet = ui::part(rest, 0.0, rest.width() - 8.0).with_max_y(rest.bottom() - 8.0);
            ui.painter().rect(sheet, 8.0, p.card, egui::Stroke::new(1.0, p.card_line), egui::StrokeKind::Inside);
            let inner = sheet.shrink(1.0);
            let commands = inner.with_max_y(inner.top() + COMMANDS);
            self.command_row(ui, commands, tab, &mut browse, &face);
            ui.painter().hline(inner.x_range(), commands.bottom(), egui::Stroke::new(1.0, p.line));
            let foot = inner.with_min_y(inner.bottom() - FOOT);
            ui.painter().hline(inner.x_range(), foot.top(), egui::Stroke::new(1.0, p.line));
            self.foot(ui, foot, &mut browse, &face);
            let mut list = Rect::from_min_max(egui::pos2(inner.left(), commands.bottom() + 1.0), egui::pos2(inner.right(), foot.top()));
            let room = list.width();
            if face.preview && room > PREVIEW.least + LIST {
                let wide = PREVIEW.wide(room, LIST);
                let preview = ui::part(list, room - wide, wide);
                list = ui::part(list, 0.0, room - wide);
                handles.push((PREVIEW, preview, true, room, LIST));
                let line = if crate::i18n::rtl() { preview.right() } else { preview.left() };
                ui.painter().vline(line, preview.y_range(), egui::Stroke::new(1.0, p.line));
                self.preview(ui, preview.shrink(14.0), &mut browse);
            }
            self.list(ui, list, tab, &mut browse, &face);
        }
        for (pane, at, far, room, left) in handles {
            pane.handle(ui, at, far, room, left);
        }
        self.show_menu(&ctx, tab, &mut browse, &face);
        self.show_large(&ctx, tab, &mut browse);
        self.ask_about_drop(&ctx, tab);
        self.playing.end();
        self.inside.end();
        self.pasted = false;
        self.tabs.insert(tab, browse);
        std::mem::take(&mut self.wishes)
    }

    /// The buttons at the side of the mouse go back and forward.
    fn mouse_buttons(&mut self, ctx: &Context, browse: &mut Browse) {
        let (back, forward) = ctx.input(|i| (i.pointer.button_pressed(egui::PointerButton::Extra1), i.pointer.button_pressed(egui::PointerButton::Extra2)));
        if back {
            browse.back(ctx);
        } else if forward {
            browse.forward(ctx);
        }
    }

    fn keys(&mut self, ctx: &Context, tab: u64, browse: &mut Browse, face: &Face) {
        let any = |keys: &[(Modifiers, Key)]| ctx.input_mut(|i| keys.iter().any(|(m, k)| i.consume_key(*m, *k)));
        const NONE: Modifiers = Modifiers::NONE;
        const CTRL: Modifiers = Modifiers::COMMAND;
        let ctrl_shift = Modifiers::COMMAND | Modifiers::SHIFT;
        // Those that also work while something is typed.
        if any(&[(Modifiers::ALT, Key::ArrowLeft), (NONE, Key::BrowserBack)]) {
            browse.back(ctx);
        } else if any(&[(Modifiers::ALT, Key::ArrowRight)]) {
            browse.forward(ctx);
        } else if any(&[(Modifiers::ALT, Key::ArrowUp)]) {
            browse.up(ctx);
        } else if any(&[(CTRL, Key::L), (Modifiers::ALT, Key::D), (NONE, Key::F4)]) {
            (browse.address, browse.focus_address) = (Some(browse.place.address()), true);
        } else if any(&[(CTRL, Key::F), (CTRL, Key::E), (NONE, Key::F3)]) {
            browse.focus_search = true;
        } else if any(&[(NONE, Key::F5), (CTRL, Key::R)]) {
            self.act(ctx, tab, browse, Do::Refresh);
        }
        // An open field or a button has the keys to itself.
        if ctx.memory(|m| m.focused()).is_some_and(|f| f != view::list_id(tab)) || egui::Popup::is_any_open(ctx) || browse.renaming.is_some() {
            return;
        }
        if browse.place == Place::Home {
            return;
        }
        let table: [(&[(Modifiers, Key)], Do); 16] = [
            (&[(ctrl_shift, Key::C)], Do::CopyPath),
            (&[(ctrl_shift, Key::N)], Do::NewFolder),
            (&[(ctrl_shift, Key::Enter)], Do::OpenWindow),
            (&[(CTRL, Key::Enter)], Do::OpenTabs),
            (&[(Modifiers::ALT, Key::Enter)], Do::Properties),
            (&[(Modifiers::ALT, Key::P)], Do::Preview),
            (&[(NONE, Key::Enter)], Do::Open),
            (&[(NONE, Key::F2)], Do::Rename),
            (&[(Modifiers::SHIFT, Key::Delete)], Do::Destroy),
            (&[(NONE, Key::Delete), (CTRL, Key::D)], Do::Bin),
            (&[(ctrl_shift, Key::Z), (CTRL, Key::Y)], Do::Redo),
            (&[(CTRL, Key::Z)], Do::Undo),
            (&[(CTRL, Key::A)], Do::All),
            (&[(CTRL, Key::I)], Do::Others),
            (&[(Modifiers::SHIFT, Key::F10)], Do::More),
            (&[(ctrl_shift, Key::H)], Do::Hidden),
        ];
        for (keys, does) in table {
            if any(keys) {
                return self.act(ctx, tab, browse, does);
            }
        }
        if any(&[(NONE, Key::Backspace)]) {
            return browse.up(ctx);
        }
        if any(&[(NONE, Key::Menu)]) {
            let at = browse.last.as_deref().and_then(|l| browse.place_of(l)).and_then(|n| view::on_screen(ctx, tab, browse, n)).map_or(ctx.content_rect().center(), |r| r.center());
            return self.open_menu(ctx, tab, browse, face, at, !browse.chosen.is_empty());
        }
        if any(&[(NONE, Key::Escape)]) {
            // First what is chosen, then what was searched for.
            if browse.chosen.is_empty() && !browse.typed.is_empty() {
                browse.typed.clear();
                browse.typed_anew();
            }
            browse.chosen.clear();
        }
        if any(&[(CTRL, Key::Space)])
            && let Some(n) = browse.last.as_deref().and_then(|l| browse.place_of(l))
        {
            browse.choose(n, true, false);
        }
        // The same key with Shift takes all up to there, and with Ctrl only moves the frame.
        for (key, step) in [
            (Key::ArrowLeft, Step::Left),
            (Key::ArrowRight, Step::Right),
            (Key::ArrowUp, Step::Up),
            (Key::ArrowDown, Step::Down),
            (Key::PageUp, Step::Page(false)),
            (Key::PageDown, Step::Page(true)),
            (Key::Home, Step::Begin),
            (Key::End, Step::End),
        ] {
            let with = ctx.input(|i| i.modifiers);
            if !with.alt && ctx.input(|i| i.key_pressed(key)) {
                ctx.input_mut(|i| i.consume_key(with, key));
                browse.step(step, with.command, with.shift);
            }
        }
        let events = ctx.input(|i| i.events.clone());
        for event in events {
            match event {
                // Text that was chosen beside the list.
                Event::Copy if browse.preview.pages.is_meant && browse.preview.pages.copy() => {}
                Event::Copy if browse.preview.texts.is_meant() && browse.preview.texts.copy() => {}
                // The window library says the same for Ctrl+Shift+C, and for Shift+Delete.
                Event::Copy => self.act(ctx, tab, browse, if ctx.input(|i| i.modifiers.shift) { Do::CopyPath } else { Do::Copy }),
                Event::Cut => self.act(ctx, tab, browse, if ctx.input(|i| i.modifiers.command) { Do::Cut } else { Do::Destroy }),
                Event::Text(text) if text == " " && browse.is_typing() => browse.type_ahead(&text),
                Event::Text(text) if text == " " => {
                    if browse.chosen.is_empty()
                        && let Some(n) = browse.last.as_deref().and_then(|l| browse.place_of(l))
                    {
                        browse.choose(n, false, false);
                    }
                    if browse.chosen.len() == 1 {
                        self.large = Some(Default::default());
                    }
                }
                Event::Text(text) if !text.trim().is_empty() => browse.type_ahead(&text),
                _ => {}
            }
        }
        if std::mem::take(&mut self.pasted) {
            self.act(ctx, tab, browse, Do::Paste);
        }
    }

    // --- Doing things ---

    fn work(&mut self, tab: u64, deed: Deed, name: bool) {
        self.works.push((work::start(deed), tab, name, Instant::now()));
    }

    fn act(&mut self, ctx: &Context, tab: u64, browse: &mut Browse, does: Do) {
        let face = face();
        let whats = browse.whats();
        let some = !whats.is_empty();
        let of = || if some { Of::Things(whats.clone()) } else { Of::Ground(browse.place.clone()) };
        let in_bin = browse.place.is_bin();
        match does {
            Do::Nothing => {}
            Do::Open => self.open_picked(ctx, browse, false),
            Do::OpenTabs => self.open_picked(ctx, browse, true),
            Do::OpenWindow => {
                for entry in browse.picked().iter().filter(|e| e.dir && e.id.is_none()) {
                    self.wishes.push(Wish::Window(entry.path.clone()));
                }
            }
            Do::GoTo(place) => browse.go(ctx, place),
            Do::Tab(place) => self.wishes.push(Wish::Tab(place, false)),
            Do::Window(path) => self.wishes.push(Wish::Window(path)),
            Do::PinThis(path) => self.pin(ctx, &[path], true),
            Do::UnpinThis(path) => self.pin(ctx, &[path], false),
            Do::PropertiesOf(path) => menu::verb(thing(&path), "properties"),
            Do::View => {
                if let [one] = &browse.picked()[..] {
                    self.wishes.extend(preview::picture_wish(browse, one));
                }
            }
            Do::OpenThis(path) => self.open_files(vec![path], browse),
            Do::OpenWhere => {
                if let Some(entry) = browse.picked().into_iter().next() {
                    self.act(ctx, tab, browse, Do::ShowThis(entry.path));
                }
            }
            Do::ShowThis(path) => {
                if let Some(folder) = folder_of(&path) {
                    browse.go(ctx, Place::Folder(folder));
                    browse.wait_for(vec![path], false);
                }
            }
            Do::Outside => {
                let path = match &browse.place {
                    Place::Home => String::new(),
                    Place::Folder(path) => path.clone(),
                    Place::Shell(path, _) => format!("shell:{path}"),
                };
                std::thread::spawn(move || std::process::Command::new("explorer.exe").args((!path.is_empty()).then_some(path)).spawn());
            }
            Do::Cut | Do::Copy if some => clip::put(whats, does == Do::Cut),
            Do::Cut | Do::Copy => {}
            Do::Paste => match browse.target() {
                Some(to) if clip::has_files() => self.work(tab, Deed::Paste(to), false),
                // Such as something from a mail, which Windows makes a file of.
                Some(_) if clip::has_contents() => {
                    browse.expect_new();
                    menu::verb(Of::Ground(browse.place.clone()), "paste");
                }
                _ => {}
            },
            Do::CopyPath => {
                let paths: Vec<String> = if some { whats.iter().map(|w| format!("\"{}\"", w.path)).collect() } else { browse.target().map(|t| format!("\"{t}\"")).into_iter().collect() };
                if !paths.is_empty() {
                    ctx.copy_text(paths.join("\r\n"));
                }
            }
            Do::Shortcuts => {
                if let (true, Some(to)) = (some, browse.target()) {
                    self.work(tab, Deed::Shortcuts(whats, to), false);
                }
            }
            Do::Rename if !in_bin => {
                let first = browse.last.clone().filter(|l| browse.chosen.contains(l)).or_else(|| browse.chosen.first().cloned());
                if let Some(path) = first {
                    browse.rename(&path, &face);
                }
            }
            Do::Rename => {}
            Do::Bin if some && !in_bin => self.work(tab, Deed::Bin(whats), false),
            Do::Bin | Do::Destroy if some => self.work(tab, Deed::Destroy(whats), false),
            Do::Bin | Do::Destroy => {}
            Do::Share if some => menu::verb(of(), "Windows.ModernShare"),
            Do::Share => {}
            Do::Properties => menu::verb(of(), "properties"),
            Do::Pin | Do::Unpin => {
                let folders: Vec<String> = if some { browse.picked().into_iter().filter(|e| e.dir).map(|e| e.path).collect() } else { browse.target().into_iter().collect() };
                self.pin(ctx, &folders, does == Do::Pin);
            }
            Do::NewFolder => {
                if let Some(to) = browse.target() {
                    self.work(tab, Deed::NewFolder(to, tr("New folder")), true);
                }
            }
            Do::Undo | Do::Redo => {
                if let Some(id) = if does == Do::Undo { work::undo() } else { work::redo() } {
                    self.works.push((id, tab, false, Instant::now()));
                }
            }
            Do::Refresh => {
                browse.read(ctx);
                self.looked = None;
                for path in self.tree.keys().cloned().collect::<Vec<_>>() {
                    self.read_branch(ctx, &path);
                }
            }
            Do::All => browse.choose_all(),
            Do::Others => browse.choose_others(),
            Do::Show(how) => browse.set_view(&face, |v| v.how = how),
            Do::By(by) => browse.set_view(&face, |v| browse::clicked(v, by)),
            Do::Down(down) => browse.set_view(&face, |v| v.down = down),
            Do::Column(by) => crate::explorer::settings::change(|s| s.table = face.table.unwrap_or_default().turn(by).shown().to_vec()),
            Do::Columns => crate::explorer::settings::change(|s| s.table.clear()),
            Do::Group(group) => browse.set_view(&face, |v| v.group = group),
            Do::Hidden => crate::explorer::settings::change(|s| s.hidden = !s.hidden),
            Do::Endings => crate::explorer::settings::change(|s| s.endings = !s.endings),
            Do::Side => crate::explorer::settings::change(|s| s.side = !s.side),
            Do::Preview => crate::explorer::settings::change(|s| s.preview = !s.preview),
            Do::Restore => {
                if some {
                    menu::verb(of(), "undelete");
                }
                self.read_soon(ctx, browse);
            }
            Do::EmptyBin => {
                hand::run(|| {
                    use windows::Win32::UI::Shell::SHEmptyRecycleBinW;
                    // Windows asks first.
                    let window = crate::tray::handle().map(|w| windows::Win32::Foundation::HWND(w as _));
                    let _ = unsafe { SHEmptyRecycleBinW(window, None, 0) };
                    crate::tray::wake();
                });
                self.read_soon(ctx, browse);
            }
            Do::Archive(act) => {
                // In a small window, as from the menu of Windows.
                let files: Vec<PathBuf> = whats.iter().map(|w| w.path.clone().into()).collect();
                if let Ok(input) = serde_json::to_vec(&(act, files)) {
                    std::thread::spawn(move || crate::archives::shell::start_apart(&["--archive-window"], &input));
                }
            }
            Do::Drop(files, to, how) => self.work(tab, drag::deed(&files, &to, how), false),
            Do::Windows(token, id, new) => {
                if new {
                    browse.expect_new();
                }
                let at = ctx.pointer_latest_pos().unwrap_or_default();
                menu::run(token, id, menu::on_screen(at, ctx.pixels_per_point()));
            }
            Do::More => {
                let at = ctx.pointer_latest_pos().filter(|p| ctx.content_rect().contains(*p)).unwrap_or(ctx.content_rect().center());
                let (of, at) = (of(), menu::on_screen(at, ctx.pixels_per_point()));
                frame::later(move || menu::show(&of, at, true));
            }
        }
    }

    fn pin(&mut self, ctx: &Context, folders: &[String], on: bool) {
        folders.iter().for_each(|f| if on { pins::pin(f) } else { pins::unpin(f) });
        // Windows needs a moment for its list.
        const SOON: Duration = Duration::from_millis(3200);
        self.looked = Instant::now().checked_sub(SOON);
        ctx.request_repaint_after(Duration::from_secs(1));
    }

    /// The Recycle Bin does not tell when it changes.
    fn read_soon(&mut self, ctx: &Context, browse: &mut Browse) {
        browse.reread = Some(Instant::now());
        ctx.request_repaint_after(Duration::from_millis(500));
    }

    /// Opens what is chosen: folders here or in tabs, and files with the program that they belong to.
    fn open_picked(&mut self, ctx: &Context, browse: &mut Browse, tabs: bool) {
        let all = browse.picked();
        self.open_entries(ctx, browse, all, tabs);
    }

    fn open_entries(&mut self, ctx: &Context, browse: &mut Browse, all: Vec<Entry>, tabs: bool) {
        if browse.place.is_bin() {
            return self.act(ctx, 0, browse, Do::Properties);
        }
        let one = all.len() == 1;
        let mut files = Vec::new();
        for entry in all {
            // A shortcut to a folder leads there.
            let leads = (entry.id.is_none() && entry.ending() == "lnk").then(|| work::target(&entry.path)).flatten().filter(|t| Path::new(t).is_dir());
            let place = match leads {
                Some(folder) => Place::Folder(place::tidy(&folder)),
                None if entry.dir => Place::of(&entry.path, &entry.name),
                None if entry.id.is_some() && !place::is_path(&entry.path) => {
                    menu::verb(Of::Things(vec![entry.what()]), "open");
                    continue;
                }
                None => {
                    files.push(entry.path);
                    continue;
                }
            };
            if one && !tabs { browse.go(ctx, place) } else { self.wishes.push(Wish::Tab(place, false)) }
        }
        self.open_files(files, browse);
    }

    /// Films, music, pictures, PDFs, archives and torrents open in a tab, when the user has it so.
    fn open_files(&mut self, files: Vec<String>, browse: &Browse) {
        let mut pictures = Vec::new();
        let mut written: Vec<String> = Vec::new();
        let mut play = Vec::new();
        let mut torrents = Vec::new();
        let ours = face().ours;
        for file in files {
            match () {
                _ if ours && (library::is_media(&file) || library::is_playlist(&file)) => play.push(file),
                _ if ours && links::is_torrent_file(&file) => torrents.push(file),
                _ if ours && archives::is_archive(&file) && !crate::viewer::is_shown(&file) => self.wishes.push(Wish::Archive(file.into())),
                // Who opens a text mostly wants to write in it, in the program that they chose for that.
                _ if ours && crate::viewer::is_shown(&file) && !crate::viewer::is_written(&file) => pictures.push(file),
                // The same for Office files, mails and fonts. Without such a program they can at least be read.
                _ if ours && [crate::viewer::is_office, crate::viewer::is_novel, crate::viewer::is_mail, crate::viewer::is_font, crate::viewer::is_base, crate::viewer::is_model].iter().any(|is| is(&file)) && (archives::is_archive(&file) || !win::has_program(&crate::viewer::ending(&file))) => written.push(file),
                _ => open_outside(file),
            }
        }
        if !pictures.is_empty() {
            let mut at = 0;
            // One brings the others along, in the order in which they are seen here.
            if let [one] = &pictures[..] {
                let beside: Vec<String> = browse.pictures().into_iter().map(|e| e.path.clone()).collect();
                if let Some(n) = beside.iter().position(|p| p == one) {
                    (pictures, at) = (beside, n);
                }
            }
            self.wishes.push(Wish::View(pictures.into_iter().map(Into::into).collect(), at));
        }
        if !written.is_empty() {
            self.wishes.push(Wish::View(written.into_iter().map(Into::into).collect(), 0));
        }
        if !play.is_empty() {
            self.wishes.push(Wish::Play(play));
        }
        if !torrents.is_empty() {
            self.wishes.push(Wish::Torrents(torrents));
        }
    }

    /// Goes to what was typed as an address.
    fn go_to(&mut self, ctx: &Context, browse: &mut Browse, typed: &str) {
        match place::read(typed, &browse.place) {
            Meant::Place(place) => browse.go(ctx, place),
            Meant::File(file) => {
                browse.address = None;
                self.open_files(vec![file], browse);
            }
            Meant::Other(what) => {
                browse.address = None;
                std::thread::spawn(move || win::shell_open(&what));
            }
            Meant::Nothing if typed.trim().is_empty() => browse.address = None,
            Meant::Nothing => self.tell("There is no such folder or file."),
        }
    }

    fn read_branch(&mut self, ctx: &Context, path: &str) {
        let (hidden, folder) = (face().hidden, path.to_owned());
        self.tree.entry(path.to_owned()).or_default().look(ctx, move || Some(pins::folders_in(&folder, hidden)));
    }

    /// Files that were dragged with the right button: what is to become of them?
    fn ask_about_drop(&mut self, ctx: &Context, tab: u64) {
        let Some(asked) = drag::question() else { return };
        let row = |sign, text, how| Row::line(sign, text, "", Do::Drop(asked.files.clone(), asked.to.clone(), how));
        let rows = vec![
            row('\u{E8C8}', "Copy here", Dropped::Copy),
            row('\u{E8DE}', "Move here", Dropped::Move),
            row('\u{E71B}', "Create shortcuts here", Dropped::Link),
            Row::Gap,
            Row::line('\u{E711}', "Cancel", "", Do::Nothing),
        ];
        self.menu = Some(Menu::plain(tab, asked.at, rows));
        ctx.request_repaint();
    }
}

fn act_of(pack: PackKind) -> Do {
    Do::Archive(Act::PackAs(pack))
}

/// Of an entry of the shell or a path, for the menu.
fn thing(path: &str) -> Of {
    Of::Things(vec![What::file(path)])
}

fn app_icon(nav: Nav) -> Icon {
    nav.app_icon()
}

fn app_name(nav: Nav) -> &'static str {
    nav.app_name()
}

// --- The picture tour ---

impl Explorer {
    /// Goes through what a tab can show, in the folder of `TOOLBOX_FILES`, which can be one of a phone, too.
    pub fn tour_step(&mut self, ctx: &Context, tab: u64) {
        let Ok(folder) = std::env::var("TOOLBOX_FILES") else { return };
        let Some(mut browse) = self.tabs.remove(&tab) else { return };
        let face = face();
        let step = self.tour;
        self.tour += 1;
        let within = |name: &str| Path::new(&folder).join(name).to_string_lossy().into_owned();
        let middle = ctx.content_rect().center();
        let look = |how, group| crate::explorer::settings::View { how, by: By::Name, down: false, group };
        match step {
            0 => browse.go(ctx, Place::of(&folder, last_name(&folder))),
            1 => {
                crate::explorer::settings::change(|s| s.preview = true);
                browse.choose(browse.flat.len().saturating_sub(3), false, false);
            }
            2 => {
                browse.choose(1, true, false);
                self.open_menu(ctx, tab, &browse, &face, middle, true);
            }
            3 => {
                browse.chosen.clear();
                self.open_menu(ctx, tab, &browse, &face, middle - egui::vec2(160.0, 180.0), false);
                if let Some(menu) = &mut self.menu {
                    menu.open_for_tour("New");
                }
            }
            4 => {
                self.menu = None;
                crate::explorer::settings::change(|s| s.preview = false);
                browse.set_view(&face, |v| *v = look(How::Details, Group::Kind));
            }
            5 => {
                browse.set_view(&face, |v| *v = look(How::Icons(128), Group::None));
                browse.choose_all();
            }
            6 => {
                browse.choose(2, false, false);
                let path = browse.last.clone().unwrap_or_default();
                browse.rename(&path, &face);
            }
            7 => {
                browse.renaming = None;
                browse.set_view(&face, |v| v.how = How::List);
            }
            8 => {
                browse.typed = "a".into();
                browse.typed_anew();
            }
            9 => browse.go(ctx, Place::Folder(within("Empty"))),
            10 => {
                browse.go(ctx, Place::Folder(folder.clone()));
                browse.address = Some(folder.clone());
                browse.focus_address = true;
            }
            // The quick look, on a picture and on something else.
            11 => {
                browse.address = None;
                let picture = browse.pictures().first().map(|e| e.path.clone());
                if let Some(n) = picture.and_then(|p| browse.place_of(&p)) {
                    browse.choose(n, false, false);
                }
                self.large = Some(Default::default());
            }
            12 => {
                let other = (0..browse.flat.len()).find(|n| browse.at(*n).is_some_and(|e| e.ending() == "txt"));
                browse.choose(other.unwrap_or_default(), false, false);
                // It closed when there was no picture.
                self.large.get_or_insert_default();
            }
            // A film and an archive, beside the list and large, and a song.
            13..=17 => {
                crate::explorer::settings::change(|s| s.preview = true);
                let wanted = |name: &str| match step {
                    13 | 14 => library::is_media(name) && !library::is_audio(name),
                    17 => library::is_audio(name),
                    _ => archives::is_archive(name) && !crate::viewer::is_shown(name),
                };
                self.large = matches!(step, 14 | 15 | 17).then(Default::default);
                if let Some(n) = (0..browse.flat.len()).find(|n| browse.at(*n).is_some_and(|e| wanted(&e.name))) {
                    browse.choose(n, false, false);
                    if let Some(entry) = browse.at(n).filter(|_| matches!(step, 13 | 17)) {
                        self.playing.open(ctx, entry);
                        self.playing.toggle(ctx);
                    }
                }
            }
            _ => {}
        }
        self.tabs.insert(tab, browse);
    }
}

#[cfg(test)]
mod tests;
