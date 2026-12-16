//! The windows over the page: how to unpack, how to pack, and the questions.

use super::tree::Node;
use super::{Archives, format_name, waiting};
use crate::archives::make::{self, Changes, Convert, Kind, Making as Options, Method};
use crate::archives::queue::{After, desk};
use crate::archives::settings::{Preset, built_in, kept};
use crate::archives::worker::Task;
use crate::archives::{Answer, Keys, Question, Same, Trouble, rar, unpack};
use crate::files::size_text;
use crate::fluent::{self, Words, line};
use crate::i18n::{self, tr};
use crate::model::Status;
use crate::{ui, win};
use eframe::egui::{self, Align2, DragValue, Key, Margin, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, Ui, vec2};
use std::path::{Path, PathBuf};

/// Who asks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum From {
    /// Work of the list, with its number.
    Desk(u64),
    Opening,
    Held,
}

/// A question of the work, with what the user has said so far.
pub struct Asking {
    from: From,
    question: Question,
    text: String,
    shown: bool,
    pub save: bool,
    all: bool,
    fresh: bool,
}

pub enum Sheet {
    /// Files were dropped on an open archive.
    Dropped(Vec<PathBuf>),
    Unpack(Box<Unpacking>),
    Make(Box<Making>),
    NewFolder(String),
    Rename(Node, String),
    Delete(Vec<Node>),
    /// A program in the archive is to be opened.
    Start(String),
    /// These are in the archive already.
    Replace(Vec<String>, Changes),
    About,
    Said(Trouble),
    /// The window is to close while something is worked on.
    Leaving,
}

const WIDE: f32 = 620.0;

// --- Small parts ---

/// A name at the reading side, and what belongs to it behind.
fn field<R>(ui: &mut Ui, name: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    const NAMES: f32 = 128.0;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
    line(ui, ui::part(rect, 0.0, NAMES - 8.0).with_min_y(rect.top() + 9.0), &Words::ours(name), 14.0, false, ui::c().ink);
    fluent::within(ui, ui::part(rect, NAMES, rect.width() - NAMES), ui::from_near(), |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        add(ui)
    })
}

fn entry(ui: &mut Ui, text: &mut String, name: &str, width: f32, secret: bool) -> egui::Response {
    let field = TextEdit::singleline(text).password(secret).align(Align2([ui::near(), egui::Align::Center])).margin(Margin::symmetric(8, 7)).desired_width(width - 16.0);
    let response = ui.add(field);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, tr(name)));
    response
}

/// A field for a password with a button that shows it.
fn password(ui: &mut Ui, text: &mut String, shown: &mut bool, width: f32) -> egui::Response {
    let response = entry(ui, text, "Password", width - 44.0, !*shown);
    if fluent::icon_button(ui, if *shown { '\u{ED1A}' } else { '\u{F78D}' }, if *shown { "Hide the password" } else { "Show the password" }, false).clicked() {
        *shown = !*shown;
    }
    response
}

/// A button that shows what is chosen and opens the list of all.
pub fn pick(ui: &mut Ui, name: &str, options: &[Words], at: &mut usize, width: f32) -> bool {
    let p = ui::c();
    let now = options.get(*at).cloned().unwrap_or(Words::ours(""));
    let (rect, response) = ui.allocate_exact_size(vec2(width, 32.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, tr(name)));
    let fill = if response.hovered() { ui::mix(p.control, p.ink, 0.04) } else { p.control };
    ui.painter().rect(rect, 5.0, fill, Stroke::new(1.0, p.control_line), StrokeKind::Inside);
    line(ui, ui::part(rect, 12.0, width - 42.0).with_min_y(rect.top() + 7.0), &now, 14.0, false, p.ink);
    ui::glyph(ui, ui::part(rect, rect.width() - 26.0, 14.0).center(), '\u{E70D}', 11.0, p.muted);
    if response.has_focus() {
        ui::focus_ring(ui, rect);
    }
    let mut changed = false;
    egui::Popup::menu(&response).show(|ui| {
        ui.set_width(width.max(200.0));
        ui.spacing_mut().item_spacing.y = 2.0;
        ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            for (i, option) in options.iter().enumerate() {
                if fluent::item(ui, Some(if i == *at { '\u{E73E}' } else { ' ' }), option) {
                    changed = i != *at;
                    *at = i;
                    ui.close();
                }
            }
        });
    });
    changed
}

/// A folder with a button to choose another one.
fn folder(ui: &mut Ui, title: &str, now: &mut PathBuf) {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width - 112.0, 32.0), Sense::hover());
    let p = ui::c();
    ui.painter().rect(rect, 5.0, p.ground, Stroke::new(1.0, p.card_line), StrokeKind::Inside);
    let text = i18n::whole(&now.to_string_lossy());
    line(ui, rect.shrink2(vec2(10.0, 0.0)).with_min_y(rect.top() + 7.0), &Words::Name(text.clone()), 13.5, false, p.ink);
    response.on_hover_ui(|ui| {
        ui.set_max_width(460.0);
        ui::as_is(ui, &text, 13.0, false, ui::c().ink);
    });
    if ui::secondary(ui, "Change").clicked()
        && let Some(new) = win::pick_folder(title)
    {
        *now = new.into();
    }
}

