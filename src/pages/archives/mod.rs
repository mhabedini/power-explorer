//! The archives: one is looked through like a folder, and the work on all of them is in one list.

pub mod held;
pub mod look;
mod settings;
mod sheets;
pub mod small;
mod tasks;
pub mod tree;

use crate::archives::make::Changes;
use crate::archives::queue::{After, State, desk};
use crate::archives::settings::kept;
use crate::archives::worker::{Outcome, Run, Task};
use crate::archives::{self, Answer, Keys, Listing, Question, Trouble, open, unpack};
use crate::files::size_text;
use crate::fluent::{self, Words, line, line_far, within};
use crate::i18n::{self, tr};
use crate::icons::{self, Icon};
use crate::pages::downloads::{near_row, note};
use crate::widths::{Pane, Table};
use crate::{ui, win};
use eframe::egui::{self, Align2, Key, Margin, Modifiers, Rect, Response, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, Ui, Vec2, pos2, vec2};
use held::{Held, Then};
use look::Look;
use settings::SettingsPage;
use sheets::{Asking, From, Making, Sheet, Unpacking};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tree::{Node, Tree};

const SIDE: Pane = Pane::new("archives-side", 212.0, 140.0);
/// The list keeps so much beside it.
const LEFT: f32 = 600.0;
const TABLE: Table = Table { name: "archives", first: 200.0 };
const ROW: f32 = 36.0;
const HEAD: f32 = 32.0;
const FOOT: f32 = 34.0;
const PREVIEW: Pane = Pane::new("archives-preview", 292.0, 200.0);
const LIST: f32 = 300.0;

#[derive(Clone, Copy, PartialEq, Default, Debug)]
enum Tab {
    #[default]
    Archive,
    Tasks,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Column {
    Name,
    Size,
    Packed,
    Kind,
    Changed,
    Crc,
}

impl Column {
    fn name(self) -> &'static str {
        match self {
            Column::Name => "Name",
            Column::Size => "Size",
            Column::Packed => "Packed size",
            Column::Kind => "Kind",
            Column::Changed => "Date changed",
            Column::Crc => "CRC-32",
        }
    }

    fn width(self) -> f32 {
        match self {
            Column::Name => 0.0,
            Column::Size | Column::Packed => 88.0,
            Column::Kind => 104.0,
            Column::Changed => 134.0,
            Column::Crc => 84.0,
        }
    }
}

/// The columns that have room, with where each begins and how wide it is.
fn columns(width: f32) -> Vec<(Column, f32, f32)> {
    let mut list = vec![Column::Size, Column::Packed, Column::Kind, Column::Changed, Column::Crc];
    let all = |list: &[Column]| list.iter().map(|c| c.width()).sum::<f32>();
    for least in [Column::Crc, Column::Kind, Column::Packed, Column::Changed] {
        if width - all(&list) < 260.0 {
            list.retain(|c| *c != least);
        }
    }
    let wide = TABLE.wide(&list.iter().map(|c| (c.name(), c.width())).collect::<Vec<_>>(), width - 16.0);
    let name = width - wide.iter().sum::<f32>() - 16.0;
    let mut columns = vec![(Column::Name, 12.0, name - 12.0)];
    let mut start = name + 4.0;
    for (column, wide) in list.into_iter().zip(wide) {
        columns.push((column, start, wide));
        start += wide;
    }
    columns
}

/// The archive that is looked at.
struct Opened {
    path: PathBuf,
    listing: Arc<Listing>,
    tree: Tree,
    password: Option<String>,
}

impl Opened {
    fn name(&self) -> String {
        self.path.file_name().unwrap_or_default().to_string_lossy().into_owned()
    }

    fn keys(&self) -> Keys {
        Keys { given: self.password.clone(), saved: Vec::new() }
    }

    fn is_rar(&self) -> bool {
        self.listing.formats.first().is_some_and(|f| f.starts_with("Rar"))
    }

    /// Files in it can be added, deleted and renamed.
    fn changes(&self) -> bool {
        self.listing.changes || self.is_rar() && self.listing.parts.len() == 1 && archives::rar::program().is_some()
    }
}

/// The archive, the folder in it, the words that are looked for, and the order.
type Key4 = (usize, String, String, Option<(Column, bool)>);

struct Opening {
    path: PathBuf,
    run: Run,
    /// It was open before, and is read again after a change.
    again: bool,
}

#[derive(Default)]
pub struct Archives {
    tab: Tab,
    open: Option<Opened>,
    opening: Option<Opening>,
    failed: Option<(PathBuf, Trouble)>,
    /// The folder in the archive, with `\` between the names.
    folder: String,
    past: Vec<String>,
    chosen: BTreeSet<String>,
    last: Option<String>,
    sort: Option<(Column, bool)>,
    search: String,
    find: bool,
    held: Held,
    sheet: Option<Sheet>,
    asking: Option<Asking>,
    /// Passwords to save once they have opened something.
    to_save: Vec<(From, String)>,
    settings: Option<SettingsPage>,
    ordered: Option<(Key4, Arc<Vec<Node>>)>,
    /// The mouse was let go of while Windows was moving files. egui has not heard of it.
    pub let_go: bool,
    /// The user agreed to stop the work and close the window.
    pub leave: bool,
    toured: usize,
}

/// The ending of a file says that it is an archive.
pub fn is_archive(path: &str) -> bool {
    let ending = open::ending(Path::new(path));
    let part = |start: &str| ending.strip_prefix(start).is_some_and(|n| n.len() >= 2 && n.bytes().all(|b| b.is_ascii_digit()));
    ENDINGS.contains(&ending.as_str()) || part("r") || part("z") || ending.len() == 3 && ending.bytes().all(|b| b.is_ascii_digit())
}

pub const ENDINGS: [&str; 46] = [
    "7z", "zip", "zipx", "rar", "tar", "gz", "tgz", "bz2", "tbz", "tbz2", "xz", "txz", "zst", "tzst", "lz4", "tlz4", "br", "lzma", "tlz", "cab", "iso", "wim", "esd", "arj", "lzh", "lha", "cpio", "deb", "rpm", "dmg", "vhd",
    "vhdx", "jar", "apk", "xpi", "cbz", "cbr", "cb7", "cbt", "z", "taz", "ar", "xar", "pkg", "squashfs", "swm",
];

impl Archives {
    // --- For the rest of the program ---

    /// Shows what is in an archive.
    pub fn open(&mut self, ctx: &egui::Context, path: &Path) {
        self.start_opening(ctx, path.to_owned(), None, false);
        self.tab = Tab::Archive;
        self.settings = None;
    }

    /// What was dropped on the page.
    pub fn take(&mut self, ctx: &egui::Context, paths: Vec<PathBuf>) {
        // They come from here.
        if paths.iter().all(|p| self.held.owns(p)) {
            return;
        }
        let archives = paths.iter().all(|p| p.is_file() && is_archive(&p.to_string_lossy()));
        let into = self.open.as_ref().is_some_and(|o| o.changes()) && self.tab == Tab::Archive;
        self.settings = None;
        self.sheet = match &paths[..] {
            [one] if archives && !into => {
                self.open(ctx, one);
                return;
            }
            _ if into => Some(Sheet::Dropped(paths)),
            _ if archives => Some(Sheet::Unpack(Box::new(Unpacking::new(paths, None, String::new(), None)))),
            _ => Some(Sheet::Make(Box::new(Making::new(paths)))),
        };
    }

    /// Asks how to unpack these.
    pub fn unpack_asked(&mut self, paths: Vec<PathBuf>) {
        self.settings = None;
        self.sheet = Some(Sheet::Unpack(Box::new(Unpacking::new(paths, None, String::new(), None))));
    }

    /// Asks how to pack these.
    pub fn pack_asked(&mut self, paths: Vec<PathBuf>) {
        self.settings = None;
        self.sheet = Some(Sheet::Make(Box::new(Making::new(paths))));
    }

