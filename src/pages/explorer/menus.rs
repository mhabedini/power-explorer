//! The menus: our own entries at the top, and below them those of Windows and of other programs.

use super::browse::Browse;
use super::popup::{Line as Shown, Outcome, Popup, Row};
use super::{Do, Explorer, act_of, menu, place};
use crate::archives::make::Kind as PackKind;
use crate::archives::shell::Act;
use crate::explorer::columns::ALL;
use crate::explorer::list::{By, Group};
use crate::explorer::menu::{Line, Of};
use crate::explorer::place::Place;
use crate::explorer::settings::{Face, How, View};
use crate::explorer::{clip, work};
use crate::fluent::Words;
use crate::pages::archives;
use eframe::egui::{Context, Pos2, TextureOptions};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

pub struct Menu {
    pub tab: u64,
    popup: Popup,
    /// The lines of Windows are on their way, and go there.
    coming: Option<(Receiver<Vec<Line>>, u64, usize)>,
    ground: bool,
    since: Instant,
}

impl Menu {
    pub fn plain(tab: u64, at: Pos2, rows: Vec<Row>) -> Self {
        Self { tab, popup: Popup::new(at, rows), coming: None, ground: false, since: Instant::now() }
    }

    /// With the menu below one of its lines open.
    pub fn open_for_tour(&mut self, name: &str) {
        self.popup.open_line(|r| matches!(r, Row::Line(l) if l.text == Words::ours(name)));
    }

    /// With the lines of Windows where the marked line stands.
    fn with(ctx: &Context, tab: u64, at: Pos2, rows: Vec<Row>, of: Of) -> Self {
        let slot = rows.iter().position(is_waiting);
        let ground = matches!(of, Of::Ground(_));
        let coming = slot.map(|slot| {
            let (token, lines) = menu::ask(ctx, of, false);
            (lines, token, slot)
        });
        Self { coming, ground, ..Self::plain(tab, at, rows) }
    }
}

/// Stands in for the lines of Windows until they come.
fn waiting() -> Row {
    Row::line('\u{E895}', "Asking the other programs", "", Do::Nothing).off(true)
}

fn is_waiting(row: &Row) -> bool {
    matches!(row, Row::Line(l) if l.sign == Some('\u{E895}'))
}

/// What our own lines do already.
const KNOWN: [&str; 24] = [
    "open", "cut", "copy", "paste", "pastelink", "delete", "rename", "properties", "copyaspath", "pintohome", "unpinfromhome", "link", "windows.modernshare", "opennewwindow", "opennewtab", "undelete", "empty", "explore", "find",
    "refresh", "undo", "redo", "open in explorer", "openinnewprocess",
];

fn is_known(line: &Line) -> bool {
    let ours = |t: &str| t.contains("Power Archives") || t.contains("Toolbox Archives") || t.starts_with("windowstoolbox.");
    KNOWN.contains(&line.verb.as_str()) || ours(&line.verb) || ours(&line.text)
}

fn row_of(ctx: &Context, line: &Line, token: u64, new: bool) -> Row {
    if line.text.is_empty() {
        return Row::Gap;
    }
    Row::Line(Box::new(Shown {
        text: Words::Name(line.text.clone()),
        sign: None,
        picture: line.picture.clone().map(|p| ctx.load_texture("menu", p, TextureOptions::LINEAR)),
        keys: "",
        on: !line.off,
        ticked: line.ticked,
        does: Do::Windows(token, line.id, new),
        below: tidy(line.below.iter().map(|b| row_of(ctx, b, token, new)).collect()),
    }))
}

/// No thin line at an end, nor two together.
fn tidy(rows: Vec<Row>) -> Vec<Row> {
    let mut out: Vec<Row> = Vec::new();
    for row in rows {
        if !matches!(row, Row::Gap) || out.last().is_some_and(|l| !matches!(l, Row::Gap)) {
            out.push(row);
        }
    }
    while matches!(out.last(), Some(Row::Gap)) {
        out.pop();
    }
    out
}