const SAME: [(Same, &str); 4] = [(Same::Ask, "Ask me"), (Same::Replace, "Replace"), (Same::Skip, "Skip"), (Same::Both, "Keep both")];

pub fn pick_same(ui: &mut Ui, same: &mut Same, width: f32) -> bool {
    let mut at = SAME.iter().position(|(s, _)| s == same).unwrap_or(0);
    let changed = pick(ui, "Existing files", &SAME.map(|(_, n)| Words::ours(n)), &mut at, width);
    *same = SAME[at].0;
    changed
}

/// The two buttons at the end. `Some(true)` for the first one.
fn buttons(ui: &mut Ui, first: &str, on: bool) -> Option<bool> {
    let mut answer = None;
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        ui.add_enabled_ui(on, |ui| {
            if ui::primary(ui, first).clicked() {
                answer = Some(true);
            }
        });
        if ui::secondary(ui, "Cancel").clicked() {
            answer = Some(false);
        }
    });
    if on && ui.input(|i| i.key_pressed(Key::Enter)) && ui.memory(|m| m.focused().is_none()) {
        answer = Some(true);
    }
    answer
}

pub fn title(ui: &mut Ui, text: &str, note: &str) {
    ui::text(ui, text, 20.0, true, ui::c().ink);
    if !note.is_empty() {
        ui::as_is(ui, note, 13.0, false, ui::c().muted);
    }
    ui.add_space(8.0);
}

/// The names of the first ones, and how many more.
fn names(all: &[PathBuf]) -> String {
    let name = |p: &PathBuf| i18n::whole(&p.file_name().unwrap_or(p.as_os_str()).to_string_lossy());
    match all {
        [one] => name(one),
        [first, ..] => format!("{} {}", name(first), tr(&format!("and {} more", all.len() - 1))),
        [] => String::new(),
    }
}

// --- Unpacking ---

pub struct Unpacking {
    archives: Vec<PathBuf>,
    /// The numbers of the files in the archive, or all.
    items: Option<Vec<u32>>,
    base: String,
    password: Option<String>,
    to: PathBuf,
    own_folder: bool,
    same: Same,
    show: bool,
    recycle: bool,
    keep_damaged: bool,
}

impl Unpacking {
    pub fn new(archives: Vec<PathBuf>, items: Option<Vec<u32>>, base: String, password: Option<String>) -> Self {
        let s = kept().settings();
        let to = archives.first().and_then(|a| a.parent()).map(Path::to_owned).unwrap_or_default();
        Self { own_folder: items.is_none(), archives, items, base, password, to, same: s.same, show: s.show_after, recycle: false, keep_damaged: false }
    }

    pub fn show(&mut self, ui: &mut Ui) -> Option<bool> {
        title(ui, if self.items.is_some() { "Unpack what is chosen" } else if self.archives.len() > 1 { "Unpack several archives" } else { "Unpack" }, &names(&self.archives));
        field(ui, "To", |ui| folder(ui, "Unpack to a folder", &mut self.to));
        field(ui, "Existing files", |ui| {
            pick_same(ui, &mut self.same, 200.0);
        });
        ui.add_space(4.0);
        ui::tick(ui, &mut self.own_folder, if self.archives.len() > 1 { "Each into a folder of its own" } else { "Into a folder of its own" });
        ui::tick(ui, &mut self.show, "Show the folder afterwards");
        ui::tick(ui, &mut self.keep_damaged, "Keep damaged files, for what can still be used of them");
        if self.items.is_none() {
            ui::tick(ui, &mut self.recycle, "Then move the archive to the Recycle Bin, if everything came out whole");
        }
        buttons(ui, "Unpack", !self.to.as_os_str().is_empty())
    }

    pub fn start(self) {
        let one = self.archives.len() == 1;
        for archive in self.archives {
            let keys = Keys { given: self.password.clone(), saved: Vec::new() };
            let order = unpack::Order { archive, to: self.to.clone(), items: self.items.clone(), base: self.base.clone(), own_folder: self.own_folder, same: self.same, keep_damaged: self.keep_damaged, keys };
            desk().add(Task::Unpack(order), After { show: self.show && one, recycle: self.recycle, by_itself: false });
        }
        if self.show && !one {
            let _ = crate::explorer::reveal(&self.to.to_string_lossy());
        }
    }
}

// --- Packing ---

pub struct Making {
    sources: Vec<PathBuf>,
    /// The sources are archives that get another format.
    convert: bool,
    given: Option<String>,
    options: Options,
    name: String,
    to: PathBuf,
    password: String,
    shown: bool,
    save: bool,
    more: bool,
    delete: bool,
    test: bool,
    preset: usize,
    /// The name of a new preset.
    naming: Option<String>,
    /// Which of the sizes for parts, the last being the user's own.
    part: usize,
    own_part: u64,
}

const LEVELS: [(u8, &str); 5] = [(0, "Only store"), (1, "Fast"), (5, "Balanced"), (7, "Strong"), (9, "Smallest")];
const PARTS: [u64; 6] = [10 << 20, 25 << 20, 100 << 20, 700 << 20, 2 << 30, (4 << 30) - 1];
const DICTIONARIES: [u32; 11] = [1, 4, 8, 16, 32, 64, 128, 256, 512, 1024, 1536];