    pub fn show_tasks(&mut self) {
        self.settings = None;
        self.tab = Tab::Tasks;
    }

    /// The window is to close while something is worked on.
    pub fn ask_to_leave(&mut self) {
        self.show_tasks();
        self.sheet = Some(Sheet::Leaving);
    }

    fn start_opening(&mut self, ctx: &egui::Context, path: PathBuf, password: Option<String>, again: bool) {
        let wake = ctx.clone();
        let given = password.or_else(|| self.open.as_ref().filter(|o| o.path == path).and_then(|o| o.password.clone()));
        let task = Task::List { archive: path.clone(), keys: Keys { given, saved: kept().passwords() } };
        self.failed = None;
        self.opening = Some(Opening { path, run: Run::start(&task, move || wake.request_repaint()), again });
    }

    /// What goes on whichever page is shown. The questions of the work are answered here.
    pub fn windows(&mut self, ctx: &egui::Context) {
        self.mind_opening(ctx);
        let done = self.held.look(ctx, self.open.as_ref().map(|o| o.path.as_path()));
        if let Some(done) = done {
            if let Some(password) = done.password {
                self.remember(From::Held, &password);
                if let Some(open) = &mut self.open {
                    open.password = Some(password);
                }
            }
            if let Some(trouble) = done.trouble {
                self.sheet = Some(Sheet::Said(trouble));
            }
            self.let_go |= done.let_go;
            if let Some(inside) = done.inside {
                self.held.spare(&inside);
                self.open(ctx, &inside);
            }
        }
        let changed = desk().changed();
        if let Some(open) = &self.open
            && self.opening.is_none()
            && changed.iter().any(|c| open.listing.parts.contains(c) || *c == open.path)
        {
            let path = open.path.clone();
            self.start_opening(ctx, path, None, true);
        }
        save_passwords(&mut self.to_save);
        self.questions(ctx);
        self.sheets(ctx);
    }

    /// Saves a password that was right, when the user wanted that.
    fn remember(&mut self, from: From, password: &str) {
        if let Some(at) = self.to_save.iter().position(|(f, _)| *f == from) {
            let (_, asked) = self.to_save.remove(at);
            if asked == password {
                let name = self.open.as_ref().map(Opened::name).unwrap_or_default();
                kept().save_password(&name, password);
            }
        }
    }

    fn mind_opening(&mut self, ctx: &egui::Context) {
        let Some(outcome) = self.opening.as_ref().and_then(|o| o.run.live().outcome) else { return };
        let Some(Opening { path, again, .. }) = self.opening.take() else { return };
        match outcome {
            Ok(Outcome::Listing(listing)) => {
                let tree = Tree::of(&listing);
                let password = listing.password.clone();
                if !again {
                    self.held.clear();
                    (self.folder, self.past, self.sort) = (String::new(), Vec::new(), None);
                    self.search.clear();
                    if !self.held.owns(&path) {
                        kept().opened(&path);
                    }
                    // An archive with nothing but one folder begins inside it.
                    if let [only] = tree.at("")
                        && only.dir
                    {
                        self.folder = only.path.clone();
                    }
                }
                if !tree.has(&self.folder) {
                    self.folder.clear();
                }
                self.chosen.clear();
                self.last = None;
                self.open = Some(Opened { path, listing: Arc::from(listing), tree, password: password.clone() });
                if let Some(password) = password {
                    self.remember(From::Opening, &password);
                }
            }
            Ok(_) => {}
            Err(Trouble::Stopped | Trouble::NeedsPassword) if !again => {}
            Err(trouble) => {
                if again {
                    self.open = None;
                }
                self.failed = Some((path, trouble));
            }
        }
        self.to_save.retain(|(f, _)| *f != From::Opening);
        ctx.request_repaint();
    }

    fn close(&mut self) {
        self.held.clear();
        (self.open, self.failed) = (None, None);
        self.chosen.clear();
    }

    // --- The page ---

    pub fn show(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if let Some(settings) = &mut self.settings {
            if settings.show(ui) {
                self.settings = None;
            }
            return;
        }
        let area = ui.available_rect_before_wrap();
        let wide = SIDE.wide(area.width(), LEFT);
        let side = ui::part(area, 0.0, wide);
        let main = ui::part(area, wide, area.width() - wide);
        within(ui, side.shrink2(vec2(10.0, 0.0)).with_min_y(area.top() + 4.0), ui::column(), |ui| self.sidebar(ui));
        let main = main.with_max_x(main.right() - if i18n::farsi() { 0.0 } else { 16.0 }).with_min_x(main.left() + if i18n::farsi() { 16.0 } else { 0.0 });
        let bar = Rect::from_min_size(main.min, vec2(main.width(), 44.0));
        within(ui, bar, near_row(), |ui| self.toolbar(ui));
        let mut rest = Rect::from_min_max(pos2(main.left(), bar.bottom() + 4.0), pos2(main.right(), main.bottom() - 10.0));
        if self.tab == Tab::Tasks {
            self.tasks(ui, rest);
            return SIDE.handle(ui, side, false, area.width(), LEFT);
        }
        rest = self.running(ui, rest);
        rest = self.notes(ui, rest);
        match self.open.is_some() {
            true => self.archive(ui, rest),
            false => self.start(ui, rest),
        }
        SIDE.handle(ui, side, false, area.width(), LEFT);
        if self.sheet.is_none() && self.asking.is_none() {
            self.keys(&ctx);
        }
    }

    // --- The side ---

