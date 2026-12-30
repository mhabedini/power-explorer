//! More about one download, below the list.

use super::tree::Tree;
use super::near_row;
use crate::downloads::{self as fetching, Detail, Order, Row, Sum};
use crate::files::size_text;
use crate::fluent::{self, Words, line, within};
use crate::i18n::{self, tr};
use crate::media::torrent::Kept;
use crate::media::web::Access;
use crate::model::Status;
use crate::pages::player::clock;
use crate::widths::Table;
use crate::{ui, win};
use eframe::egui::{self, Color32, CursorIcon, Margin, Rect, ScrollArea, Sense, Shape, Stroke, StrokeKind, TextEdit, Ui, Vec2, pos2, vec2};

const LINK: [&str; 4] = ["Overview", "Connections", "Speed", "Log"];
const TORRENT: [&str; 7] = ["Overview", "Pieces", "Peers", "Files", "Trackers", "Speed", "Log"];

pub struct Details {
    pub open: bool,
    pub tab: usize,
    tall: f32,
    tree: Tree,
    /// What is written in the fields that mend a download.
    address: String,
    user: String,
    password: String,
    tracker: String,
    sum: String,
}

impl Default for Details {
    fn default() -> Self {
        Self {
            open: true,
            tab: 0,
            tall: 286.0,
            tree: Tree::default(),
            address: String::new(),
            user: String::new(),
            password: String::new(),
            tracker: String::new(),
            sum: String::new(),
        }
    }
}

impl Details {
    /// Another download was chosen.
    pub fn wake(&mut self) {
        for field in [&mut self.address, &mut self.user, &mut self.password, &mut self.tracker, &mut self.sum] {
            field.clear();
        }
    }

    /// The list keeps three rows at least.
    pub fn height(&self, room: f32) -> f32 {
        self.tall.clamp(150.0, (room - 200.0).max(150.0))
    }

    pub fn show(&mut self, ui: &mut Ui, rect: Rect, row: &Row, detail: Option<&Detail>, play: &mut Option<String>) {
        let p = ui::c();
        ui.painter().rect(rect, fluent::ROUND, p.card, Stroke::new(1.0, fluent::edge(0.0)), StrokeKind::Inside);
        let edge = Rect::from_min_max(rect.left_top() - vec2(0.0, 7.0), pos2(rect.right(), rect.top() + 3.0));
        let pull = ui.interact(edge, ui.scope_id().with("taller"), Sense::drag());
        if pull.dragged() {
            self.tall = rect.height() - pull.drag_delta().y;
        }
        if pull.hovered() || pull.dragged() {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
        }
        let names: &[&str] = if row.torrent { &TORRENT } else { &LINK };
        self.tab = self.tab.min(names.len() - 1);
        let top = Rect::from_min_size(rect.min + vec2(8.0, 2.0), vec2(rect.width() - 56.0, 40.0));
        let top = if i18n::farsi() { top.translate(vec2(40.0, 0.0)) } else { top };
        within(ui, top, near_row(), |ui| fluent::tabs(ui, names, &mut self.tab));
        let cross = Rect::from_center_size(ui::part(rect, rect.width() - 40.0, 32.0).with_max_y(rect.top() + 44.0).center(), Vec2::splat(32.0));
        if fluent::icon_at(ui, cross, ui.scope_id().with("close details"), '\u{E711}', "Close the details").clicked() {
            self.open = false;
        }
        ui.painter().hline(rect.x_range().shrink(1.0), rect.top() + 43.0, Stroke::new(1.0, p.line));
        let inner = Rect::from_min_max(rect.min + vec2(16.0, 52.0), rect.max - vec2(16.0, 10.0));
        let Some(detail) = detail else {
            return ui::spinner_at(ui, inner.center(), 22.0);
        };
        within(ui, inner, ui::column(), |ui| match names[self.tab] {
            "Overview" => self.overview(ui, row, detail),
            "Connections" => connections(ui, row, detail),
            "Pieces" => pieces(ui, detail),
            "Peers" => peers(ui, detail),
            "Files" => self.files(ui, row, detail, play),
            "Trackers" => self.trackers(ui, row, detail),
            "Speed" => speed(ui, detail, row.torrent),
            _ => log(ui, detail),
        });
    }