impl Making {
    pub fn new(sources: Vec<PathBuf>) -> Self {
        let options = Options { password: None, comment: String::new(), split: None, sfx: false, ..kept().settings().last.clone() };
        Self::with(sources, options, false, None)
    }

    pub fn convert(archives: Vec<PathBuf>, given: Option<String>) -> Self {
        Self::with(archives, Options::default(), true, given)
    }

    pub fn for_tour(path: PathBuf) -> Self {
        let mut making = Self::with(vec![path.clone(), path], Options { kind: Kind::SevenZip, ..Options::default() }, false, None);
        making.name = "Holiday photos".into();
        making
    }

    /// Without a question, as a good archive of this kind.
    pub fn at_once(mut self, kind: Kind) {
        self.options = Options { kind, ..Options::default() }.mended();
        self.start();
    }

    pub fn more(&mut self) {
        self.more = true;
        self.password = "blue river 27".into();
    }

    fn with(sources: Vec<PathBuf>, options: Options, convert: bool, given: Option<String>) -> Self {
        let first = sources.first().cloned().unwrap_or_default();
        let above = first.parent().map(Path::to_owned).unwrap_or_default();
        // One thing gives its name, several that of their folder.
        let name = match () {
            _ if convert => unpack::own_name(&first),
            _ if sources.len() == 1 && first.is_file() => first.file_stem().unwrap_or_default().to_string_lossy().into_owned(),
            _ if sources.len() == 1 => first.file_name().unwrap_or_default().to_string_lossy().into_owned(),
            _ => above.file_name().unwrap_or_default().to_string_lossy().into_owned(),
        };
        let name = if name.is_empty() { tr("Archive") } else { name };
        let mut making = Self { sources, convert, given, options, name, to: above, password: String::new(), shown: false, save: false, more: false, delete: false, test: false, preset: 0, naming: None, part: 0, own_part: 50 };
        making.see_preset();
        making
    }

    fn presets() -> Vec<(Preset, bool)> {
        built_in().into_iter().map(|p| (p, true)).chain(kept().settings().presets.iter().cloned().map(|p| (p, false))).collect()
    }

    /// Finds the preset that is as the options are now. The first place is for none.
    fn see_preset(&mut self) {
        let plain = Options { password: None, comment: String::new(), ..self.options.clone() };
        let same = |p: &Options| Options { password: None, comment: String::new(), ..p.clone() } == Options { hide_names: p.hide_names, ..plain.clone() };
        self.preset = Self::presets().iter().position(|(p, _)| same(&p.making)).map_or(0, |i| i + 1);
        self.part = self.options.split.map_or(0, |s| PARTS.iter().position(|p| *p == s).map_or(PARTS.len() + 1, |i| i + 1));
    }

    /// The kinds that can be made here. RAR only with the user's own WinRAR.
    fn kinds() -> Vec<Kind> {
        Kind::ALL.into_iter().filter(|k| *k != Kind::Rar || rar::program().is_some()).collect()
    }

