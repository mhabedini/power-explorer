//! What is in an archive, as a list in the preview. Nothing is unpacked for it, and the reading happens in a
//! process of its own, as for the page of archives.

use crate::archives::settings::kept;
use crate::archives::worker::{Outcome, Run, Task};
use crate::archives::{Keys, Listing, Trouble};
use crate::explorer::list::Entry;
use crate::files::size_text;
use crate::fluent::{self, Words, line, line_far, within};
use crate::i18n::{self, tr};
use crate::job::Later;
use crate::pages::archives::look::Look;
use crate::pages::archives::tree::Tree;
use crate::ui;
use eframe::egui::{self, Context, Rect, ScrollArea, Sense, Ui, pos2, vec2};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const ROW: f32 = 28.0;
const HEAD: f32 = 32.0;
const FOOT: f32 = 36.0;
/// Up to this size a stream is read to its end without asking, which takes about a second.
const READ_AT_ONCE: u64 = 64 << 20;

struct Contents {
    tree: Tree,
    files: usize,
    bytes: u64,
    formats: Vec<String>,
    locked: bool,
    /// It opened, though something is wrong with it.
    trouble: Option<Trouble>,
}

#[derive(Default)]
enum State {
    #[default]
    Nothing,
    Waits(Instant),
    /// All of it would have to be read. Somebody has to want that.
    Long,
    Reads(Run),
    Sorts(Later<Option<Contents>>),
    Ready(Box<Contents>),
    /// The names are hidden, too.
    Locked,
    Not(Trouble),
}

#[derive(Default)]
pub struct Inside {
    file: Option<(PathBuf, u64)>,
    state: State,
    /// The folder in the archive, with `\` between the names.
    folder: String,
    /// It was in view since the last [`Inside::end`].
    seen: bool,
}

/// Its names stand between what is packed, so that all of it has to be read.
fn is_stream(name: &str) -> bool {
    let end = crate::viewer::ending(name);
    ["gz", "tgz", "bz2", "tbz", "tbz2", "xz", "txz", "zst", "tzst", "lz4", "tlz4", "br", "lzma", "tlz", "z", "taz"].contains(&end.as_str())
}

/// Off the thread of the window, as there may be a million files.
fn sorted(listing: &Listing) -> Contents {
    let mut tree = Tree::of(listing);
    tree.sort();
    Contents {
        tree,
        files: listing.files(),
        bytes: listing.bytes(),
        formats: listing.formats.clone(),
        locked: listing.password.is_some() || listing.entries.iter().any(|e| e.locked),
        trouble: listing.trouble.clone(),
    }
}

impl Inside {
    pub fn open(&mut self, entry: &Entry) {
        self.seen = true;
        let path = Path::new(&entry.path);
        if self.file.as_ref().is_some_and(|f| f.0 == path && f.1 == entry.time) {
            return;
        }
        let long = is_stream(&entry.name) && entry.size > READ_AT_ONCE;
        let state = if long { State::Long } else { State::Waits(Instant::now()) };
        *self = Self { file: Some((path.to_owned(), entry.time)), state, folder: String::new(), seen: true };
    }

    /// The other process stops when nobody listens any more.
    pub fn close(&mut self) {
        *self = Self::default();
    }

    /// After everything was drawn. What is no longer in view is not read.
    pub fn end(&mut self) {
        if !std::mem::take(&mut self.seen) && self.file.is_some() {
            self.close();
        }
    }

    pub fn is_of(&self, path: &str) -> bool {
        self.file.as_ref().is_some_and(|f| f.0 == Path::new(path))
    }

    /// In words for the user. A number at the end of a name need not mean an archive, so that is not told.
    pub fn trouble(&self) -> Option<Option<String>> {
        let State::Not(trouble) = &self.state else { return None };
        let end = self.file.as_ref().map(|f| crate::viewer::ending(&f.0.to_string_lossy())).unwrap_or_default();
        let guessed = *trouble == Trouble::NotAnArchive && end.bytes().any(|b| b.is_ascii_digit()) && !archives_by_name(&end);
        Some((!guessed).then(|| trouble.text()))
    }

    pub fn facts(&self) -> Vec<(&'static str, String)> {
        let State::Ready(c) = &self.state else { return Vec::new() };
        let mut facts = vec![("Files", i18n::numerals(&c.files.to_string()))];
        if c.bytes > 0 {
            facts.push(("Unpacks to", tr(&size_text(c.bytes))));
        }
        if !c.formats.is_empty() {
            facts.push(("Format", c.formats.join(" + ")));
        }
        if c.locked {
            facts.push(("Password", tr("Yes")));
        }
        facts
    }