    // --- Overview ---

    fn overview(&mut self, ui: &mut Ui, row: &Row, detail: &Detail) {
        ScrollArea::vertical().id_salt("overview").auto_shrink(false).show(ui, |ui| {
            ui.with_layout(ui::column(), |ui| {
                ui.set_width(ui.available_width() - 12.0);
                self.mend(ui, row, detail);
                facts(ui, &facts_of(row, detail));
                self.wishes(ui, row);
            });
        });
    }

    /// What went wrong and what helps.
    fn mend(&mut self, ui: &mut Ui, row: &Row, detail: &Detail) {
        let manager = fetching::manager();
        let id = || row.id.clone();
        if row.right == Some(false) {
            ui::notice(ui, Status::Fail, "The checksum is wrong. The file came damaged, or it is another one than its maker published.");
            if ui::secondary(ui, "Download it anew").clicked() {
                manager.order(Order::StartOver(id()));
            }
        }
        let Some(why) = &row.error else { return };
        ui::notice(ui, Status::Fail, why);
        let has = |words: &str| why.contains(words);
        if has("another file at this link") {
            ui.horizontal(|ui| {
                if ui::primary(ui, "Download the new file").clicked() {
                    manager.order(Order::StartOver(id()));
                }
            });
            return;
        }
        let sign_in = has("a name and a password");
        ui.horizontal(|ui| {
            if ui::primary(ui, "Try again").clicked() {
                manager.order(Order::Resume(vec![id()]));
            }
            if !row.torrent
                && ui::secondary(ui, "Another folder").clicked()
                && let Some(folder) = win::pick_folder("Another folder")
            {
                manager.order(Order::Folder(id(), folder.into()));
            }
        });
        if row.torrent || crate::media::sites::is_site(&row.id) {
            return;
        }
        if sign_in {
            ui.horizontal(|ui| {
                ui.add(field(&mut self.user, "Name", 170.0));
                ui.add(field(&mut self.password, "Password", 170.0).password(true));
                ui.add_enabled_ui(!self.user.trim().is_empty(), |ui| {
                    if ui::secondary(ui, "Sign in").clicked() {
                        let access = Access { user: self.user.trim().into(), password: std::mem::take(&mut self.password), ..Default::default() };
                        manager.order(Order::Access(id(), access));
                    }
                });
            });
        } else {
            ui.horizontal(|ui| {
                ui.add(field(&mut self.address, "A new link to the same file", 360.0));
                let address = self.address.trim().to_owned();
                let good = crate::media::links::is_web(&address) && address != detail.address;
                ui.add_enabled_ui(good, |ui| {
                    if ui::secondary(ui, "Go on from there").clicked() {
                        manager.order(Order::Address(id(), address));
                        self.address.clear();
                    }
                });
            });
            ui::small(ui, "When a link has run out, copy a fresh one from the site. What is here already is kept.");
        }
    }