    fn ending(&self) -> &'static str {
        if self.options.sfx {
            return "exe";
        }
        let several = self.convert || self.sources.len() > 1 || self.sources.iter().any(|s| s.is_dir());
        self.options.kind.ending(several)
    }

    /// `most` is the height that the choices may take.
    pub fn show(&mut self, ui: &mut Ui, most: f32) -> Option<bool> {
        let p = ui::c();
        title(ui, if self.convert { "Change to another format" } else { "Pack files" }, &names(&self.sources));
        ScrollArea::vertical().max_height(most).auto_shrink([false, true]).show(ui, |ui| {
            ui.set_width(ui.available_width() - 12.0);
            ui.spacing_mut().item_spacing.y = 6.0;
            self.main(ui);
            let arrow = if self.more { '\u{E70E}' } else { '\u{E70D}' };
            if ui::quiet(ui, Some(arrow), if self.more { "Fewer options" } else { "More options" }, "Method, parts, comment and more").clicked() {
                self.more = !self.more;
            }
            if self.more {
                self.rest(ui);
            }
        });
        let trouble = self.trouble();
        if let Some(why) = trouble.filter(|_| !self.password.is_empty() || self.name.trim().is_empty()) {
            ui.add_space(4.0);
            ui::text(ui, why, 13.0, false, p.fail);
        }
        buttons(ui, if self.convert { "Convert" } else { "Pack" }, trouble.is_none())
    }

    fn trouble(&self) -> Option<&'static str> {
        let name = self.name.trim();
        if name.is_empty() {
            return Some("The archive needs a name.");
        }
        if name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']) {
            return Some("A name cannot have any of these signs: \\ / : * ? \" < > |");
        }
        Options { password: Some(self.password.clone()).filter(|p| !p.is_empty()), ..self.options.clone() }.password_trouble()
    }

    fn main(&mut self, ui: &mut Ui) {
        let presets = Self::presets();
        field(ui, "Preset", |ui| {
            let mut all = vec![Words::ours("My own choice")];
            all.extend(presets.iter().map(|(p, ours)| if *ours { Words::ours(p.name.clone()) } else { Words::Name(p.name.clone()) }));
            if pick(ui, "Preset", &all, &mut self.preset, 260.0)
                && let Some((preset, _)) = self.preset.checked_sub(1).and_then(|i| presets.get(i))
            {
                let comment = std::mem::take(&mut self.options.comment);
                self.options = Options { comment, ..preset.making.clone() };
                self.see_preset();
            }
        });
        let one = !self.convert || self.sources.len() == 1;
        if one {
            field(ui, "Name", |ui| {
                let ending = format!(".{}", self.ending());
                let width = ui.available_width() - 90.0;
                entry(ui, &mut self.name, "Name", width, false);
                ui::as_is(ui, &ending, 14.0, false, ui::c().muted);
            });
        }
        field(ui, "Folder", |ui| folder(ui, "Where the archive goes", &mut self.to));
        let before = self.options.clone();
        field(ui, "Format", |ui| {
            let kinds = Self::kinds();
            let mut at = kinds.iter().position(|k| *k == self.options.kind).unwrap_or(0);
            let several = self.convert || self.sources.len() > 1 || self.sources.iter().any(|s| s.is_dir());
            let name = |k: &Kind| Words::Name(if k.holds_one() && several { k.ending(true).to_uppercase() } else { k.name().to_owned() });
            if pick(ui, "Format", &kinds.iter().map(name).collect::<Vec<_>>(), &mut at, 150.0) {
                self.options.kind = kinds[at];
                self.options = std::mem::take(&mut self.options).mended();
            }
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
            line(ui, rect.with_min_y(rect.top() + 8.0), &Words::ours(about(self.options.kind)), 12.5, false, ui::c().muted);
        });
        if self.options.kind.has_level() {
            field(ui, "Strength", |ui| {
                let near = |l: u8| LEVELS.iter().enumerate().min_by_key(|(_, (n, _))| if (*n == 0) == (l == 0) { n.abs_diff(l) } else { 99 }).map_or(0, |(i, _)| i);
                let mut at = near(self.options.level);
                if ui::choice(ui, &LEVELS.map(|(_, n)| n), &mut at) {
                    self.options.level = LEVELS[at].0;
                }
            });
        }
        if self.options.kind.has_password() {
            field(ui, "Password", |ui| {
                password(ui, &mut self.password, &mut self.shown, 260.0);
                if self.password.is_empty() {
                    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
                    line(ui, rect.with_min_y(rect.top() + 8.0), &Words::ours("Empty is without one"), 12.5, false, ui::c().muted);
                }
            });
            if !self.password.is_empty() {
                if self.options.kind.hides_names() {
                    ui::tick(ui, &mut self.options.hide_names, "Hide the names of the files, too");
                }
                ui::tick(ui, &mut self.save, "Save this password, so that the archive opens by itself here");
            }
        }
        if self.options != before {
            self.see_preset();
        }
    }

    fn rest(&mut self, ui: &mut Ui) {
        let before = self.options.clone();
        let kind = self.options.kind;
        let methods = kind.methods();
        if methods.len() > 1 {
            field(ui, "Method", |ui| {
                let mut at = methods.iter().position(|m| *m == self.options.method).unwrap_or(0);
                if pick(ui, "Method", &methods.iter().map(|m: &Method| Words::Name(m.name().into())).collect::<Vec<_>>(), &mut at, 150.0) {
                    self.options.method = methods[at];
                }
            });
        }
        if kind.has_dictionary(self.options.method) {
            field(ui, "Dictionary", |ui| {
                let mut at = self.options.dictionary.map_or(0, |d| DICTIONARIES.iter().position(|n| *n >= d).unwrap_or(DICTIONARIES.len() - 1) + 1);
                let mut all = vec![Words::ours("As the strength needs it")];
                all.extend(DICTIONARIES.map(|d| Words::Name(format!("{d} MB"))));
                if pick(ui, "Dictionary", &all, &mut at, 230.0) {
                    self.options.dictionary = at.checked_sub(1).map(|i| DICTIONARIES[i]);
                }
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
                line(ui, rect.with_min_y(rect.top() + 8.0), &Words::ours("Larger packs better, but needs memory"), 12.5, false, ui::c().muted);
            });
        }
        if kind.has_threads() {
            field(ui, "Processor cores", |ui| {
                let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
                let mut all = vec![Words::ours("All")];
                all.extend((1..=cores).map(|n| Words::Name(n.to_string())));
                let mut at = self.options.threads.map_or(0, |t| (t as usize).min(cores));
                if pick(ui, "Processor cores", &all, &mut at, 150.0) {
                    self.options.threads = (at > 0).then_some(at as u32);
                }
            });
        }
        if !self.options.sfx {
            field(ui, "Split into parts", |ui| {
                let mut all = vec![Words::ours("No")];
                all.extend(PARTS.map(|p| Words::Ours(size_text(p))));
                all.push(Words::ours("Another size"));
                if pick(ui, "Split into parts", &all, &mut self.part, 150.0) || self.part > PARTS.len() {
                    self.options.split = match self.part {
                        0 => None,
                        i if i <= PARTS.len() => Some(PARTS[i - 1]),
                        _ => Some(self.own_part << 20),
                    };
                }
                if self.part > PARTS.len() {
                    ui.add_sized(vec2(84.0, 30.0), DragValue::new(&mut self.own_part).range(1..=1_000_000));
                    ui::text(ui, "MB", 13.0, false, ui::c().muted);
                }
            });
        }
        if kind == Kind::Rar {
            field(ui, "Recovery data", |ui| {
                const SHARES: [u8; 5] = [0, 3, 5, 10, 20];
                let mut at = SHARES.iter().rposition(|s| *s <= self.options.recovery).unwrap_or(0);
                if pick(ui, "Recovery data", &SHARES.map(|s| if s == 0 { Words::ours("None") } else { Words::Ours(format!("{s}%")) }), &mut at, 150.0) {
                    self.options.recovery = SHARES[at];
                }
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
                line(ui, rect.with_min_y(rect.top() + 8.0), &Words::ours("With it a damaged archive can be mended"), 12.5, false, ui::c().muted);
            });
        }
        if kind.has_comment() {
            field(ui, "Comment", |ui| {
                let width = ui.available_width();
                entry(ui, &mut self.options.comment, "Comment", width, false);
            });
        }
        if kind.has_solid() {
            ui::tick(ui, &mut self.options.solid, "Pack all files as one block. Smaller, but single files open more slowly");
        }
        if kind.has_sfx(self.options.method) {
            let mut sfx = self.options.sfx;
            ui::tick(ui, &mut sfx, "Make a program that unpacks itself (EXE)");
            if sfx != self.options.sfx {
                (self.options.sfx, self.options.split, self.part) = (sfx, None, 0);
            }
        }
        if !self.convert {
            ui::tick(ui, &mut self.test, "Test the archive when it is made");
            ui::tick(ui, &mut self.delete, "Then move the files to the Recycle Bin");
            if self.delete {
                ui::text(ui, "The archive is tested first. Only when it is whole do the files go.", 12.5, false, ui::c().muted);
            }
        }
        if self.options != before {
            self.see_preset();
        }
        self.keep_preset(ui);
    }

    fn keep_preset(&mut self, ui: &mut Ui) {
        let Some(name) = &mut self.naming else {
            if self.preset == 0 && ui::quiet(ui, Some('\u{E74E}'), "Save as a preset", "To use the same options again").clicked() {
                self.naming = Some(String::new());
            }
            return;
        };
        let (mut save, mut stop) = (false, false);
        field(ui, "Name of the preset", |ui| {
            entry(ui, name, "Name of the preset", 220.0, false);
            save = ui.add_enabled_ui(!name.trim().is_empty(), |ui| ui::secondary(ui, "Save").clicked()).inner;
            stop = fluent::icon_button(ui, '\u{E711}', "Cancel", false).clicked();
        });
        if save {
            let preset = Preset { name: name.trim().to_owned(), making: Options { password: None, comment: String::new(), ..self.options.clone() } };
            kept().change(|s| {
                s.presets.retain(|p| p.name != preset.name);
                s.presets.push(preset);
            });
            self.see_preset();
        }
        if save || stop {
            self.naming = None;
        }
    }

    pub fn start(mut self) {
        self.options.password = Some(self.password.clone()).filter(|p| !p.is_empty());
        let making = self.options.clone().mended();
        if let Some(password) = making.password.as_ref().filter(|_| self.save) {
            kept().save_password(self.name.trim(), password);
        }
        let ending = self.ending();
        if !self.convert {
            let last = Options { password: None, ..making.clone() };
            kept().change(|s| s.last = last);
            let to = self.to.join(format!("{}.{ending}", self.name.trim()));
            let order = make::Order { to, sources: self.sources, making, same: Same::Ask, delete_after: self.delete, test: self.test || self.delete };
            desk().add(Task::Make(order), After { show: kept().settings().show_after, ..After::default() });
            return;
        }
        let one = self.sources.len() == 1;
        for archive in self.sources {
            let name = if one { self.name.trim().to_owned() } else { unpack::own_name(&archive) };
            let to = self.to.join(format!("{name}.{ending}"));
            let order = Convert { archive, to, making: making.clone(), same: Same::Ask, keys: Keys { given: self.given.clone(), saved: Vec::new() }, rescue: false };
            desk().add(Task::Convert(order), After { show: one && kept().settings().show_after, ..After::default() });
        }
    }
}