    fn tick(&mut self, ctx: &Context, wait: Duration) {
        match &mut self.state {
            State::Waits(since) => match wait.checked_sub(since.elapsed()) {
                Some(rest) if !rest.is_zero() => ctx.request_repaint_after(rest),
                _ => self.read(ctx),
            },
            State::Reads(run) => {
                let (asked, outcome) = run.look(|l| (l.question.is_some(), l.outcome.take()));
                if asked {
                    self.state = State::Locked;
                } else if let Some(outcome) = outcome {
                    self.state = match outcome {
                        Ok(Outcome::Listing(listing)) => {
                            let mut later = Later::default();
                            later.look(ctx, move || Some(sorted(&listing)));
                            State::Sorts(later)
                        }
                        Ok(_) => State::Nothing,
                        Err(Trouble::NeedsPassword | Trouble::WrongPassword) => State::Locked,
                        Err(trouble) => State::Not(trouble),
                    };
                    ctx.request_repaint();
                }
            }
            State::Sorts(later) => {
                if let Some(contents) = later.take() {
                    // An archive with nothing but one folder begins inside it.
                    if let [only] = contents.tree.at("") && only.dir {
                        self.folder = only.path.clone();
                    }
                    self.state = State::Ready(Box::new(contents));
                }
            }
            _ => {}
        }
    }

    fn read(&mut self, ctx: &Context) {
        let Some((path, _)) = &self.file else { return };
        let wake = ctx.clone();
        let task = Task::List { archive: path.clone(), keys: Keys { given: None, saved: kept().passwords() } };
        self.state = State::Reads(Run::start(&task, move || wake.request_repaint()));
    }

    /// The list, and a button below it. True when the archive is to be opened in its page.
    pub fn show(&mut self, ui: &mut Ui, rect: Rect, wait: Duration) -> bool {
        self.tick(ui.ctx(), wait);
        let p = ui::c();
        let mut leave = false;
        let foot = rect.with_min_y(rect.bottom() - FOOT);
        let room = rect.with_max_y(foot.top() - 4.0);
        ui.painter().rect_filled(room, 6.0, ui::mix(p.card, p.ground, 0.5));
        let sign = |ui: &Ui, symbol: char, text: &str| {
            ui::glyph(ui, room.center() - vec2(0.0, 24.0), symbol, 30.0, ui::mix(p.card, p.ink, 0.36));
            ui::centered_in(ui, room.center() + vec2(0.0, 16.0), text, 13.0, p.muted, room.width() - 20.0);
        };
        match &self.state {
            State::Ready(c) if c.files == 0 && c.tree.at("").is_empty() => sign(ui, '\u{E8B7}', "The archive is empty."),
            State::Ready(_) => leave = self.list(ui, room),
            State::Locked => sign(ui, '\u{E72E}', "The archive has a password."),
            State::Long => {
                sign(ui, '\u{E8B7}', "All of it has to be read to know what is in it.");
                let at = Rect::from_center_size(pos2(room.center().x, room.center().y + 62.0), vec2(room.width().min(180.0), 36.0));
                let mut wanted = false;
                within(ui, at, egui::Layout::top_down(egui::Align::Center), |ui| wanted = ui::secondary(ui, "Look inside").clicked());
                if wanted {
                    self.read(ui.ctx());
                }
            }
            State::Waits(_) | State::Reads(_) | State::Sorts(_) => ui::spinner_at(ui, room.center(), 26.0),
            State::Nothing | State::Not(_) => {}
        }
        within(ui, foot, ui::from_far(), |ui| leave |= ui::quiet(ui, Some('\u{E8A7}'), "Open in Archives", "").clicked());
        leave
    }