/// The menu to make something new, which Windows fills for a folder.
fn is_new(line: &Line) -> bool {
    line.below.iter().any(|b| b.verb == "newfolder" || b.verb == "newlink")
}

// --- What stands in them ---

/// How big the things are, from the smallest.
pub const SIZES: [(How, &str, char); 6] = [
    (How::Icons(256), "Extra large pictures", '\u{E740}'),
    (How::Icons(128), "Large pictures", '\u{E8B9}'),
    (How::Icons(80), "Middle pictures", '\u{F0E2}'),
    (How::Icons(48), "Small pictures", '\u{E80A}'),
    (How::List, "List", '\u{E8FD}'),
    (How::Details, "Details", '\u{E9D5}'),
];

pub fn view_rows(view: &View, face: &Face) -> Vec<Row> {
    let mut rows: Vec<Row> = SIZES.iter().map(|(how, name, _)| Row::tick(name, view.how == *how, Do::Show(*how))).collect();
    rows.extend([
        Row::Gap,
        Row::more('\u{E7C0}', "Columns", column_rows(face)),
        Row::Gap,
        Row::tick("Side", face.side, Do::Side),
        Row::tick("Preview", face.preview, Do::Preview),
        Row::tick("Ends of names", face.endings, Do::Endings),
        Row::tick("Hidden files", face.hidden, Do::Hidden),
    ]);
    rows
}

/// The columns that can be shown with details. The name always is.
pub fn column_rows(face: &Face) -> Vec<Row> {
    let table = face.table.unwrap_or_default();
    let mut rows: Vec<Row> = ALL.iter().filter(|a| !matches!(a.0, By::Name | By::From)).map(|(by, name, _)| Row::tick(name, table.has(*by), Do::Column(*by))).collect();
    rows.extend([Row::Gap, Row::line('\u{E777}', "The usual columns", "", Do::Columns).off(face.table.is_none())]);
    rows
}

/// By what is always known, and by the other columns that are shown.
pub fn sort_rows(view: &View, face: &Face) -> Vec<Row> {
    let table = face.table.unwrap_or_default();
    let offered = |by: By| by != By::From && (by == view.by || table.has(by) || matches!(by, By::Changed | By::Kind | By::Size));
    let mut rows: Vec<Row> = ALL.iter().filter(|a| offered(a.0)).map(|(by, name, _)| Row::tick(name, view.by == *by, Do::By(*by))).collect();
    rows.extend([Row::Gap, Row::tick("Upwards", !view.down, Do::Down(false)), Row::tick("Downwards", view.down, Do::Down(true)), Row::Gap]);
    rows.push(Row::more('\u{F168}', "In groups", group_rows(view)));
    rows
}

fn group_rows(view: &View) -> Vec<Row> {
    [(Group::None, "No groups"), (Group::Name, "Name"), (Group::Changed, "Changed"), (Group::Kind, "Kind"), (Group::Size, "Size")].iter().map(|(g, name)| Row::tick(name, view.group == *g, Do::Group(*g))).collect()
}

fn pack_rows(paths: &[String], dirs: bool) -> Row {
    let mut rows = Vec::new();
    if !dirs && !paths.is_empty() && paths.iter().all(|p| archives::is_archive(p)) {
        rows.extend([
            Row::line('\u{E8B7}', "Unpack here", "", Do::Archive(Act::Here)),
            Row::line('\u{E8F4}', "Unpack to a folder of its own", "", Do::Archive(Act::Own)),
            Row::line('\u{E8E5}', "Unpack with options", "", Do::Archive(Act::Ask)),
            Row::line('\u{E9D9}', "Test", "", Do::Archive(Act::Test)),
            Row::Gap,
        ]);
    }
    rows.extend([Row::line('\u{E7B8}', "Pack to ZIP", "", act_of(PackKind::Zip)), Row::line('\u{E7B8}', "Pack to 7z", "", act_of(PackKind::SevenZip)), Row::line('\u{E713}', "Pack with options", "", Do::Archive(Act::Pack))]);
    Row::more('\u{E7B8}', "Archives", rows)
}