/// What each kind is good for.
fn about(kind: Kind) -> &'static str {
    match kind {
        Kind::SevenZip => "Small, with a strong password",
        Kind::Zip => "Opens on every computer and phone",
        Kind::Tar => "Only puts together, does not pack",
        Kind::Gz => "Usual on Linux and the web",
        Kind::Bz2 => "Usual on older Linux systems",
        Kind::Xz => "Small, usual on Linux",
        Kind::Zst => "Very fast and quite small",
        Kind::Wim => "Pictures of Windows drives",
        Kind::Rar => "Made with your WinRAR",
    }
}

// --- Showing them ---

impl Archives {
    pub(super) fn sheets(&mut self, ctx: &egui::Context) {
        if self.asking.is_some() {
            return;
        }
        let Some(mut sheet) = self.sheet.take() else { return };
        let mut answer = None;
        let width = match &sheet {
            Sheet::Unpack(_) | Sheet::Make(_) | Sheet::About => WIDE,
            _ => 460.0,
        };
        let closed = fluent::dialog(ctx, "archive sheet", width, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            answer = match &mut sheet {
                Sheet::Unpack(unpacking) => unpacking.show(ui),
                Sheet::Make(making) => making.show(ui, (ctx.content_rect().height() - 260.0).max(240.0)),
                Sheet::Dropped(files) => self.dropped(ui, files),
                Sheet::NewFolder(name) => name_sheet(ui, "New folder", "Create", name),
                Sheet::Rename(node, name) => {
                    let before = node.name.clone();
                    name_sheet(ui, "Rename", "Rename", name).filter(|yes| !yes || *name != before)
                }
                Sheet::Delete(nodes) => delete_sheet(ui, nodes, self.open.as_ref().is_some_and(|o| make::has_bin(&o.path))),
                Sheet::Start(name) => {
                    ui::text(ui, "Start this program?", 18.0, true, ui::c().ink);
                    list_names(ui, std::slice::from_ref(name));
                    ui::paragraph(ui, "It can change everything that you can. Start it only if you know where the archive is from.");
                    buttons(ui, "Start it", true)
                }
                Sheet::Replace(names, _) => {
                    ui::text(ui, "These are in the archive already", 18.0, true, ui::c().ink);
                    list_names(ui, names);
                    ui::paragraph(ui, "The new ones take their place.");
                    buttons(ui, "Replace", true)
                }
                Sheet::About => self.about(ui),
                Sheet::Said(trouble) => {
                    ui::text(ui, "That did not work", 18.0, true, ui::c().ink);
                    ui::paragraph(ui, &trouble.text());
                    ui.add_space(8.0);
                    ui::primary(ui, "OK").clicked().then_some(false)
                }
                Sheet::Leaving => {
                    ui::text(ui, "Archives are still being worked on", 18.0, true, ui::c().ink);
                    ui::paragraph(ui, "If you close the window now, this work stops. What was there before stays as it is.");
                    leave_buttons(ui)
                }
            };
        });
        match answer {
            Some(true) => self.confirmed(ctx, sheet),
            None if !closed => self.sheet = self.sheet.take().or(Some(sheet)),
            _ => {}
        }
    }

    fn confirmed(&mut self, ctx: &egui::Context, sheet: Sheet) {
        let base = self.open.as_ref().and_then(|o| o.tree.node(&self.folder)).map(|n| n.raw.clone()).unwrap_or_default();
        match sheet {
            Sheet::Unpack(unpacking) => unpacking.start(),
            Sheet::Make(making) => making.start(),
            Sheet::Dropped(files) => self.add(files),
            Sheet::NewFolder(name) => {
                let name = name.trim();
                let path = if base.is_empty() { name.to_owned() } else { format!("{base}\\{name}") };
                self.change(Changes { new_folders: vec![path], ..Changes::default() });
            }
            Sheet::Rename(node, name) => {
                let folder = node.raw.rsplit_once(['\\', '/']).map(|(f, _)| f);
                let path = folder.map_or_else(|| name.trim().to_owned(), |f| format!("{f}\\{}", name.trim()));
                self.change(Changes { rename: vec![(node.raw, path)], ..Changes::default() });
            }
            Sheet::Delete(nodes) => self.change(Changes { delete: nodes.into_iter().map(|n| n.raw).collect(), ..Changes::default() }),
            Sheet::Start(_) => self.fetch(ctx, super::held::Then::Open),
            Sheet::Replace(_, changes) => self.change(changes),
            Sheet::Leaving => {
                desk().rows().iter().for_each(|r| desk().stop(r.id));
                self.leave = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Sheet::About | Sheet::Said(_) => {}
        }
    }

    /// Files over an archive that can be changed: into it, or something new.
    fn dropped(&mut self, ui: &mut Ui, files: &[PathBuf]) -> Option<bool> {
        let name = self.open.as_ref().map(|o| i18n::whole(&o.name())).unwrap_or_default();
        title(ui, "What should happen with them?", &names(files));
        let mut answer = None;
        if ui::option(ui, false, "Add to the open archive", &name).clicked() {
            answer = Some(true);
        }
        let archives = files.iter().all(|f| f.is_file() && super::is_archive(&f.to_string_lossy()));
        if archives && files.len() == 1 && ui::option(ui, false, "Open this archive", "").clicked() {
            let ctx = ui.ctx().clone();
            self.open(&ctx, &files[0]);
            answer = Some(false);
        }
        if archives && ui::option(ui, false, "Unpack", "").clicked() {
            self.unpack_asked(files.to_vec());
            return None;
        }
        if ui::option(ui, false, "Pack into a new archive", "").clicked() {
            self.pack_asked(files.to_vec());
            return None;
        }
        ui.add_space(8.0);
        if ui::secondary(ui, "Cancel").clicked() {
            answer = Some(false);
        }
        answer
    }

    fn about(&self, ui: &mut Ui) -> Option<bool> {
        let open = self.open.as_ref()?;
        let all = &open.listing;
        title(ui, "About this archive", &i18n::whole(&open.name()));
        let packed = all.size;
        let bytes = all.bytes();
        let yes = |b: bool| tr(if b { "Yes" } else { "No" });
        let mut methods: Vec<&str> = all.entries.iter().map(|e| e.method.as_str()).filter(|m| !m.is_empty()).collect();
        methods.sort_unstable();
        methods.dedup();
        let locked = all.entries.iter().any(|e| e.locked);
        let mut rows = vec![
            ("Format", format_name(all)),
            ("Files", all.files().to_string()),
            ("Folders", (all.entries.len() - all.files()).to_string()),
            ("Unpacked size", size_text(bytes)),
            ("As an archive", if bytes > 0 { format!("{} ({}%)", size_text(packed), packed * 100 / bytes) } else { size_text(packed) }),
            ("Password", if all.hidden { tr("Yes, and the names are hidden") } else { yes(locked) }),
            ("One block", yes(all.solid)),
            ("From the internet", yes(all.from_web)),
        ];
        if !methods.is_empty() {
            rows.insert(5, ("Method", methods.iter().take(6).copied().collect::<Vec<_>>().join(", ")));
        }
        if all.parts.len() > 1 {
            rows.push(("Parts", all.parts.len().to_string()));
        }
        ui::rows(ui, rows);
        if !all.comment.is_empty() {
            ui.add_space(6.0);
            ui::text(ui, "Comment", 14.0, true, ui::c().ink);
            ScrollArea::vertical().max_height(140.0).show(ui, |ui| ui::as_is(ui, &all.comment, 13.0, false, ui::c().ink));
        }
        ui.add_space(10.0);
        ui::primary(ui, "Close").clicked().then_some(false)
    }

    /// The question that waits, whichever work asks it.
    pub(super) fn questions(&mut self, ctx: &egui::Context) {
        let Some((from, name, question)) = waiting(self) else {
            self.asking = None;
            return;
        };
        if self.asking.as_ref().is_none_or(|a| !a.is(from, &question)) {
            self.asking = Some(Asking::new(from, question));
        }
        let Some(asking) = &mut self.asking else { return };
        let mut answer = None;
        let closed = fluent::dialog(ctx, "archive question", 480.0, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            answer = asking.show(ui, &name);
        });
        let answer = answer.or(closed.then_some(Answer::No));
        let Some(answer) = answer else { return };
        let save = asking.save;
        self.to_save.retain(|(f, _)| *f != from);
        if let Answer::Password(password) = &answer
            && save
        {
            self.to_save.push((from, password.clone()));
        }
        self.asking = None;
        super::answer(self, from, answer);
        ctx.request_repaint();
    }
}