    fn sidebar(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 2.0;
        let ctx = ui.ctx().clone();
        let name = self.open.as_ref().map_or(Words::ours("Open an archive"), |o| Words::Name(i18n::whole(&o.name())));
        if entry(ui, '\u{E7B8}', &name, self.tab == Tab::Archive, "", false) {
            self.tab = Tab::Archive;
        }
        let rows = desk().rows();
        let going = rows.iter().filter(|r| !r.state.is_over()).count();
        let asks = rows.iter().any(|r| r.state == State::Asks || r.state == State::Failed);
        let count = if going > 0 { going.to_string() } else { String::new() };
        if entry(ui, '\u{E9D5}', &Words::ours("Work in progress"), self.tab == Tab::Tasks, &count, asks) {
            self.tab = Tab::Tasks;
        }
        let recent = kept().settings().recent.clone();
        if recent.is_empty() {
            return;
        }
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            ui::text(ui, "Opened lately", 12.0, false, ui::c().muted);
        });
        let mut open = None;
        ScrollArea::vertical().id_salt("recent archives").auto_shrink(false).show(ui, |ui| {
            for path in &recent {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let on = self.tab == Tab::Archive && self.open.as_ref().is_some_and(|o| o.path == *path);
                let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
                response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, &*name));
                if response.hovered() {
                    ui.painter().rect_filled(rect, 5.0, ui::c().subtle);
                }
                ui::glyph(ui, ui::part(rect, 12.0, 18.0).center(), '\u{F012}', 14.0, ui::c().muted);
                line(ui, ui::part(rect, 40.0, rect.width() - 46.0).with_min_y(rect.top() + 7.0), &Words::Name(i18n::whole(&name)), 13.0, on, ui::c().ink);
                if response.has_focus() {
                    ui::focus_ring(ui, rect);
                }
                if response.clicked() {
                    open = Some(path.clone());
                }
                egui::Popup::context_menu(&response).show(|ui| {
                    ui.set_width(230.0);
                    if fluent::item(ui, Some('\u{E838}'), &Words::ours("Show in folder")) {
                        let _ = crate::explorer::reveal(&path.to_string_lossy());
                        ui.close();
                    }
                    if fluent::item(ui, Some('\u{E711}'), &Words::ours("Remove from this list")) {
                        kept().change(|s| s.recent.retain(|r| r != path));
                        ui.close();
                    }
                });
                response.on_hover_ui(|ui| {
                    ui.set_max_width(460.0);
                    ui::as_is(ui, &path.to_string_lossy(), 13.0, false, ui::c().ink);
                });
            }
        });
        if let Some(path) = open {
            self.open(&ctx, &path);
        }
    }

    // --- The top ---

    fn toolbar(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        ui.spacing_mut().item_spacing.x = 4.0;
        let looking = self.tab == Tab::Archive && self.open.is_some();
        if looking {
            if ui::tip(ui::primary(ui, if self.chosen.is_empty() { "Unpack all" } else { "Unpack these" }), "Choose a folder and unpack (Ctrl+E)").clicked() {
                self.ask_unpack();
            }
            ui.add_space(6.0);
            let changes = self.open.as_ref().is_some_and(Opened::changes);
            ui.add_enabled_ui(changes, |ui| {
                let add = fluent::icon_button(ui, '\u{E710}', if changes { "Add to the archive" } else { "This kind of archive cannot be changed" }, false);
                fluent::menu(&add, false, |ui| self.add_menu(ui));
            });
            ui.add_enabled_ui(changes && !self.chosen.is_empty(), |ui| {
                if fluent::icon_button(ui, '\u{E74D}', "Delete from the archive", false).clicked() {
                    self.ask_delete();
                }
            });
            if fluent::icon_button(ui, '\u{E8FF}', "Preview", self.held.side).clicked() {
                self.held.side = !self.held.side;
            }
            if fluent::icon_button(ui, '\u{E9D5}', "Test the archive", false).clicked() {
                self.test();
            }
            let more = fluent::icon_button(ui, '\u{E712}', "More", false);
            fluent::menu(&more, false, |ui| self.more_menu(ui));
        } else {
            if ui::tip(ui::primary(ui, "Pack files"), "Make a new archive (Ctrl+N)").clicked() {
                self.choose_to_pack(false);
            }
            ui.add_space(6.0);
            if fluent::icon_button(ui, '\u{E8E5}', "Open an archive (Ctrl+O)", false).clicked() {
                self.choose_to_open(&ctx);
            }
            if fluent::icon_button(ui, '\u{E8F4}', "Pack a folder", false).clicked() {
                self.choose_to_pack(true);
            }
            let more = fluent::icon_button(ui, '\u{E712}', "More", false);
            fluent::menu(&more, false, |ui| {
                if fluent::item(ui, Some('\u{E8DE}'), &Words::ours("Unpack several archives")) {
                    let all = choose_archives("Unpack several archives", true);
                    if !all.is_empty() {
                        self.unpack_asked(all);
                    }
                }
                if fluent::item(ui, Some('\u{E8AB}'), &Words::ours("Change to another format")) {
                    let all = choose_archives("Change to another format", true);
                    if !all.is_empty() {
                        self.sheet = Some(Sheet::Make(Box::new(Making::convert(all, None))));
                    }
                }
                if fluent::item(ui, Some('\u{E9D5}'), &Words::ours("Test archives")) {
                    for archive in choose_archives("Test archives", true) {
                        desk().add(Task::Test { archive, keys: Keys::default() }, After::default());
                        self.tab = Tab::Tasks;
                    }
                }
                if fluent::item(ui, Some('\u{E90F}'), &Words::ours("Repair an archive")) {
                    for archive in choose_archives("Repair an archive", false) {
                        self.repair(archive, Keys::default());
                    }
                }
                if fluent::item(ui, Some('\u{E8EF}'), &Words::ours("Checksums of files")) {
                    let files: Vec<PathBuf> = win::open_files("Checksums of files", &[], true).into_iter().map(Into::into).collect();
                    if !files.is_empty() {
                        desk().add(Task::SumsOf(files), After::default());
                        self.tab = Tab::Tasks;
                    }
                }
            });
        }
        ui.with_layout(ui::from_far(), |ui| {
            if fluent::icon_button(ui, '\u{E713}', "Settings of the archives", false).clicked() {
                self.settings = Some(SettingsPage::new());
            }
            if !looking {
                return;
            }
            let width = (ui.available_width() - 8.0).clamp(60.0, 230.0);
            let field = TextEdit::singleline(&mut self.search).hint_text(tr("Search in the archive")).align(Align2([ui::near(), egui::Align::Center])).margin(Margin::symmetric(10, 7)).desired_width(width);
            let response = ui.add(field);
            if std::mem::take(&mut self.find) {
                response.request_focus();
            }
            if response.changed() {
                self.chosen.clear();
            }
            if response.has_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
                self.search.clear();
            }
        });
    }

    fn add_menu(&mut self, ui: &mut Ui) {
        if fluent::item(ui, Some('\u{E8E5}'), &Words::ours("Add files")) {
            self.add(win::open_files("Add files", &[], true).into_iter().map(Into::into).collect());
        }
        if fluent::item(ui, Some('\u{E8B7}'), &Words::ours("Add a folder")) {
            self.add(win::pick_folder("Add a folder").into_iter().map(Into::into).collect());
        }
        if fluent::item(ui, Some('\u{E8F4}'), &Words::ours("New folder")) {
            self.sheet = Some(Sheet::NewFolder(String::new()));
        }
    }

    fn more_menu(&mut self, ui: &mut Ui) {
        let Some(open) = &self.open else { return };
        let (path, keys, password, locked) = (open.path.clone(), open.keys(), open.password.clone(), open.listing.entries.iter().any(|e| e.locked));
        let item = |ui: &mut Ui, symbol, text: &str| {
            let clicked = fluent::item(ui, Some(symbol), &Words::ours(text));
            if clicked {
                ui.close();
            }
            clicked
        };
        if item(ui, '\u{E8AB}', "Change to another format") {
            self.sheet = Some(Sheet::Make(Box::new(Making::convert(vec![path.clone()], password))));
        }
        if item(ui, '\u{E90F}', "Repair") {
            self.repair(path.clone(), keys.clone());
        }
        if item(ui, '\u{E8EF}', "Checksums") {
            let items = self.items();
            desk().add(Task::SumsInside { archive: path.clone(), items, keys }, After::default());
            self.tab = Tab::Tasks;
        }
        if locked && self.open.as_ref().is_some_and(|o| o.password.is_none()) && item(ui, '\u{E8D7}', "Look for the password among mine") {
            // The test tries the saved ones first, and asks only when none is right.
            self.test();
        }
        if item(ui, '\u{E946}', "About this archive") {
            self.sheet = Some(Sheet::About);
        }
        if item(ui, '\u{E838}', "Show in folder") {
            let _ = crate::explorer::reveal(&path.to_string_lossy());
        }
        if item(ui, '\u{E8E5}', "Open another archive") {
            let ctx = ui.ctx().clone();
            self.choose_to_open(&ctx);
        }
        if item(ui, '\u{E711}', "Close the archive") {
            self.close();
        }
    }

    // --- What the buttons do ---

    pub fn choose_to_open(&mut self, ctx: &egui::Context) {
        if let Some(path) = choose_archives("Open an archive", false).first() {
            self.open(ctx, path);
        }
    }

    fn choose_to_pack(&mut self, folder: bool) {
        let chosen: Vec<PathBuf> = if folder { win::pick_folder("Pack a folder").into_iter().map(Into::into).collect() } else { win::open_files("Pack files", &[], true).into_iter().map(Into::into).collect() };
        if !chosen.is_empty() {
            self.pack_asked(chosen);
        }
    }

    fn test(&mut self) {
        if let Some(open) = &self.open {
            desk().add(Task::Test { archive: open.path.clone(), keys: open.keys() }, After::default());
            self.tab = Tab::Tasks;
        }
    }

    fn repair(&mut self, archive: PathBuf, keys: Keys) {
        desk().add(Task::Repair { archive, keys }, After { show: true, ..After::default() });
        self.tab = Tab::Tasks;
    }

    /// The nodes that are chosen.
    fn picked(&self) -> Vec<Node> {
        let Some(open) = &self.open else { return Vec::new() };
        self.chosen.iter().filter_map(|p| open.tree.node(p).cloned()).collect()
    }

    /// Their numbers in the archive, or `None` for all.
    fn items(&self) -> Option<Vec<u32>> {
        let open = self.open.as_ref().filter(|_| !self.chosen.is_empty())?;
        Some(self.picked().iter().flat_map(|n| open.tree.entries(n)).map(|i| open.listing.entries[i].index).collect())
    }

    /// The folder that is shown, as it is written in the archive.
    fn base(&self) -> String {
        // Of what a search found each keeps its folders.
        if !self.search.trim().is_empty() {
            return String::new();
        }
        self.open.as_ref().and_then(|o| o.tree.node(&self.folder)).map(|n| n.raw.clone()).unwrap_or_default()
    }

    fn ask_unpack(&mut self) {
        let Some(open) = &self.open else { return };
        let base = if self.chosen.is_empty() { String::new() } else { self.base() };
        self.sheet = Some(Sheet::Unpack(Box::new(Unpacking::new(vec![open.path.clone()], self.items(), base, open.password.clone()))));
    }

    fn unpack_here(&mut self, own_folder: bool) {
        let Some(open) = &self.open else { return };
        let s = kept().settings();
        let to = open.path.parent().unwrap_or(Path::new("")).to_owned();
        let order = unpack::Order { archive: open.path.clone(), to, items: self.items(), base: if self.chosen.is_empty() { String::new() } else { self.base() }, own_folder, same: s.same, keep_damaged: false, keys: open.keys() };
        desk().add(Task::Unpack(order), After { show: s.show_after, ..After::default() });
    }

    fn ask_delete(&mut self) {
        let picked = self.picked();
        if self.open.as_ref().is_some_and(Opened::changes) && !picked.is_empty() {
            self.sheet = Some(Sheet::Delete(picked));
        }
    }

    fn change(&mut self, changes: Changes) {
        if let Some(open) = &self.open {
            desk().add(Task::Change { archive: open.path.clone(), changes, keys: open.keys() }, After::default());
        }
    }

    /// Puts files into the folder that is shown.
    fn add(&mut self, files: Vec<PathBuf>) {
        if files.is_empty() {
            return;
        }
        let folder = self.open.as_ref().and_then(|o| o.tree.node(&self.folder)).map(|n| n.raw.clone()).unwrap_or_default();
        let name = |p: &PathBuf| {
            let own = p.file_name().unwrap_or_default().to_string_lossy();
            if folder.is_empty() { own.into_owned() } else { format!("{folder}\\{own}") }
        };
        let add: Vec<(PathBuf, String)> = files.iter().map(|p| (p.clone(), name(p))).collect();
        let there: Vec<String> = self.open.as_ref().map_or(&[][..], |o| o.tree.at(&self.folder)).iter().filter(|n| add.iter().any(|(_, a)| a.eq_ignore_ascii_case(&n.raw))).map(|n| n.name.clone()).collect();
        let changes = Changes { add, ..Changes::default() };
        if there.is_empty() {
            self.change(changes);
        } else {
            self.sheet = Some(Sheet::Replace(there, changes));
        }
    }

    // --- Above the list ---

    /// What is worked on now, in one line, so that nobody has to look for it.
    fn running(&mut self, ui: &mut Ui, mut rest: Rect) -> Rect {
        let rows = desk().rows();
        let Some(row) = rows.iter().find(|r| !r.state.is_over() && r.state != State::Waits) else { return rest };
        let rect = Rect::from_min_size(rest.min, vec2(rest.width(), 52.0));
        rest.min.y = rect.bottom() + 6.0;
        let p = ui::c();
        ui.painter().rect(rect, 6.0, p.card, Stroke::new(1.0, fluent::edge(0.0)), StrokeKind::Inside);
        if tasks::strip(ui, rect, row) {
            self.tab = Tab::Tasks;
        }
        rest
    }

    fn notes(&mut self, ui: &mut Ui, mut rest: Rect) -> Rect {
        if let Some((path, trouble)) = self.failed.clone().filter(|_| self.open.is_some()) {
            let text = format!("{}: {}", i18n::whole(&path.file_name().unwrap_or_default().to_string_lossy()), tr(&trouble.text()));
            if note(ui, &mut rest, '\u{E783}', &Words::Name(text), &["Close"]).is_some() {
                self.failed = None;
            }
        }
        let Some(open) = &self.open else { return rest };
        if let Some(trouble) = &open.listing.trouble {
            let (path, keys) = (open.path.clone(), open.keys());
            if note(ui, &mut rest, '\u{E7BA}', &Words::Ours(trouble.text()), &["Repair"]).is_some() {
                self.repair(path, keys);
            }
        }
        if let Some(share) = self.held.share() {
            let text = if share > 0.0 { format!("Getting the files ready: {}%", (share * 100.0).floor()) } else { "Getting the files ready".to_owned() };
            if note(ui, &mut rest, '\u{E896}', &Words::Ours(text), &["Cancel"]).is_some() {
                self.held.stop();
            }
        } else if self.held.again && note(ui, &mut rest, '\u{E7C9}', &Words::ours("The files are ready now. Drag them again."), &["Close"]).is_some() {
            self.held.again = false;
        }
        let Some(open) = &self.open else { return rest };
        if let Some(changed) = self.held.changed() {
            let text = format!("You changed {}. Put it back into the archive?", i18n::whole(&changed.name));
            if !open.changes() {
                self.held.forget_change();
            } else {
                match note(ui, &mut rest, '\u{E70F}', &Words::Ours(text), &["Put it back", "No"]) {
                    Some(0) => {
                        let add = vec![(changed.file.clone(), changed.raw.clone())];
                        self.held.forget_change();
                        self.change(Changes { add, ..Changes::default() });
                    }
                    Some(_) => self.held.forget_change(),
                    None => {}
                }
            }
        }
        rest
    }

    // --- Nothing is open ---

    fn start(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui::c();
        let ctx = ui.ctx().clone();
        ui.painter().rect(rect, fluent::ROUND, p.card, Stroke::new(1.0, fluent::edge(0.0)), StrokeKind::Inside);
        let at = rect.center() - vec2(0.0, 40.0);
        if let Some(opening) = &self.opening {
            let name = opening.path.file_name().unwrap_or_default().to_string_lossy();
            ui::spinner_at(ui, at - vec2(0.0, 20.0), 28.0);
            ui::centered(ui, at + vec2(0.0, 18.0), &format!("Opening {}", i18n::whole(&name)), 15.0, false, p.ink);
            let mut stop = false;
            fluent::middle(ui, "opening", at + vec2(0.0, 60.0), 34.0, |ui| stop = ui::secondary(ui, "Cancel").clicked());
            if stop {
                self.opening = None;
            }
            return;
        }
        if let Some((path, trouble)) = self.failed.clone() {
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            ui::glyph(ui, at - vec2(0.0, 40.0), '\u{E783}', 40.0, p.fail);
            ui::centered(ui, at + vec2(0.0, 12.0), &format!("{} could not be opened", i18n::whole(&name)), 18.0, true, p.ink);
            ui::centered(ui, at + vec2(0.0, 40.0), &trouble.text(), 13.0, false, p.muted);
            fluent::middle(ui, "failed", at + vec2(0.0, 82.0), 34.0, |ui| {
                if matches!(trouble, Trouble::Damaged | Trouble::CutOff | Trouble::NotAnArchive) && ui::primary(ui, "Try to repair it").clicked() {
                    self.repair(path.clone(), Keys::default());
                }
                if ui::secondary(ui, "Open another archive").clicked() {
                    self.choose_to_open(&ctx);
                }
                if ui::secondary(ui, "Close").clicked() {
                    self.failed = None;
                }
            });
            return;
        }
        icons::paint(ui, Icon::AppArchives, Rect::from_center_size(at - vec2(0.0, 40.0), Vec2::splat(64.0)));
        ui::centered(ui, at + vec2(0.0, 18.0), "Open an archive, or pack files into a new one", 18.0, true, p.ink);
        ui::centered(ui, at + vec2(0.0, 44.0), "You can also drop files here. RAR, 7z, ZIP, ISO and many more open.", 13.0, false, p.muted);
        fluent::middle(ui, "empty", at + vec2(0.0, 86.0), 34.0, |ui| {
            if ui::primary(ui, "Open an archive").clicked() {
                self.choose_to_open(&ctx);
            }
            if ui::secondary(ui, "Pack files").clicked() {
                self.choose_to_pack(false);
            }
            if ui::secondary(ui, "Pack a folder").clicked() {
                self.choose_to_pack(true);
            }
        });
    }

    // --- The archive ---

    fn go_into(&mut self, folder: String) {
        self.search.clear();
        if folder != self.folder {
            self.past.push(std::mem::replace(&mut self.folder, folder));
        }
        self.chosen.clear();
        self.last = None;
    }

    fn go_up(&mut self) {
        if self.folder.is_empty() {
            return;
        }
        let from = self.folder.clone();
        let above = from.rsplit_once('\\').map_or("", |(f, _)| f).to_owned();
        self.go_into(above);
        // The one that was left is marked, as in Explorer.
        self.chosen = BTreeSet::from([from.clone()]);
        self.last = Some(from);
    }

    fn archive(&mut self, ui: &mut Ui, mut rest: Rect) {
        let way = Rect::from_min_size(rest.min, vec2(rest.width(), 34.0));
        self.way(ui, way);
        let foot = Rect::from_min_max(pos2(rest.left(), rest.bottom() - FOOT + 10.0), rest.max);
        self.foot(ui, foot);
        rest = Rect::from_min_max(pos2(rest.left(), way.bottom() + 4.0), pos2(rest.right(), foot.top() - 4.0));
        let room = rest.width();
        if !self.held.side || room <= 560.0 {
            return self.list(ui, rest);
        }
        let wide = PREVIEW.wide(room, LIST);
        let panel = ui::part(rest, room - wide, wide);
        self.preview(ui, panel);
        self.list(ui, ui::part(rest, 0.0, room - wide - 8.0));
        PREVIEW.handle(ui, panel, true, room, LIST);
    }

    /// The folders down to the one that is shown. Each can be clicked.
    fn way(&mut self, ui: &mut Ui, rect: Rect) {
        let Some(open) = &self.open else { return };
        let p = ui::c();
        let mut steps = vec![(open.name(), String::new())];
        let mut path = String::new();
        for name in self.folder.split('\\').filter(|n| !n.is_empty()) {
            path = if path.is_empty() { name.to_owned() } else { format!("{path}\\{name}") };
            steps.push((name.to_owned(), path.clone()));
        }
        let mut to = None;
        let mut up = false;
        within(ui, rect, near_row(), |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.add_enabled_ui(!self.folder.is_empty(), |ui| up = fluent::icon_button(ui, '\u{E74A}', "Up one folder (Backspace)", false).clicked());
            // From the end, as the last folders say most.
            let mut room = ui.available_width() - 30.0;
            let wide: Vec<f32> = steps.iter().map(|(n, _)| fluent::fitted(ui, &Words::Name(i18n::whole(n)), 14.0, true, p.ink, 220.0).0.size().x + 36.0).collect();
            let mut first = steps.len() - 1;
            room -= wide[first];
            while first > 0 && room > wide[first - 1] {
                first -= 1;
                room -= wide[first];
            }
            if first > 0 {
                ui::text(ui, "…", 14.0, false, p.muted);
            }
            for (i, (name, path)) in steps.iter().enumerate().skip(first) {
                let last = i + 1 == steps.len();
                let laid = fluent::fitted(ui, &Words::Name(i18n::whole(name)), 14.0, last, if last { p.ink } else { p.muted }, 220.0);
                let size = laid.0.size();
                let (cell, response) = ui.allocate_exact_size(vec2(size.x + 16.0, 30.0), Sense::click());
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, true, name));
                if response.hovered() {
                    ui.painter().rect_filled(cell, 4.0, p.subtle);
                }
                ui::draw_as_is(ui, Rect::from_center_size(cell.center(), size), laid);
                if response.has_focus() {
                    ui::focus_ring(ui, cell);
                }
                if response.clicked() {
                    to = Some(path.clone());
                }
                if !last {
                    let (gap, _) = ui.allocate_exact_size(vec2(14.0, 30.0), Sense::hover());
                    ui::glyph(ui, gap.center(), if i18n::farsi() { '\u{E76B}' } else { '\u{E76C}' }, 9.0, p.muted);
                }
            }
        });
        if up {
            self.go_up();
        }
        if let Some(to) = to {
            self.go_into(to);
        }
    }

    /// What the list shows, in its order. Kept until something about it changes, as it may be long.
    fn shown(&mut self) -> Arc<Vec<Node>> {
        let key = (self.open.as_ref().map_or(0, |o| Arc::as_ptr(&o.listing) as usize), self.folder.clone(), self.search.trim().to_owned(), self.sort);
        if self.ordered.as_ref().is_none_or(|(k, _)| *k != key) {
            self.ordered = Some((key, Arc::new(self.order())));
        }
        self.ordered.as_ref().map(|(_, list)| list.clone()).unwrap_or_default()
    }

    fn order(&self) -> Vec<Node> {
        let Some(open) = &self.open else { return Vec::new() };
        let words = self.search.trim();
        let mut list: Vec<Node> = if words.is_empty() { open.tree.at(&self.folder).to_vec() } else { open.tree.find(words).into_iter().cloned().collect() };
        let (column, down) = self.sort.unwrap_or((Column::Name, false));
        let crc = |n: &Node| n.entry.and_then(|e| open.listing.entries[e].crc).unwrap_or(0);
        list.sort_by(|a, b| {
            let by_name = || crate::media::library::natural(&a.name, &b.name).then_with(|| a.path.cmp(&b.path));
            let order = match column {
                Column::Name => by_name(),
                Column::Size => a.size.cmp(&b.size).then_with(by_name),
                Column::Packed => a.packed.cmp(&b.packed).then_with(by_name),
                Column::Kind => kind_of(a).name().cmp(kind_of(b).name()).then_with(by_name),
                Column::Changed => a.time.cmp(&b.time).then_with(by_name),
                Column::Crc => crc(a).cmp(&crc(b)).then_with(by_name),
            };
            // Folders come first, whatever the order.
            b.dir.cmp(&a.dir).then(if down { order.reverse() } else { order })
        });
        list
    }

    fn list(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui::c();
        ui.painter().rect(rect, fluent::ROUND, p.card, Stroke::new(1.0, fluent::edge(0.0)), StrokeKind::Inside);
        let shown = self.shown();
        if shown.is_empty() {
            let text = if self.search.trim().is_empty() { "This folder is empty." } else { "Nothing in the archive has this name." };
            return ui::centered(ui, rect.center(), text, 14.0, false, p.muted);
        }
        let columns = columns(rect.width());
        self.heading(ui, Rect::from_min_size(rect.min, vec2(rect.width(), HEAD)), &columns);
        let inside = Rect::from_min_max(rect.min + vec2(4.0, HEAD), rect.max - vec2(4.0, 4.0));
        let searching = !self.search.trim().is_empty();
        within(ui, inside, ui::column(), |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let mut area = ScrollArea::vertical().id_salt(("archive", &self.folder)).auto_shrink(false);
            // The keys move the mark out of sight otherwise.
            if let Some(at) = self.held.scroll_to.take() {
                let top = at as f32 * ROW;
                area = area.vertical_scroll_offset((top - inside.height() / 2.0).max(0.0));
            }
            area.show_rows(ui, ROW, shown.len(), |ui, range| {
                for n in range {
                    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click_and_drag());
                    self.row(ui, rect, &response, &shown, n, &columns, searching);
                }
            });
        });
    }

    fn heading(&mut self, ui: &mut Ui, rect: Rect, columns: &[(Column, f32, f32)]) {
        let p = ui::c();
        ui.painter().hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, p.line));
        let now = self.sort.unwrap_or((Column::Name, false));
        for &(column, start, width) in columns {
            let cell = ui::part(rect, start, width);
            let response = ui.interact(cell, ui.scope_id().with(("sort", column.name())), Sense::click());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr(column.name())));
            if response.hovered() {
                ui.painter().rect_filled(cell.shrink2(vec2(0.0, 4.0)).expand2(vec2(6.0, 0.0)), 4.0, p.subtle);
            }
            let on = now.0 == column;
            let room = ui::part(cell, 0.0, (width - if on { ui::SORT_MARK } else { 0.0 }).max(0.0));
            let at = line(ui, room.with_min_y(rect.top() + 8.0), &Words::ours(column.name()), 12.5, on, if on { p.ink } else { p.muted });
            if on {
                let x = if i18n::farsi() { at.left() - 13.0 } else { at.right() + 13.0 };
                ui::sort_mark(ui.painter(), pos2(x, at.center().y), 12.5, now.1);
            }
            if response.has_focus() {
                ui::focus_ring(ui, cell.shrink2(vec2(0.0, 4.0)));
            }
            if response.clicked() {
                self.sort = Some((column, on && !now.1));
            }
        }
        let others: Vec<_> = columns[1..].iter().map(|c| (c.0.name(), c.2)).collect();
        TABLE.handles(ui, rect, columns[1].1, &others);
    }

    #[allow(clippy::too_many_arguments)]
    fn row(&mut self, ui: &mut Ui, rect: Rect, response: &Response, shown: &[Node], n: usize, columns: &[(Column, f32, f32)], searching: bool) {
        let p = ui::c();
        let node = &shown[n];
        let Some(open) = &self.open else { return };
        let entry = node.entry.map(|e| &open.listing.entries[e]);
        let on = self.chosen.contains(&node.path);
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, on, &node.name));
        let body = rect.shrink2(vec2(0.0, 1.0));
        ui.painter().rect_filled(body, 5.0, if on { ui::mix(p.card, p.accent_soft, 0.75) } else if response.hovered() { p.card_hover } else { p.card });
        if on {
            ui.painter().rect_stroke(body, 5.0, Stroke::new(1.0, ui::mix(p.card_line, p.accent, 0.5)), StrokeKind::Inside);
        }
        for &(column, start, width) in columns {
            // The heading is 4 points wider at each side.
            let cell = ui::part(body, start - 4.0, width);
            let text = cell.with_min_y(rect.top() + 10.0);
            match column {
                Column::Name => {
                    let glyph = if node.dir { '\u{E8B7}' } else { kind_of(node).glyph() };
                    ui::glyph(ui, ui::part(cell, 4.0, 20.0).center(), glyph, 16.0, if node.dir { p.warn } else { p.accent });
                    let mut end = 8.0;
                    if node.locked {
                        ui::glyph(ui, ui::part(cell, cell.width() - 26.0, 16.0).center(), '\u{E72E}', 12.0, p.muted);
                        end += 24.0;
                    }
                    let mut words = ui::part(text, 34.0, text.width() - 34.0 - end);
                    if searching && let Some((folder, _)) = node.path.rsplit_once('\\') {
                        let room = words.width();
                        let at = line_far(ui, ui::part(words, room * 0.55, room * 0.45).translate(vec2(0.0, 1.0)), &Words::Name(i18n::whole(folder)), 12.0, false, p.muted);
                        words = ui::part(words, 0.0, room - at.width() - 12.0);
                    }
                    line(ui, words.with_min_y(rect.top() + 9.0), &Words::Name(i18n::whole(&node.name)), 14.0, false, p.ink);
                }
                Column::Size => drop(line(ui, text, &Words::Ours(size_text(node.size)), 13.0, false, p.ink)),
                Column::Packed if node.packed > 0 => drop(line(ui, text, &Words::Ours(size_text(node.packed)), 13.0, false, p.muted)),
                Column::Kind => drop(line(ui, text, &Words::ours(if node.dir { "Folder" } else { kind_of(node).name() }), 13.0, false, p.muted)),
                Column::Changed => {
                    if let Some(time) = node.time {
                        line(ui, text, &Words::Name(i18n::numerals(&time_text(time))), 13.0, false, p.muted);
                    }
                }
                Column::Crc => {
                    if let Some(crc) = entry.and_then(|e| e.crc) {
                        line(ui, text, &Words::Name(format!("{crc:08X}")), 12.5, false, p.muted);
                    }
                }
                Column::Packed => {}
            }
        }
        if response.has_focus() {
            ui::focus_ring(ui, body.shrink(1.0));
        }
        let add = ui.input(|i| i.modifiers);
        if response.clicked() || response.secondary_clicked() && !on {
            self.choose(shown, n, add);
        }
        if response.double_clicked() {
            self.enter(ui.ctx(), node);
        }
        if response.drag_started() {
            if !self.chosen.contains(&node.path) {
                self.choose(shown, n, Modifiers::NONE);
            }
            self.fetch(ui.ctx(), Then::Drag);
        }
        egui::Popup::context_menu(response).show(|ui| {
            ui.set_width(280.0);
            ui.spacing_mut().item_spacing.y = 2.0;
            self.menu(ui, node);
        });
    }

    fn choose(&mut self, shown: &[Node], n: usize, add: Modifiers) {
        let path = shown[n].path.clone();
        let from = self.last.as_ref().and_then(|l| shown.iter().position(|s| s.path == *l));
        match from {
            Some(from) if add.shift => {
                if !add.command {
                    self.chosen.clear();
                }
                self.chosen.extend(shown[from.min(n)..=from.max(n)].iter().map(|s| s.path.clone()));
            }
            _ if add.command => {
                if !self.chosen.remove(&path) {
                    self.chosen.insert(path.clone());
                }
                self.last = Some(path);
            }
            _ => {
                self.chosen = BTreeSet::from([path.clone()]);
                self.last = Some(path);
            }
        }
    }

    /// Unpacks what is chosen to a place of ours, and then does something with it.
    fn fetch(&mut self, ctx: &egui::Context, then: Then) {
        let (mut base, picked, mut items) = (self.base(), self.picked(), self.items().unwrap_or_default());
        let Some(open) = &self.open else { return };
        // A program or a web page needs what lies beside it.
        if then == Then::Open && picked.iter().any(|n| look::needs_others(&n.name)) && open.listing.bytes() < 1 << 30 {
            (base, items) = (String::new(), open.listing.entries.iter().map(|e| e.index).collect());
        }
        if !items.is_empty() {
            self.held.fetch(ctx, &open.path, items, &base, &picked, open.password.clone(), then);
        }
    }

    /// What a double click does.
    fn enter(&mut self, ctx: &egui::Context, node: &Node) {
        if node.dir {
            return self.go_into(node.path.clone());
        }
        self.chosen = BTreeSet::from([node.path.clone()]);
        self.last = Some(node.path.clone());
        if look::is_program(&node.name) {
            self.sheet = Some(Sheet::Start(node.name.clone()));
            return;
        }
        self.fetch(ctx, Then::Open);
    }

    fn menu(&mut self, ui: &mut Ui, node: &Node) {
        let ctx = ui.ctx().clone();
        let item = |ui: &mut Ui, symbol, text: &str| {
            let clicked = fluent::item(ui, Some(symbol), &Words::ours(text));
            if clicked {
                ui.close();
            }
            clicked
        };
        let one = self.chosen.len() == 1;
        if one && item(ui, if node.dir { '\u{E8B7}' } else { '\u{E8E5}' }, "Open") {
            self.enter(&ctx, node);
        }
        if one && !node.dir && item(ui, '\u{E8FF}', "Preview") {
            self.held.side = true;
        }
        if one && !node.dir && is_archive(&node.name) && item(ui, '\u{E7B8}', "Look inside it here") {
            self.fetch(&ctx, Then::Inside);
        }
        if item(ui, '\u{E8DE}', "Unpack to a folder") {
            self.ask_unpack();
        }
        if item(ui, '\u{E896}', "Unpack beside the archive") {
            self.unpack_here(false);
        }
        if self.open.as_ref().is_some_and(Opened::changes) {
            if one && item(ui, '\u{E8AC}', "Rename") {
                self.sheet = Some(Sheet::Rename(node.clone(), node.name.clone()));
            }
            if item(ui, '\u{E74D}', "Delete from the archive") {
                self.ask_delete();
            }
        }
        if item(ui, '\u{E8EF}', "Checksums")
            && let Some(open) = &self.open
        {
            desk().add(Task::SumsInside { archive: open.path.clone(), items: self.items(), keys: open.keys() }, After::default());
            self.tab = Tab::Tasks;
        }
        if one && item(ui, '\u{E8C8}', "Copy the name") {
            win::copy_text(&node.name);
        }
    }

    // --- Beside and below the list ---

    fn preview(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui::c();
        ui.painter().rect(rect, fluent::ROUND, p.card, Stroke::new(1.0, fluent::edge(0.0)), StrokeKind::Inside);
        let picked = self.picked();
        let [node] = &picked[..] else {
            let text = if picked.is_empty() { "Choose a file to see it here." } else { "Several are chosen." };
            return ui::centered(ui, rect.center(), text, 13.0, false, p.muted);
        };
        let Some(open) = &self.open else { return };
        let entry = node.entry.map(|e| open.listing.entries[e].clone());
        let can_show = !node.dir && (!node.locked || open.password.is_some());
        let inner = rect.shrink(16.0);
        // From below: what is known of it. Above that, the file itself.
        let mut facts: Vec<(&str, String)> = vec![("Size", size_text(node.size))];
        if node.packed > 0 && node.size > 0 {
            facts.push(("Packed size", format!("{} ({}%)", size_text(node.packed), node.packed * 100 / node.size)));
        }
        if node.dir {
            facts.push(("Files", node.files.to_string()));
        }
        facts.extend(node.time.map(|t| ("Date changed", i18n::numerals(&time_text(t)))));
        if let Some(entry) = &entry {
            facts.extend(entry.crc.map(|c| ("CRC-32", format!("{c:08X}"))));
            if !entry.method.is_empty() {
                facts.push(("Method", entry.method.clone()));
            }
        }
        let below = Rect::from_min_max(pos2(inner.left(), inner.bottom() - 24.0 * facts.len() as f32), inner.max);
        for (i, (name, value)) in facts.iter().enumerate() {
            let row = Rect::from_min_size(below.min + vec2(0.0, 24.0 * i as f32), vec2(below.width(), 22.0));
            line(ui, ui::part(row, 0.0, 84.0), &Words::ours(*name), 12.5, false, p.muted);
            line(ui, ui::part(row, 86.0, row.width() - 86.0), &Words::Ours(value.clone()), 12.5, false, p.ink);
        }
        line(ui, inner, &Words::Name(i18n::whole(&node.name)), 15.0, true, p.ink);
        let stage = Rect::from_min_max(pos2(inner.left(), inner.top() + 30.0), pos2(inner.right(), below.top() - 14.0));
        if !can_show {
            ui::glyph(ui, stage.center() - vec2(0.0, 16.0), if node.dir { '\u{E8B7}' } else { '\u{E72E}' }, 40.0, p.muted);
            if !node.dir {
                ui::centered(ui, stage.center() + vec2(0.0, 24.0), "It has a password. Open it to see it.", 12.5, false, p.muted);
            }
            return;
        }
        let (path, base, password) = (open.path.clone(), node.raw.rsplit_once(['\\', '/']).map(|(f, _)| f.to_owned()).unwrap_or_default(), open.password.clone());
        self.held.preview(ui, stage, node, kind_of(node), entry.map_or(0, |e| e.index), &path, &base, password);
    }

    fn foot(&self, ui: &mut Ui, rect: Rect) {
        let p = ui::c();
        let Some(open) = &self.open else { return };
        within(ui, rect, near_row(), |ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            let picked = self.picked();
            if picked.is_empty() {
                ui::text(ui, &format!("{} files", open.listing.files()), 12.5, false, p.muted);
                ui::text(ui, &format!("{} unpacked", size_text(open.listing.bytes())), 12.5, false, p.muted);
                ui::text(ui, &format!("{} as an archive", size_text(open.listing.size)), 12.5, false, p.muted);
            } else {
                let size: u64 = picked.iter().map(|n| n.size).sum();
                ui::text(ui, &format!("{} chosen, {}", picked.len(), size_text(size)), 12.5, false, p.ink);
            }
            ui.with_layout(ui::from_far(), |ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                ui::as_is(ui, &format_name(&open.listing), 12.5, false, p.muted);
                let mark = |ui: &mut Ui, symbol, hint: &str| {
                    let (cell, response) = ui.allocate_exact_size(vec2(16.0, 24.0), Sense::hover());
                    ui::glyph(ui, cell.center(), symbol, 13.0, p.muted);
                    ui::tip(response, hint);
                };
                if open.listing.entries.iter().any(|e| e.locked) || open.listing.hidden {
                    mark(ui, '\u{E72E}', if open.listing.hidden { "It has a password, and the names are hidden, too" } else { "It has a password" });
                }
                if open.listing.from_web {
                    mark(ui, '\u{E774}', "It came from the internet. What you unpack is marked so, too.");
                }
                if !open.listing.comment.is_empty() {
                    mark(ui, '\u{E90A}', "It has a comment. See About this archive.");
                }
                if open.listing.parts.len() > 1 {
                    ui::text(ui, &format!("{} parts", open.listing.parts.len()), 12.5, false, p.muted);
                }
            });
        });
    }

    // --- Keys ---

    fn keys(&mut self, ctx: &egui::Context) {
        let pressed = |key, modifiers| ctx.input_mut(|i| i.consume_key(modifiers, key));
        if pressed(Key::O, Modifiers::COMMAND) {
            self.choose_to_open(ctx);
        }
        if pressed(Key::N, Modifiers::COMMAND) {
            self.choose_to_pack(false);
        }
        if self.open.is_none() {
            return;
        }
        if pressed(Key::F, Modifiers::COMMAND) {
            self.find = true;
        }
        if pressed(Key::E, Modifiers::COMMAND) {
            self.ask_unpack();
        }
        if ctx.egui_wants_keyboard_input() || egui::Popup::is_any_open(ctx) {
            return;
        }
        let shown = self.shown();
        if pressed(Key::A, Modifiers::COMMAND) {
            self.chosen = shown.iter().map(|n| n.path.clone()).collect();
        }
        if pressed(Key::Backspace, Modifiers::NONE) || pressed(Key::ArrowUp, Modifiers::ALT) {
            return self.go_up();
        }
        if pressed(Key::ArrowLeft, Modifiers::ALT)
            && let Some(before) = self.past.pop()
        {
            self.go_into(before);
            self.past.pop();
            return;
        }
        let at = self.last.as_ref().and_then(|l| shown.iter().position(|n| n.path == *l));
        for (key, step) in [(Key::ArrowDown, 1), (Key::ArrowUp, -1), (Key::PageDown, 12), (Key::PageUp, -12), (Key::Home, isize::MIN / 2), (Key::End, isize::MAX / 2)] {
            for modifiers in [Modifiers::SHIFT, Modifiers::NONE] {
                if !shown.is_empty() && pressed(key, modifiers) {
                    let to = at.map_or(0, |n| (n as isize).saturating_add(step).clamp(0, shown.len() as isize - 1) as usize);
                    self.choose(&shown, to, modifiers);
                    if modifiers.shift {
                        self.last = Some(shown[to].path.clone());
                    }
                    self.held.scroll_to = Some(to);
                }
            }
        }
        // A letter jumps to the next name that begins with it.
        let typed = ctx.input(|i| i.events.iter().find_map(|e| if let egui::Event::Text(t) = e { t.chars().next().filter(|c| c.is_alphanumeric()) } else { None }));
        if let Some(letter) = typed.filter(|_| !shown.is_empty()) {
            let from = at.map_or(0, |n| n + 1);
            let letter = letter.to_lowercase().to_string();
            let next = (0..shown.len()).map(|i| (from + i) % shown.len()).find(|&i| shown[i].name.to_lowercase().starts_with(&letter));
            if let Some(next) = next {
                self.choose(&shown, next, Modifiers::NONE);
                self.held.scroll_to = Some(next);
            }
        }
        if ctx.memory(|m| m.focused().is_some()) {
            return;
        }
        let picked = self.picked();
        if picked.is_empty() {
            return;
        }
        if pressed(Key::Delete, Modifiers::NONE) {
            self.ask_delete();
        } else if pressed(Key::Enter, Modifiers::NONE) {
            self.enter(ctx, &picked[0]);
        } else if pressed(Key::Space, Modifiers::NONE) {
            self.held.side = !self.held.side;
        } else if let [one] = &picked[..]
            && pressed(Key::F2, Modifiers::NONE)
            && self.open.as_ref().is_some_and(Opened::changes)
        {
            self.sheet = Some(Sheet::Rename(one.clone(), one.name.clone()));
        }
    }

    // --- For pictures ---

    /// For the picture tour, one step at a time. `TOOLBOX_MEDIA` is an archive.
    pub fn tour_step(&mut self, ctx: &egui::Context) {
        self.toured += 1;
        let archive = std::env::var_os("TOOLBOX_MEDIA").map(PathBuf::from);
        match (self.toured, archive) {
            (1, Some(path)) => self.open(ctx, &path),
            (2, _) => {
                let first = self.shown().iter().filter(|n| !n.dir).max_by_key(|n| (kind_of(n) == Look::Picture, std::cmp::Reverse(n.size))).map(|n| n.path.clone());
                self.chosen = first.clone().into_iter().collect();
                (self.last, self.held.side) = (first, true);
            }
            (3, _) => self.ask_unpack(),
            (4, Some(path)) => self.sheet = Some(Sheet::Make(Box::new(Making::for_tour(path)))),
            (5, _) => {
                if let Some(Sheet::Make(making)) = &mut self.sheet {
                    making.more();
                }
            }
            (6, _) => {
                self.sheet = None;
                let picked = self.picked();
                self.sheet = (!picked.is_empty()).then_some(Sheet::Delete(picked));
            }
            (7, _) => {
                self.sheet = Some(Sheet::About);
            }
            (8, _) => {
                self.sheet = None;
                desk().show_made_up(tasks::made_up());
                self.tab = Tab::Tasks;
            }
            (9, _) => {
                self.tab = Tab::Archive;
                self.settings = Some(SettingsPage::new());
            }
            _ => {
                self.settings = None;
                self.close();
            }
        }
    }
}