    /// Settings of this one alone.
    fn wishes(&mut self, ui: &mut Ui, row: &Row) {
        let manager = fetching::manager();
        if row.done && row.torrent {
            return;
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if row.done {
                ui.add(field(&mut self.sum, "Checksum", 330.0));
                let sum = Sum::read(&self.sum);
                ui.add_enabled_ui(sum.is_some(), |ui| {
                    if ui::secondary(ui, "Compare").clicked()
                        && let Some((kind, text)) = sum
                    {
                        manager.order(Order::Check(row.id.clone(), kind, text));
                    }
                });
                return;
            }
            if !row.torrent {
                let mut n = if row.connections == 0 { manager.settings().connections } else { row.connections };
                ui::text(ui, "Connections", 13.0, false, ui::c().muted);
                if ui.add(egui::DragValue::new(&mut n).range(1..=16).speed(0.05)).changed() {
                    manager.order(Order::Connections(row.id.clone(), n));
                }
                ui.add_space(14.0);
            }
            let mut limit = row.limit;
            ui::text(ui, "Limit, KB a second", 13.0, false, ui::c().muted);
            let value = ui.add(egui::DragValue::new(&mut limit).range(0..=1_000_000).speed(16).update_while_editing(false));
            // A torrent has to start anew for it, so not at every point of the way.
            let settled = if row.torrent { value.drag_stopped() || value.lost_focus() } else { value.changed() };
            if row.torrent && value.dragged() {
                ui.data_mut(|d| d.insert_temp(value.id, limit));
            }
            if settled {
                let limit = if row.torrent { ui.data_mut(|d| d.remove_temp(value.id)).unwrap_or(limit) } else { limit };
                if limit != row.limit {
                    manager.order(Order::Limit(row.id.clone(), limit));
                }
            }
            ui::text(ui, "0 is no limit", 12.5, false, ui::c().muted);
        });
    }

    // --- Tabs of a torrent ---

    fn files(&mut self, ui: &mut Ui, row: &Row, detail: &Detail, play: &mut Option<String>) {
        let Some(kept) = &detail.kept else {
            return ui::small(ui, "The files are shown as soon as someone is found who has this torrent.");
        };
        let chosen = kept.chosen();
        let mut ticks: Vec<bool> = (0..kept.parts.len()).map(|i| chosen.binary_search(&i).is_ok()).collect();
        let touched = self.tree.show(ui, &kept.parts, &mut ticks, true);
        // One file at least, or there would be nothing to do.
        if touched.changed && ticks.contains(&true) {
            fetching::manager().order(Order::Wanted(row.id.clone(), (0..ticks.len()).filter(|&i| ticks[i]).collect()));
        }
        if let Some(i) = touched.play {
            *play = Some(kept.link(i));
        }
    }

    fn trackers(&mut self, ui: &mut Ui, row: &Row, detail: &Detail) {
        let p = ui::c();
        let manager = fetching::manager();
        ui.horizontal(|ui| {
            ui.add(field(&mut self.tracker, "Address of a tracker", 330.0));
            let new: Vec<String> = self.tracker.split_whitespace().filter(|t| is_tracker(t)).map(str::to_owned).collect();
            ui.add_enabled_ui(!new.is_empty(), |ui| {
                if ui::secondary(ui, "Add").clicked() {
                    manager.order(Order::Trackers(row.id.clone(), new));
                    self.tracker.clear();
                }
            });
            if ui::tip(ui::secondary(ui, "Ask again"), "Asks all trackers now who has the torrent.").clicked() {
                manager.order(Order::Trackers(row.id.clone(), Vec::new()));
            }
        });
        if detail.trackers.is_empty() {
            return ui::small(ui, "It has no trackers. People are found through others who know the torrent.");
        }
        ui.spacing_mut().item_spacing.y = 2.0;
        ScrollArea::vertical().id_salt("trackers").auto_shrink(false).show(ui, |ui| {
            for tracker in &detail.trackers {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
                line(ui, rect.with_min_y(rect.top() + 4.0), &Words::Name(tracker.clone()), 13.0, false, p.ink);
            }
        });
    }
}

fn field<'a>(text: &'a mut String, hint: &str, width: f32) -> TextEdit<'a> {
    TextEdit::singleline(text).hint_text(tr(hint)).margin(Margin::symmetric(8, 7)).desired_width(width)
}

pub fn is_tracker(text: &str) -> bool {
    ["udp://", "http://", "https://"].iter().any(|s| text.to_ascii_lowercase().strip_prefix(s).is_some_and(|r| !r.is_empty()))
}