impl Asking {
    pub fn new(from: From, question: Question) -> Self {
        Self { from, question, text: String::new(), shown: false, save: false, all: false, fresh: true }
    }

    pub fn is(&self, from: From, question: &Question) -> bool {
        self.from == from && self.question == *question
    }

    pub fn show(&mut self, ui: &mut Ui, name: &str) -> Option<Answer> {
        let p = ui::c();
        let mut answer = None;
        match &self.question {
            Question::Password { archive, again } => {
                title(ui, "This archive has a password", &i18n::whole(archive));
                let response = ui.horizontal(|ui| password(ui, &mut self.text, &mut self.shown, ui.available_width().min(400.0))).inner;
                if std::mem::take(&mut self.fresh) {
                    response.request_focus();
                }
                if *again {
                    ui::text(ui, "That password is not right. Try again.", 13.0, false, p.fail);
                } else if !kept().password_names().is_empty() {
                    ui::text(ui, "None of your saved passwords opens it.", 13.0, false, p.muted);
                }
                ui::tick(ui, &mut self.save, "Save it, and try it on other archives, too");
                let entered = response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                let yes = buttons(ui, "Open", !self.text.is_empty());
                if yes == Some(true) || entered && !self.text.is_empty() {
                    answer = Some(Answer::Password(self.text.clone()));
                } else if yes == Some(false) {
                    answer = Some(Answer::No);
                }
            }
            Question::Exists { path, old, new } => {
                title(ui, "A file with this name is there already", &i18n::whole(&path.to_string_lossy()));
                let time = |t: u64| i18n::numerals(&super::time_text(t));
                let newer = new.1.map(|t| t > old.1);
                let row = |ui: &mut Ui, name: &str, size: Option<u64>, at: Option<u64>, newer: bool| {
                    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
                    let rect = rect.with_min_y(rect.top() + 4.0);
                    line(ui, ui::part(rect, 0.0, 130.0), &Words::ours(name), 13.5, true, p.ink);
                    line(ui, ui::part(rect, 134.0, 80.0), &Words::Ours(size.map(size_text).unwrap_or_default()), 13.5, false, p.ink);
                    line(ui, ui::part(rect, 218.0, 130.0), &Words::Name(at.map(time).unwrap_or_default()), 13.5, false, p.ink);
                    if newer {
                        line(ui, ui::part(rect, 352.0, 90.0), &Words::ours("Newer"), 13.5, false, p.accent);
                    }
                };
                row(ui, "There now", Some(old.0), Some(old.1), newer == Some(false) && new.1 != Some(old.1));
                row(ui, "In the archive", new.0, new.1, newer == Some(true));
                ui.add_space(4.0);
                ui::tick(ui, &mut self.all, "The same for all others");
                ui.add_space(8.0);
                let mut same = None;
                ui.horizontal(|ui| {
                    for (s, text) in SAME.iter().skip(1) {
                        let button = if *s == Same::Both { ui::primary(ui, text) } else { ui::secondary(ui, text) };
                        if button.clicked() {
                            same = Some(*s);
                        }
                    }
                    if ui::secondary(ui, "Stop").clicked() {
                        answer = Some(Answer::No);
                    }
                });
                answer = same.map(|s| Answer::Same(s, self.all)).or(answer.take());
            }
            Question::Grows { packed, bytes, files } => {
                title(ui, "This archive becomes very large", &i18n::whole(name));
                let text = match bytes {
                    Some(bytes) => format!("It is {}, and unpacks to {} in {files} files.", size_text(*packed), size_text(*bytes)),
                    None => format!("It is only {}, and more and more comes out of it.", size_text(*packed)),
                };
                ui::notice(ui, Status::Warn, &text);
                ui::paragraph(ui, "Some archives are made to fill a drive. Go on only if you know where it is from.");
                answer = buttons_careful(ui, "Unpack anyway");
            }
            Question::Room { needs, free } => {
                title(ui, "There may not be enough room", &i18n::whole(name));
                ui::notice(ui, Status::Warn, &format!("It needs {}, and the drive has {} free.", size_text(*needs), size_text(*free)));
                answer = buttons_careful(ui, "Try anyway");
            }
        }
        answer
    }
}