impl Explorer {
    /// The menu for what is chosen, or for the folder itself.
    pub(super) fn open_menu(&mut self, ctx: &Context, tab: u64, browse: &Browse, face: &Face, at: Pos2, things: bool) {
        let picked = if things { browse.picked() } else { Vec::new() };
        let view = browse.view(face);
        let undo = work::can();
        let named = |word: &str, what: &str| format!("{word}: {}", crate::i18n::tr(what));
        if picked.is_empty() {
            let mut rows = vec![Row::more('\u{E8A9}', "View", view_rows(&view, face)), Row::more('\u{E8CB}', "Sort", sort_rows(&view, face)), Row::line('\u{E72C}', "Refresh", "F5", Do::Refresh), Row::Gap];
            if browse.place.is_bin() {
                rows.push(Row::line('\u{E74D}', "Empty Recycle Bin", "", Do::EmptyBin).off(browse.all.is_empty()));
            }
            if browse.place.takes_files() {
                rows.push(Row::line('\u{E77F}', "Paste", "Ctrl+V", Do::Paste).off(!clip::has_files() && !clip::has_contents()));
                if let Some(what) = undo[0] {
                    rows.push(Row::line('\u{E7A7}', &named("Undo", what), "Ctrl+Z", Do::Undo));
                }
                if let Some(what) = undo[1] {
                    rows.push(Row::line('\u{E7A6}', &named("Redo", what), "Ctrl+Y", Do::Redo));
                }
                rows.extend([Row::Gap, Row::more('\u{E710}', "New", vec![Row::line('\u{E8F4}', "Folder", "Ctrl+Shift+N", Do::NewFolder)]), waiting(), Row::Gap]);
                rows.push(Row::line('\u{E8C8}', "Copy as path", "Ctrl+Shift+C", Do::CopyPath));
                rows.push(Row::line('\u{E838}', "Open in File Explorer", "", Do::Outside));
            }
            rows.push(Row::line('\u{E946}', "Properties", "Alt+Enter", Do::Properties));
            rows.push(Row::line('\u{E712}', "Show more options", "Shift+F10", Do::More));
            self.menu = Some(Menu::with(ctx, tab, at, tidy(rows), Of::Ground(browse.place.clone())));
            return;
        }
        let dirs = picked.iter().all(|e| e.dir);
        let (one, plain) = (picked.len() == 1, picked.iter().all(|e| place::is_path(&e.path)));
        let mut rows = Vec::new();
        if browse.place.is_bin() {
            rows.extend([
                Row::Strip(vec![('\u{E8C6}', "Cut", Do::Cut, true), ('\u{E74D}', "Delete for good", Do::Destroy, true)]),
                Row::Gap,
                Row::line('\u{E777}', "Put back", "", Do::Restore),
                Row::Gap,
                Row::line('\u{E946}', "Properties", "Alt+Enter", Do::Properties),
                Row::line('\u{E712}', "Show more options", "Shift+F10", Do::More),
            ]);
            self.menu = Some(Menu::plain(tab, at, rows));
            return;
        }
        rows.push(Row::Strip(vec![
            ('\u{E8C6}', "Cut (Ctrl+X)", Do::Cut, true),
            ('\u{E8C8}', "Copy (Ctrl+C)", Do::Copy, true),
            ('\u{E8AC}', "Rename (F2)", Do::Rename, true),
            ('\u{E72D}', "Share", Do::Share, plain && !dirs),
            ('\u{E74D}', "Delete (Del)", Do::Bin, true),
        ]));
        rows.push(Row::Gap);
        rows.push(Row::line(if dirs { '\u{E838}' } else { '\u{E8E5}' }, "Open", "Enter", Do::Open));
        // A double click opens it in another program.
        if one && !dirs && plain && face.ours && crate::viewer::is_written(&picked[0].name) {
            rows.push(Row::line('\u{E8A1}', "Show in the Viewer", "", Do::View));
        }
        if dirs {
            rows.push(Row::line('\u{E8A7}', "Open in a new tab", "Ctrl+Enter", Do::OpenTabs));
            if plain {
                rows.push(Row::line('\u{E78B}', "Open in a new window", "Ctrl+Shift+Enter", Do::OpenWindow));
            }
        }
        if browse.goes_below() && one {
            rows.push(Row::line('\u{E8DA}', "Open the folder it is in", "", Do::OpenWhere));
        }
        rows.push(Row::Gap);
        if plain {
            if dirs {
                let pinned = one && self.quick.get().pins.iter().any(|p| p.pinned && super::same_path(&p.path, &picked[0].path));
                rows.push(if pinned { Row::line('\u{E77A}', "Take from the side", "", Do::Unpin) } else { Row::line('\u{E718}', "Pin at the side", "", Do::Pin) });
            }
            let paths: Vec<String> = picked.iter().map(|e| e.path.clone()).collect();
            // A drive as a whole is not packed.
            if paths.iter().all(|p| p.len() > 3) {
                rows.push(pack_rows(&paths, dirs));
            }
            rows.push(Row::line('\u{E8C8}', "Copy as path", "Ctrl+Shift+C", Do::CopyPath));
            if browse.place.takes_files() && !browse.goes_below() {
                rows.push(Row::line('\u{E71B}', "Create shortcut", "", Do::Shortcuts));
            }
        }
        rows.extend([Row::Gap, waiting(), Row::Gap, Row::line('\u{E946}', "Properties", "Alt+Enter", Do::Properties), Row::line('\u{E712}', "Show more options", "Shift+F10", Do::More)]);
        self.menu = Some(Menu::with(ctx, tab, at, tidy(rows), Of::Things(picked.iter().map(|e| e.what()).collect())));
    }