fn facts_of(row: &Row, detail: &Detail) -> Vec<(&'static str, Words)> {
    let ours = |t: String| Words::Ours(t);
    let size = row.size.map(size_text);
    let come = match &size {
        Some(size) => format!("{} of {size}", size_text(row.have)),
        None => size_text(row.have),
    };
    let mut list = vec![("State", ours(row.state.name().into())), ("Downloaded", ours(come))];
    if row.torrent {
        list.push(("Speed", ours(format!("{}/s down, {}/s up", size_text(row.down), size_text(row.up)))));
        let ratio = row.sent as f64 / row.size.unwrap_or(0).max(1) as f64;
        list.push(("Sent to others", ours(format!("{}, ratio {ratio:.2}", size_text(row.sent)))));
        list.push(("People", ours(format!("{} connected, {} known", row.people, detail.known.max(row.people)))));
    } else {
        list.push(("Speed", ours(format!("{}/s", size_text(row.down)))));
        list.push(("Connections", ours(detail.lines.len().to_string())));
    }
    if let Some(left) = row.left {
        list.push(("Time left", Words::Name(i18n::numerals(&clock(left as f64)))));
    }
    list.push(("Added", Words::Name(i18n::numerals(&win::local_time(row.added)))));
    if let Some(at) = row.finished {
        list.push(("Finished", Words::Name(i18n::numerals(&win::local_time(at)))));
    }
    list.push(("Folder", Words::Name(i18n::whole(&row.folder.to_string_lossy()))));
    if row.torrent {
        list.push(("Hash", Words::Name(row.id.clone())));
    } else {
        list.push(("Address", Words::Name(detail.address.clone())));
        if !detail.user.is_empty() {
            list.push(("Signed in as", Words::Name(detail.user.clone())));
        }
    }
    if let Some((kind, _)) = &detail.check {
        let text = match row.right {
            Some(true) => "The checksum is right",
            Some(false) => "The checksum is wrong",
            None => "Compared when the file is here",
        };
        list.push((kind.name(), Words::ours(text)));
    }
    list
}

/// Names and values in two columns, or one when it is narrow. The long ones go over the whole width.
fn facts(ui: &mut Ui, list: &[(&'static str, Words)]) {
    let p = ui::c();
    ui.spacing_mut().item_spacing.y = 0.0;
    let two = ui.available_width() > 620.0;
    let is_long = |name: &str| matches!(name, "Folder" | "Hash" | "Address");
    let mut at = 0;
    while at < list.len() {
        let pair = if two && !is_long(list[at].0) && list.get(at + 1).is_some_and(|n| !is_long(n.0)) { 2 } else { 1 };
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
        for (n, (name, value)) in list[at..at + pair].iter().enumerate() {
            let width = if two && !is_long(name) { rect.width() / 2.0 } else { rect.width() };
            let cell = ui::part(rect, n as f32 * width, width).with_min_y(rect.top() + 4.0);
            line(ui, ui::part(cell, 0.0, 118.0), &Words::ours(*name), 13.0, false, p.muted);
            let room = ui::part(cell, 124.0, width - 134.0);
            let shown = line(ui, room, value, 13.0, false, p.ink);
            if let Words::Name(text) = value
                && is_long(name)
            {
                let response = ui.interact(shown, ui.scope_id().with(name), Sense::click());
                if response.clicked() {
                    win::copy_text(text);
                }
                ui::tip(response.on_hover_cursor(CursorIcon::PointingHand), "Click to copy");
            }
        }
        at += pair;
    }
}

// --- Maps ---

/// A field of a map.
#[derive(Clone, Copy, PartialEq)]
struct Spot {
    /// How much of it is here, 0 to 1.
    share: f32,
    wanted: bool,
    coming: bool,
}

/// How many fields a map has room for.
fn room_for(rect: Rect) -> (usize, usize) {
    let (columns, rows) = (((rect.width() + 2.0) / CELL).floor(), ((rect.height() + 2.0) / CELL).floor());
    (columns.max(1.0) as usize, rows.max(1.0) as usize)
}

const CELL: f32 = 13.0;

/// Draws the fields row by row, from left to right as all progress. Gives the one that is pointed at.
fn map(ui: &mut Ui, rect: Rect, spots: &[Spot]) -> Option<usize> {
    let p = ui::c();
    let (columns, _) = room_for(rect);
    let response = ui.interact(rect, ui.scope_id().with("map"), Sense::hover());
    let place = |i: usize| {
        let row = Rect::from_min_size(rect.min + vec2(0.0, (i / columns) as f32 * CELL), vec2(rect.width(), CELL - 2.0));
        ui::filled(row, CELL - 2.0).translate(vec2((i % columns) as f32 * CELL, 0.0))
    };
    let empty = ui::mix(p.card, p.ink, 0.15);
    for (i, spot) in spots.iter().enumerate() {
        let cell = place(i);
        let color = match spot {
            Spot { wanted: false, share, .. } if *share < 1.0 => {
                ui.painter().rect_stroke(cell, 2.0, Stroke::new(1.0, ui::mix(p.card, p.ink, 0.15)), StrokeKind::Inside);
                continue;
            }
            // Coming now has a frame too, so that it is not told by colour alone.
            Spot { coming: true, share, .. } => ui::mix(empty, p.accent, 0.35 + 0.65 * share),
            Spot { share, .. } => ui::mix(empty, p.accent, *share),
        };
        ui.painter().rect_filled(cell, 2.0, color);
        if spot.coming {
            ui.painter().rect_stroke(cell, 2.0, Stroke::new(1.5, p.ink), StrokeKind::Inside);
        }
    }
    let at = response.hover_pos()?;
    let i = (0..spots.len()).find(|&i| place(i).expand(1.0).contains(at))?;
    ui.painter().rect_stroke(place(i).expand(1.0), 3.0, Stroke::new(2.0, p.ink), StrokeKind::Outside);
    Some(i)
}

fn legend(ui: &mut Ui, unwanted: bool) {
    let p = ui::c();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let empty = ui::mix(p.card, p.ink, 0.15);
        let list = [("Here", p.accent, None), ("Coming now", ui::mix(empty, p.accent, 0.5), Some(p.ink)), ("Not here yet", empty, None), ("Not wanted", Color32::TRANSPARENT, Some(empty))];
        for (name, fill, line) in list.into_iter().take(if unwanted { 4 } else { 3 }) {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(11.0), Sense::hover());
            ui.painter().rect(rect, 2.0, fill, line.map_or(Stroke::NONE, |c| Stroke::new(1.5, c)), StrokeKind::Inside);
            ui::text(ui, name, 12.5, false, p.muted);
            ui.add_space(10.0);
        }
    });
}