/// Where the careful answer is the first one.
fn buttons_careful(ui: &mut Ui, go: &str) -> Option<Answer> {
    let mut answer = None;
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        let stop = ui::primary(ui, "Cancel");
        if ui.memory(|m| m.focused().is_none()) {
            stop.request_focus();
        }
        if stop.clicked() {
            answer = Some(Answer::No);
        }
        if ui::secondary(ui, go).clicked() {
            answer = Some(Answer::Yes);
        }
    });
    answer
}

pub fn leave_buttons(ui: &mut Ui) -> Option<bool> {
    let mut answer = None;
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        let stay = ui::primary(ui, "Keep working");
        if ui.memory(|m| m.focused().is_none()) {
            stay.request_focus();
        }
        if stay.clicked() {
            answer = Some(false);
        }
        if ui::secondary(ui, "Stop and close").clicked() {
            answer = Some(true);
        }
    });
    answer
}

fn name_sheet(ui: &mut Ui, heading: &str, button: &str, name: &mut String) -> Option<bool> {
    ui::text(ui, heading, 18.0, true, ui::c().ink);
    ui.add_space(4.0);
    let width = ui.available_width();
    let response = entry(ui, name, "Name", width, false);
    if ui.memory(|m| m.focused().is_none()) && !response.lost_focus() {
        response.request_focus();
    }
    let bad = name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']);
    if bad {
        ui::text(ui, "A name cannot have any of these signs: \\ / : * ? \" < > |", 13.0, false, ui::c().fail);
    }
    let good = !bad && !name.trim().is_empty();
    let entered = response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && good;
    buttons(ui, button, good).or(entered.then_some(true))
}