    fn list(&mut self, ui: &mut Ui, rect: Rect) -> bool {
        let State::Ready(c) = &self.state else { return false };
        let p = ui::c();
        let mut to: Option<String> = None;
        let mut leave = false;
        let head = rect.with_max_y(rect.top() + HEAD).shrink2(vec2(8.0, 0.0));
        let (mut words, mut first) = (head, 0.0);
        if !self.folder.is_empty() {
            let up = Rect::from_center_size(ui::part(head, 0.0, 26.0).center(), vec2(26.0, 26.0));
            if fluent::icon_at(ui, up, ui.scope_id().with("up"), '\u{E74A}', "Up one folder").clicked() {
                to = Some(self.folder.rsplit_once('\\').map_or("", |(above, _)| above).to_owned());
            }
            first = 32.0;
            words = ui::part(head, first, head.width() - first);
        }
        let (text, color) = match &c.trouble {
            Some(trouble) => (Words::Ours(trouble.text()), p.warn),
            None if self.folder.is_empty() => (Words::Ours(count(c.files, c.bytes)), p.muted),
            None => (Words::Name(i18n::own_way(self.folder.rsplit('\\').next().unwrap_or_default())), p.ink),
        };
        line(ui, words.with_min_y(head.top() + 8.0), &text, 13.0, first > 0.0, color);
        ui.painter().hline(rect.x_range(), head.bottom(), egui::Stroke::new(1.0, p.line));

        let nodes = c.tree.at(&self.folder);
        let body = rect.with_min_y(head.bottom() + 1.0).shrink2(vec2(4.0, 2.0));
        if nodes.is_empty() {
            ui::centered(ui, body.center(), "This folder is empty", 13.0, false, p.muted);
        }
        within(ui, body, ui::column(), |ui| {
            ui.set_clip_rect(body.intersect(ui.clip_rect()));
            ui.spacing_mut().item_spacing.y = 0.0;
            ScrollArea::vertical().id_salt(("inside", &self.folder)).auto_shrink(false).show_rows(ui, ROW, nodes.len(), |ui, shown| {
                for node in &nodes[shown] {
                    let (row, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
                    let role = if node.dir { egui::Role::Button } else { egui::Role::ListItem };
                    response.widget_info(|| egui::WidgetInfo::labeled(role, true, &node.name));
                    if response.hovered() || response.has_focus() {
                        ui.painter().rect_filled(row, 4.0, p.ink.gamma_multiply(0.05));
                    }
                    let glyph = if node.dir { '\u{E8B7}' } else { Look::of(&node.name).glyph() };
                    ui::glyph(ui, ui::part(row, 4.0, 20.0).center(), glyph, 14.0, if node.dir { p.warn } else { p.accent });
                    // The bar for scrolling stands over the end of the row.
                    let mut end = row.width() - 12.0;
                    if node.size > 0 || !node.dir {
                        let size = line_far(ui, ui::part(row, end - 80.0, 80.0).with_min_y(row.top() + 7.0), &Words::Ours(size_text(node.size)), 12.0, false, p.muted);
                        end -= size.width() + 8.0;
                    }
                    if node.locked {
                        ui::glyph(ui, ui::part(row, end - 14.0, 14.0).center(), '\u{E72E}', 11.0, p.muted);
                        end -= 18.0;
                    }
                    line(ui, ui::part(row, 30.0, end - 30.0).with_min_y(row.top() + 5.0), &Words::Name(i18n::own_way(&node.name)), 13.0, false, p.ink);
                    if node.dir && response.clicked() {
                        to = Some(node.path.clone());
                    } else if response.double_clicked() {
                        leave = true;
                    }
                }
            });
        });
        if let Some(to) = to {
            self.folder = to;
            ui.ctx().request_repaint();
        }
        leave
    }

    /// The names in the folder that is shown.
    #[cfg(test)]
    pub fn names(&self) -> Option<Vec<&str>> {
        let State::Ready(c) = &self.state else { return None };
        Some(c.tree.at(&self.folder).iter().map(|n| n.name.as_str()).collect())
    }

    #[cfg(test)]
    pub fn is_locked(&self) -> bool {
        matches!(self.state, State::Locked)
    }

    #[cfg(test)]
    pub fn is_long(&self) -> bool {
        matches!(self.state, State::Long)
    }
}

fn archives_by_name(end: &str) -> bool {
    crate::pages::archives::ENDINGS.contains(&end)
}

fn count(files: usize, bytes: u64) -> String {
    let size = size_text(bytes);
    if files == 1 { format!("1 file, {size}") } else { format!("{files} files, {size}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_has_to_be_read_to_its_end_is_known_by_name() {
        assert!(is_stream("a.tar.gz") && is_stream("b.TXZ") && !is_stream("c.zip") && !is_stream("d.7z") && !is_stream("e.tar"));
        assert_eq!((count(1, 2048), count(3, 0)), ("1 file, 2 KB".to_owned(), "3 files, 0 KB".to_owned()));
    }
}