fn map_tip(ui: &Ui, text: String) {
    let id = ui.scope_id().with("map tip");
    egui::Tooltip::always_open(ui.ctx().clone(), ui.layer_id(), id, egui::PopupAnchor::Pointer).show(|ui| {
        ui.set_max_width(360.0);
        ui::label(ui, &text);
    });
}

/// How much of `from..to` is in the stretches.
fn share_of(have: &[(u64, u64)], from: u64, to: u64) -> f32 {
    let begin = have.partition_point(|r| r.1 <= from);
    let here: u64 = have[begin..].iter().take_while(|r| r.0 < to).map(|r| r.1.min(to) - r.0.max(from)).sum();
    here as f32 / (to - from).max(1) as f32
}

fn connections(ui: &mut Ui, row: &Row, detail: &Detail) {
    let p = ui::c();
    let Some(size) = row.size.filter(|s| *s > 0 && !row.stream) else {
        return ui::small(ui, "The site does not tell the size of this file, so there is no map of it.");
    };
    legend(ui, false);
    let lines = detail.lines.len().min(16);
    let below = if lines > 0 { (lines.div_ceil(2) as f32 * 24.0 + 6.0).min(ui.available_height() * 0.5) } else { 0.0 };
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), (ui.available_height() - below - 8.0).max(30.0)), Sense::hover());
    let (columns, rows) = room_for(rect);
    let count = ((columns * rows) as u64).min(size.div_ceil(16 << 10)).max(1);
    let place = |i: u64| (i as u128 * size as u128 / count as u128) as u64;
    let spots: Vec<Spot> = (0..count)
        .map(|i| {
            let (from, to) = (place(i), place(i + 1));
            let coming = !row.done && detail.lines.iter().any(|l| l.at >= from && l.at < to && l.at < l.to);
            Spot { share: share_of(&detail.have, from, to), wanted: true, coming }
        })
        .collect();
    if let Some(i) = map(ui, rect, &spots) {
        let (from, to) = (place(i as u64), place(i as u64 + 1));
        map_tip(ui, format!("{} to {}: {}% here", size_text(from), size_text(to), (spots[i].share * 100.0).floor()));
    }
    ScrollArea::vertical().id_salt("lines").auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for (n, pair) in detail.lines.chunks(2).enumerate() {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
            for (m, l) in pair.iter().enumerate() {
                let cell = ui::part(rect, m as f32 * rect.width() / 2.0, rect.width() / 2.0 - 16.0);
                let text = cell.with_min_y(rect.top() + 4.0);
                line(ui, ui::part(text, 0.0, 110.0), &Words::Ours(format!("Connection {}", n * 2 + m + 1)), 12.5, false, p.muted);
                let share = (l.at - l.from) as f32 / (l.to - l.from).max(1) as f32;
                let bar = ui::part(cell, 114.0, (cell.width() - 114.0 - 120.0).max(20.0));
                super::bar_of(ui, Rect::from_center_size(bar.center(), vec2(bar.width(), 5.0)), share.min(1.0), p.accent);
                line(ui, ui::part(text, cell.width() - 112.0, 112.0), &Words::Ours(format!("{}/s", size_text(l.speed))), 12.5, false, p.ink);
            }
        }
    });
}