// --- Small things ---

/// An entry of the sidebar.
fn entry(ui: &mut Ui, symbol: char, name: &Words, on: bool, count: &str, alert: bool) -> bool {
    let p = ui::c();
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
    let said = match name {
        Words::Ours(t) => tr(t),
        Words::Name(t) => t.clone(),
    };
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, &said));
    if on || response.hovered() {
        ui.painter().rect_filled(rect, 5.0, if on { p.chosen } else { p.subtle });
    }
    if on {
        ui.painter().rect_filled(Rect::from_center_size(ui::part(rect, 0.0, 3.0).center(), vec2(3.0, 16.0)), 1.5, p.accent);
    }
    ui::glyph(ui, ui::part(rect, 12.0, 18.0).center(), symbol, 15.0, if alert { p.fail } else { p.ink });
    let end = if count.is_empty() { 6.0 } else { 38.0 };
    line(ui, ui::part(rect, 40.0, rect.width() - 40.0 - end).with_min_y(rect.top() + 8.0), name, 14.0, false, p.ink);
    if !count.is_empty() {
        line_far(ui, ui::part(rect, rect.width() - 44.0, 34.0).with_min_y(rect.top() + 9.0), &Words::Ours(count.into()), 12.5, false, p.muted);
    }
    if response.has_focus() {
        ui::focus_ring(ui, rect);
    }
    response.clicked()
}