fn list_names(ui: &mut Ui, names: &[String]) {
    const MOST: usize = 5;
    for name in names.iter().take(MOST) {
        ui::as_is(ui, &i18n::whole(name), 14.0, false, ui::c().ink);
    }
    if names.len() > MOST {
        ui::text(ui, &format!("and {} more", names.len() - MOST), 13.0, false, ui::c().muted);
    }
}

fn delete_sheet(ui: &mut Ui, nodes: &[Node], bin: bool) -> Option<bool> {
    ui::text(ui, if nodes.len() == 1 { "Delete this from the archive?" } else { "Delete these from the archive?" }, 18.0, true, ui::c().ink);
    list_names(ui, &nodes.iter().map(|n| n.name.clone()).collect::<Vec<_>>());
    // Folders are often larger than one thinks.
    let files: u64 = nodes.iter().map(|n| n.files).sum();
    if nodes.iter().any(|n| n.dir) {
        ui::text(ui, &format!("{files} files, {}", size_text(nodes.iter().map(|n| n.size).sum())), 13.0, false, ui::c().muted);
    }
    ui::paragraph(ui, if bin { "The archive as it is now goes to the Recycle Bin, so you can get everything back." } else { "This drive has no Recycle Bin. What you delete cannot be brought back." });
    buttons(ui, "Delete", true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_archive_gets_a_good_name() {
        let name = |s: &[&str]| Making::with(s.iter().map(PathBuf::from).collect(), Options::default(), false, None).name;
        assert_eq!(name(&[r"C:\none\Trip\a.jpg", r"C:\none\Trip\b.jpg"]), "Trip");
        assert_eq!(Making::convert(vec![r"C:\none\x.tar.gz".into()], None).name, "x");
        assert_eq!(names(&["a.txt".into()]), i18n::whole("a.txt"));
    }

    #[test]
    fn what_cannot_be_is_said() {
        let mut making = Making::with(vec!["a.txt".into()], Options::default(), false, None);
        (making.name, making.options.kind) = ("a:b".into(), Kind::Zip);
        assert!(making.trouble().is_some());
        making.name = "good".into();
        assert_eq!(making.trouble(), None);
        making.password = "رمز".into();
        assert!(making.trouble().is_some_and(|t| t.contains("7z")));
        making.options.kind = Kind::SevenZip;
        assert_eq!((making.trouble(), making.ending()), (None, "7z"));
        making.options.sfx = true;
        assert_eq!(making.ending(), "exe");
    }

    #[test]
    fn presets_are_known_again() {
        let mut making = Making::with(vec!["a.txt".into()], Options::default(), false, None);
        assert_eq!(making.preset, 1);
        making.options.threads = Some(2);
        making.see_preset();
        assert_eq!(making.preset, 0);
    }
}