/// The files that a stretch of a torrent belongs to.
fn files_at(kept: &Kept, from: u64, to: u64) -> Vec<usize> {
    let mut start = 0;
    let mut found = Vec::new();
    for (i, part) in kept.parts.iter().enumerate() {
        if start < to && start + part.size > from && part.size > 0 {
            found.push(i);
        }
        start += part.size;
    }
    found
}

fn pieces(ui: &mut Ui, detail: &Detail) {
    let (Some(kept), Some(pieces)) = (&detail.kept, &detail.pieces) else {
        return ui::small(ui, "The pieces are shown while the torrent runs, or once it has run since the program was started.");
    };
    let p = ui::c();
    let here = pieces.have.iter().filter(|h| **h).count();
    let chosen = kept.chosen();
    let partial = chosen.len() < kept.parts.len();
    ui.horizontal(|ui| {
        legend(ui, partial);
        ui::text(ui, &format!("{here} of {} pieces, {} each", pieces.have.len(), size_text(pieces.size)), 12.5, false, p.muted);
    });
    let (rect, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
    let (columns, rows) = room_for(rect);
    let total = pieces.have.len().max(1);
    let count = (columns * rows).min(total);
    let range = |i: usize| i * total / count..(i + 1) * total / count;
    // Files that are wanted, as stretches.
    let mut start = 0;
    let mut wanted: Vec<(u64, u64)> = Vec::new();
    for (i, part) in kept.parts.iter().enumerate() {
        if chosen.binary_search(&i).is_ok() {
            match wanted.last_mut() {
                Some(last) if last.1 == start => last.1 += part.size,
                _ => wanted.push((start, start + part.size)),
            }
        }
        start += part.size;
    }
    let spots: Vec<Spot> = (0..count)
        .map(|i| {
            let r = range(i);
            let here = pieces.have[r.clone()].iter().filter(|h| **h).count();
            let (from, to) = (r.start as u64 * pieces.size, (r.end as u64 * pieces.size).min(start.max(1)));
            Spot { share: here as f32 / r.len().max(1) as f32, wanted: share_of(&wanted, from, to.max(from + 1)) > 0.0, coming: false }
        })
        .collect();
    if let Some(i) = map(ui, rect, &spots) {
        let r = range(i);
        let files = files_at(kept, r.start as u64 * pieces.size, r.end as u64 * pieces.size);
        let mut text = if r.len() == 1 { tr(&format!("Piece {}", r.start + 1)) } else { tr(&format!("Pieces {} to {}", r.start + 1, r.end)) };
        for &f in files.iter().take(3) {
            text += "\n";
            text += &i18n::whole(&kept.parts[f].path.to_string_lossy());
        }
        map_tip(ui, text);
    }
}

fn peers(ui: &mut Ui, detail: &Detail) {
    let p = ui::c();
    if detail.peers.is_empty() {
        return ui::small(ui, "Nobody is connected at the moment.");
    }
    let width = ui.available_width() - 14.0;
    // Address, program, way, down and up a second, and both in all.
    let wide = width > 760.0;
    let mut columns = vec![("Address", 0.0), ("Program", 0.0), ("Way", 56.0), ("Down", 92.0), ("Up", 92.0)];
    if wide {
        columns.extend([("Received", 92.0), ("Sent", 92.0)]);
    }
    let rest = width - columns.iter().map(|c| c.1).sum::<f32>();
    columns[1].1 = rest * 0.46;
    const TABLE: Table = Table { name: "peers", first: 100.0 };
    let wide = TABLE.wide(&columns[1..], width);
    columns[0].1 = width - wide.iter().sum::<f32>();
    columns[1..].iter_mut().zip(wide).for_each(|(c, wide)| c.1 = wide);
    let cells = |ui: &Ui, rect: Rect, texts: &[Words], size: f32, color: Color32| {
        let mut start = 0.0;
        for (text, (_, width)) in texts.iter().zip(&columns) {
            line(ui, ui::part(rect, start, width - 10.0).with_min_y(rect.top() + 4.0), text, size, false, color);
            start += width;
        }
    };
    let (head, _) = ui.allocate_exact_size(vec2(width, 24.0), Sense::hover());
    cells(ui, head, &columns.iter().map(|c| Words::ours(c.0)).collect::<Vec<_>>(), 12.5, p.muted);
    TABLE.handles(ui, head.with_max_y(head.bottom() + 6.0).with_min_y(head.top() - 6.0), columns[0].1, &columns[1..]);
    ui.spacing_mut().item_spacing.y = 0.0;
    ScrollArea::vertical().id_salt("peers").auto_shrink(false).show_rows(ui, 26.0, detail.peers.len(), |ui, range| {
        for (peer, down, up) in &detail.peers[range] {
            let (rect, response) = ui.allocate_exact_size(vec2(width, 26.0), Sense::click());
            if response.hovered() {
                ui.painter().rect_filled(rect, 4.0, p.ink.gamma_multiply(0.05));
            }
            let rate = |n: u64| Words::Ours(if n > 0 { format!("{}/s", size_text(n)) } else { String::new() });
            let texts = [
                Words::Name(peer.address.clone()),
                Words::Name(peer.program.clone()),
                Words::Name(peer.way.to_owned()),
                rate(*down),
                rate(*up),
                Words::Ours(size_text(peer.down)),
                Words::Ours(size_text(peer.up)),
            ];
            cells(ui, rect, &texts, 13.0, p.ink);
            response.context_menu(|ui| {
                ui.set_width(220.0);
                if fluent::item(ui, Some('\u{E8C8}'), &Words::ours("Copy the address")) {
                    win::copy_text(&peer.address);
                    ui.close();
                }
                if fluent::item(ui, Some('\u{E8C8}'), &Words::ours("Copy all addresses")) {
                    win::copy_text(&detail.peers.iter().map(|p| p.0.address.as_str()).collect::<Vec<_>>().join("\r\n"));
                    ui.close();
                }
            });
        }
    });
}

// --- Speed and log ---

fn speed(ui: &mut Ui, detail: &Detail, torrent: bool) {
    let p = ui::c();
    let peak = detail.past.iter().map(|s| s.0.max(s.1)).max().unwrap_or(0);
    if detail.past.len() < 2 || peak == 0 {
        return ui::small(ui, "The speed of the last five minutes is drawn here while it runs.");
    }
    // Down is filled and whole, up is a dashed line, so they differ without colour.
    let up_color = p.warn;
    ui.horizontal(|ui| {
        for (name, color, on) in [("Down", p.accent, true), ("Up", up_color, torrent)] {
            if !on {
                continue;
            }
            let (rect, _) = ui.allocate_exact_size(vec2(18.0, 12.0), Sense::hover());
            let line = [rect.left_center(), rect.right_center()];
            if name == "Down" {
                ui.painter().line_segment(line, Stroke::new(2.5, color));
            } else {
                ui.painter().extend(Shape::dashed_line(&line, Stroke::new(2.5, color), 5.0, 3.0));
            }
            ui::text(ui, name, 12.5, false, p.muted);
            ui.add_space(8.0);
        }
        ui::text(ui, &format!("Highest: {}/s", size_text(peak)), 12.5, false, p.muted);
    });
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), (ui.available_height() - 4.0).max(40.0)), Sense::hover());
    let plot = rect.shrink2(vec2(2.0, 4.0));
    for part in 0..=2 {
        ui.painter().hline(plot.x_range(), plot.top() + plot.height() * part as f32 / 2.0, Stroke::new(1.0, p.line));
    }
    // Now is always at the far right, as on a clock's strip.
    let seconds = detail.past.len().max(60) as f32;
    let x = |i: usize| plot.right() - (detail.past.len() - 1 - i) as f32 / (seconds - 1.0) * plot.width();
    let y = |v: u64| plot.bottom() - plot.height() * (v as f32 / peak as f32) * 0.96;
    let down: Vec<_> = detail.past.iter().enumerate().map(|(i, s)| pos2(x(i), y(s.0))).collect();
    let mut area = egui::Mesh::default();
    for (i, at) in down.iter().enumerate() {
        area.colored_vertex(*at, p.accent.gamma_multiply(0.2));
        area.colored_vertex(pos2(at.x, plot.bottom()), p.accent.gamma_multiply(0.03));
        if i > 0 {
            let n = i as u32 * 2;
            area.add_triangle(n - 2, n - 1, n);
            area.add_triangle(n - 1, n, n + 1);
        }
    }
    ui.painter().add(area);
    ui.painter().add(Shape::line(down, Stroke::new(2.0, p.accent)));
    if torrent {
        let up: Vec<_> = detail.past.iter().enumerate().map(|(i, s)| pos2(x(i), y(s.1))).collect();
        ui.painter().extend(Shape::dashed_line(&up, Stroke::new(2.0, up_color), 6.0, 4.0));
    }
    if let Some(at) = response.hover_pos() {
        let i = (0..detail.past.len()).min_by(|&a, &b| (x(a) - at.x).abs().total_cmp(&(x(b) - at.x).abs())).unwrap_or(0);
        ui.painter().vline(x(i), plot.y_range(), Stroke::new(1.0, p.muted));
        let (down, up) = detail.past[i];
        let ago = detail.past.len() - 1 - i;
        let mut text = tr(&format!("{ago} seconds ago: {}/s down", size_text(down)));
        if torrent {
            text += "\n";
            text += &tr(&format!("{}/s up", size_text(up)));
        }
        map_tip(ui, text);
    }
}