fn kind_of(node: &Node) -> Look {
    Look::of(&node.name)
}

/// From the time of Windows, as "2026-12-23 14:05".
fn time_text(ticks: u64) -> String {
    win::local_time((ticks / 10_000_000).saturating_sub(11_644_473_600))
}

/// "tar in gzip" is said as people know it: TAR.GZ.
fn format_name(listing: &Listing) -> String {
    let short = |f: &str| match f {
        "gzip" => "GZ".to_owned(),
        "bzip2" => "BZ2".into(),
        "zstd" => "ZST".into(),
        "Rar" => "RAR 4".into(),
        "Rar5" => "RAR 5".into(),
        "7z" => "7z".into(),
        "Ar" => "DEB".into(),
        "brotli" => "BR".into(),
        f => f.to_uppercase(),
    };
    listing.formats.iter().rev().map(|f| short(f)).collect::<Vec<_>>().join(".")
}

fn choose_archives(title: &str, many: bool) -> Vec<PathBuf> {
    let all = ENDINGS.iter().map(|e| format!("*.{e}")).chain(["*.001".into(), "*.exe".into()]).collect::<Vec<_>>().join(";");
    win::open_files(title, &[("Archives", all), ("All files", "*.*".into())], many).into_iter().map(Into::into).collect()
}