    /// For a folder or drive at the side or on Home. It need not be the one that is open.
    pub(super) fn open_place_menu(&mut self, ctx: &Context, tab: u64, place: &Place, pinned: Option<bool>, at: Pos2) {
        let mut rows = vec![Row::line('\u{E838}', "Open", "", Do::GoTo(place.clone())), Row::line('\u{E8A7}', "Open in a new tab", "", Do::Tab(place.clone()))];
        let of = match place {
            Place::Folder(path) => {
                rows.push(Row::line('\u{E78B}', "Open in a new window", "", Do::Window(path.clone())));
                rows.push(Row::Gap);
                match pinned {
                    Some(true) => rows.push(Row::line('\u{E77A}', "Take from the side", "", Do::UnpinThis(path.clone()))),
                    Some(false) => rows.push(Row::line('\u{E718}', "Pin at the side", "", Do::PinThis(path.clone()))),
                    None => {}
                }
                rows.extend([Row::Gap, waiting(), Row::Gap, Row::line('\u{E946}', "Properties", "", Do::PropertiesOf(path.clone()))]);
                Some(super::thing(path))
            }
            _ if place.is_bin() => {
                rows.extend([Row::Gap, Row::line('\u{E74D}', "Empty Recycle Bin", "", Do::EmptyBin)]);
                None
            }
            _ => None,
        };
        self.menu = Some(match of {
            Some(of) => Menu::with(ctx, tab, at, tidy(rows), of),
            None => Menu::plain(tab, at, rows),
        });
    }

    /// For a file on Home, which is not in a list where it could be chosen.
    pub(super) fn open_file_menu(&mut self, ctx: &Context, tab: u64, entry: &crate::explorer::list::Entry, at: Pos2) {
        let path = entry.path.clone();
        let rows = vec![
            Row::line('\u{E8E5}', "Open", "", Do::OpenThis(path.clone())),
            Row::line('\u{E8DA}', "Open the folder it is in", "", Do::ShowThis(path.clone())),
            Row::Gap,
            waiting(),
            Row::Gap,
            Row::line('\u{E946}', "Properties", "", Do::PropertiesOf(path.clone())),
        ];
        self.menu = Some(Menu::with(ctx, tab, at, rows, super::thing(&path)));
    }