fn log(ui: &mut Ui, detail: &Detail) {
    let p = ui::c();
    ui.spacing_mut().item_spacing.y = 0.0;
    // The newest first.
    ScrollArea::vertical().id_salt("log").auto_shrink(false).show(ui, |ui| {
        for (at, what) in detail.log.iter().rev() {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
            let text = rect.with_min_y(rect.top() + 4.0);
            line(ui, ui::part(text, 0.0, 140.0), &Words::Name(i18n::numerals(&win::local_time(*at))), 12.5, false, p.muted);
            line(ui, ui::part(text, 150.0, rect.width() - 160.0), &Words::ours(what), 13.0, false, p.ink);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::torrent::Part;

    #[test]
    fn shares_of_a_stretch() {
        let have = [(0, 10), (20, 30)];
        assert_eq!(share_of(&have, 0, 10), 1.0);
        assert_eq!(share_of(&have, 5, 25), 0.5);
        assert_eq!(share_of(&have, 10, 20), 0.0);
        assert_eq!(share_of(&[], 0, 10), 0.0);
    }

    #[test]
    fn pieces_know_their_files() {
        let part = |size| Part { path: "x".into(), size, ..Default::default() };
        let kept = Kept { parts: vec![part(10), part(0), part(5), part(20)], ..Default::default() };
        assert_eq!(files_at(&kept, 0, 10), [0]);
        assert_eq!(files_at(&kept, 8, 16), [0, 2, 3]);
        assert_eq!(files_at(&kept, 15, 100), [3]);
    }

    #[test]
    fn trackers_have_a_way() {
        assert!(is_tracker("udp://a.example:80") && is_tracker("HTTPS://a.example/announce"));
        assert!(!is_tracker("a.example") && !is_tracker("udp://") && !is_tracker("ftp://a"));
    }
}