/// Answers for the questions of the work go to who asked.
fn answer(archives: &mut Archives, from: From, answer: Answer) {
    match from {
        From::Desk(id) => desk().answer(id, answer),
        From::Opening => {
            if let Some(opening) = &archives.opening {
                opening.run.answer(answer);
            }
        }
        From::Held => archives.held.answer(answer),
    }
}

/// Saves the passwords that have opened something in the queue.
fn save_passwords(to_save: &mut Vec<(From, String)>) {
    if to_save.is_empty() {
        return;
    }
    for row in desk().rows().iter().filter(|r| r.state.is_over()) {
        if let Some(at) = to_save.iter().position(|(f, _)| *f == From::Desk(row.id)) {
            let (_, password) = to_save.remove(at);
            if matches!(row.state, State::Done | State::Warned) {
                kept().save_password(&row.name, &password);
                desk().password_is_saved(row.id);
            }
        }
    }
}

/// The first question that waits for the user.
fn waiting(archives: &Archives) -> Option<(From, String, Question)> {
    if let Some(question) = archives.opening.as_ref().and_then(|o| o.run.live().question) {
        return Some((From::Opening, archives.opening.as_ref()?.path.file_name()?.to_string_lossy().into_owned(), question));
    }
    if let Some(question) = archives.held.question() {
        return Some((From::Held, archives.open.as_ref()?.name(), question));
    }
    desk().rows().into_iter().find_map(|r| Some((From::Desk(r.id), r.name.clone(), r.question?)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archives_are_known_by_name() {
        for yes in ["a.zip", "A.RAR", "a.tar.gz", "a.7z.001", "a.r00", "a.z01", "a.part2.rar", "comic.cbr", "disc.iso"] {
            assert!(is_archive(yes), "{yes}");
        }
        for no in ["a.txt", "a.mkv", "a.r", "a", "a.exe", "a.docx", "zip", "a.12"] {
            assert!(!is_archive(no), "{no}");
        }
    }

    #[test]
    fn names_of_formats() {
        let name = |f: &[&str]| format_name(&Listing { formats: f.iter().map(|f| (*f).to_owned()).collect(), ..Listing::default() });
        assert_eq!((name(&["gzip", "tar"]).as_str(), name(&["Rar5"]).as_str(), name(&["zip"]).as_str()), ("TAR.GZ", "RAR 5", "ZIP"));
    }
}