    pub(super) fn show_menu(&mut self, ctx: &Context, tab: u64, browse: &mut Browse, face: &Face) {
        // What was chosen in the menu of Windows but is ours to do.
        let ours = match menu::chosen() {
            Some("rename") => Do::Rename,
            Some("cut") => Do::Cut,
            Some("copy") => Do::Copy,
            Some("paste") => Do::Paste,
            Some("delete") => Do::Bin,
            _ => Do::Nothing,
        };
        self.act(ctx, tab, browse, ours);
        let Some(mut open) = self.menu.take() else { return };
        if open.tab != tab {
            return;
        }
        if let Some((lines, token, slot)) = &open.coming {
            let got = match lines.try_recv() {
                Ok(lines) => Some(lines),
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
                Err(_) => Some(Vec::new()),
            };
            if let Some(lines) = got {
                let (token, slot) = (*token, *slot);
                put_in(ctx, &mut open, &lines, token, slot);
                open.coming = None;
            } else {
                // Most of the time they are there at once, and nothing jumps.
                const WAIT: Duration = Duration::from_millis(160);
                if ctx.input_mut(|i| i.consume_key(eframe::egui::Modifiers::NONE, eframe::egui::Key::Escape)) {
                    return;
                }
                ctx.request_repaint_after(Duration::from_millis(20));
                if open.since.elapsed() < WAIT {
                    self.menu = Some(open);
                    return;
                }
            }
        }
        match open.popup.show(ctx) {
            Outcome::Open => self.menu = Some(open),
            Outcome::Closed => ctx.request_repaint(),
            Outcome::Chosen(does) => {
                ctx.request_repaint();
                self.act(ctx, tab, browse, does);
                let _ = face;
            }
        }
    }

    pub(super) fn has_menu(&self) -> bool {
        self.menu.is_some()
    }
}

fn put_in(ctx: &Context, open: &mut Menu, lines: &[Line], token: u64, slot: usize) {
    let mut rows = std::mem::take(&mut open.popup.rows);
    if open.ground
        && let Some(new) = lines.iter().find(|l| is_new(l))
    {
        // A folder is made by us, which also works without Windows' menu.
        let below = new.below.iter().filter(|b| b.verb != "newfolder").map(|b| row_of(ctx, b, token, true));
        for row in &mut rows {
            if let Row::Line(line) = row
                && matches!(&line.text, Words::Ours(t) if t == "New")
            {
                let own = std::mem::take(&mut line.below);
                line.below = tidy(own.into_iter().chain(below).collect());
                break;
            }
        }
    }
    let theirs: Vec<Row> = lines.iter().filter(|l| !is_known(l) && !(open.ground && is_new(l))).map(|l| row_of(ctx, l, token, false)).collect();
    rows.splice(slot..=slot, tidy(theirs));
    open.popup.set_rows(tidy(rows), slot);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_of_windows_are_put_among_ours() {
        let line = |text: &str, verb: &str| Line { text: text.into(), verb: verb.into(), id: 5, ..Line::default() };
        let ctx = Context::default();
        let rows = vec![Row::line('a', "Open", "", Do::Open), Row::Gap, Row::more('b', "New", vec![Row::line('c', "Folder", "", Do::NewFolder)]), waiting(), Row::Gap, Row::line('d', "Properties", "", Do::Properties)];
        let mut open = Menu::plain(1, Pos2::ZERO, rows);
        open.ground = true;
        let new = Line { text: "Neu".into(), below: vec![line("Ordner", "newfolder"), line("Link", "newlink"), line("Text", ".txt")], ..Line::default() };
        put_in(&ctx, &mut open, &[line("Terminal", "x"), line("", ""), new, line("", ""), line("Properties", "properties")], 9, 3);
        let texts = |rows: &[Row]| {
            rows.iter()
                .map(|r| match r {
                    Row::Line(l) => match &l.text {
                        Words::Ours(t) | Words::Name(t) => t.clone(),
                    },
                    _ => "-".into(),
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(texts(&open.popup.rows), ["Open", "-", "New", "Terminal", "-", "Properties"]);
        let Row::Line(new) = &open.popup.rows[2] else { panic!() };
        assert_eq!(texts(&new.below), ["Folder", "Link", "Text"]);
        assert!(matches!(&new.below[2], Row::Line(l) if l.does == Do::Windows(9, 5, true)));
    }
}
