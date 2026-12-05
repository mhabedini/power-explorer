//! The files of a torrent as a tree, with ticks for those that are wanted.

use super::bar_of;
use crate::files::size_text;
use crate::fluent::{self, Words, line, line_far};
use crate::i18n::farsi;
use crate::media::library;
use crate::media::torrent::Part;
use crate::ui;
use eframe::egui::{self, Rect, ScrollArea, Sense, Ui, Vec2, vec2};
use std::collections::{BTreeMap, HashSet};

const ROW: f32 = 30.0;

/// A line of the tree: a folder with what is in it, or a file.
struct Line {
    depth: usize,
    name: String,
    /// The path of a folder.
    folder: Option<String>,
    files: Vec<usize>,
}

#[derive(Default)]
struct Node {
    folders: BTreeMap<String, Node>,
    files: Vec<usize>,
}

#[derive(Default)]
pub struct Tree {
    /// Folders that are closed.
    closed: HashSet<String>,
}

fn all(node: &Node) -> Vec<usize> {
    node.folders.values().flat_map(all).chain(node.files.iter().copied()).collect()
}

fn unfold(node: &Node, path: &str, depth: usize, parts: &[Part], closed: &HashSet<String>, lines: &mut Vec<Line>) {
    let mut folders: Vec<_> = node.folders.iter().collect();
    folders.sort_by(|a, b| library::natural(a.0, b.0));
    for (name, inner) in folders {
        let path = format!("{path}/{name}");
        lines.push(Line { depth, name: name.clone(), folder: Some(path.clone()), files: all(inner) });
        if !closed.contains(&path) {
            unfold(inner, &path, depth + 1, parts, closed, lines);
        }
    }
    let name = |i: usize| parts[i].path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let mut files: Vec<(usize, String)> = node.files.iter().map(|&i| (i, name(i))).collect();
    files.sort_by(|a, b| library::natural(&a.1, &b.1));
    lines.extend(files.into_iter().map(|(i, name)| Line { depth, name, folder: None, files: vec![i] }));
}

/// What was done to a tree.
#[derive(Default)]
pub struct Touched {
    pub changed: bool,
    /// A film or song to play.
    pub play: Option<usize>,
}

impl Tree {
    fn lines(&self, parts: &[Part]) -> Vec<Line> {
        let mut top = Node::default();
        for (i, part) in parts.iter().enumerate() {
            let mut node = &mut top;
            for folder in part.path.parent().into_iter().flat_map(|p| p.iter()) {
                node = node.folders.entry(folder.to_string_lossy().into_owned()).or_default();
            }
            node.files.push(i);
        }
        let mut lines = Vec::new();
        unfold(&top, "", 0, parts, &self.closed, &mut lines);
        lines
    }

    /// `coming` also shows how far each file is, and offers to play films and songs.
    pub fn show(&mut self, ui: &mut Ui, parts: &[Part], ticks: &mut [bool], coming: bool) -> Touched {
        let p = ui::c();
        let mut touched = Touched::default();
        let lines = self.lines(parts);
        ui.spacing_mut().item_spacing.y = 0.0;
        ScrollArea::vertical().id_salt("tree").auto_shrink(false).show_rows(ui, ROW, lines.len(), |ui, range| {
            for (n, entry) in lines.iter().enumerate().skip(range.start).take(range.len()) {
                let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
                let on = entry.files.iter().filter(|&&i| ticks[i]).count();
                let whole = on == entry.files.len();
                response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, whole, &entry.name));
                if response.hovered() {
                    ui.painter().rect_filled(rect, 4.0, p.ink.gamma_multiply(0.05));
                }
                if response.has_focus() {
                    ui::focus_ring(ui, rect.shrink(1.0));
                }
                let mut start = 6.0 + 20.0 * entry.depth as f32;
                if let Some(folder) = &entry.folder {
                    let shut = self.closed.contains(folder);
                    let arrow = Rect::from_center_size(ui::part(rect, start, 18.0).center(), Vec2::splat(22.0));
                    let turn = ui.interact(arrow, response.id.with("fold"), Sense::click());
                    ui::glyph(ui, arrow.center(), if !shut { '\u{E70D}' } else if farsi() { '\u{E76B}' } else { '\u{E76C}' }, 10.0, p.muted);
                    if turn.clicked() && !self.closed.remove(folder) {
                        self.closed.insert(folder.clone());
                    }
                }
                start += 22.0;
                ui::tick_box(ui, ui::part(rect, start, 18.0).center(), whole, on > 0 && !whole);
                start += 28.0;
                let size: u64 = entry.files.iter().map(|&i| parts[i].size).sum();
                let mut end = 12.0;
                line_far(ui, ui::part(rect, rect.width() - end - 74.0, 74.0).with_min_y(rect.top() + 6.0), &Words::Ours(size_text(size)), 12.5, false, p.muted);
                end += 82.0;
                if coming {
                    let have: u64 = entry.files.iter().map(|&i| if parts[i].done { parts[i].size } else { parts[i].have.min(parts[i].size) }).sum();
                    let share = if size == 0 { 1.0 } else { have as f32 / size as f32 };
                    let cell = ui::part(rect, rect.width() - end - 126.0, 126.0);
                    line(ui, cell.with_min_y(rect.top() + 6.0), &Words::Ours(format!("{}%", (share * 100.0).floor())), 12.5, false, p.muted);
                    let bar = ui::part(cell, 42.0, 78.0);
                    bar_of(ui, Rect::from_center_size(bar.center(), vec2(bar.width(), 4.0)), share, if share >= 1.0 { p.pass } else { p.accent });
                    end += 134.0;
                    if entry.folder.is_none() && library::is_media(&entry.name) {
                        let spot = Rect::from_center_size(ui::part(rect, rect.width() - end - 26.0, 26.0).center(), Vec2::splat(26.0));
                        if fluent::icon_at(ui, spot, response.id.with("play"), '\u{F5B0}', "Play").clicked() {
                            touched.play = Some(entry.files[0]);
                        }
                    }
                    end += 30.0;
                }
                let room = ui::part(rect, start, (rect.width() - start - end - 6.0).max(30.0));
                line(ui, room.with_min_y(rect.top() + 5.0), &Words::Name(entry.name.clone()), 13.5, entry.folder.is_some(), p.ink);
                if response.clicked() {
                    for &i in &entry.files {
                        ticks[i] = !whole;
                    }
                    touched.changed = true;
                }
                let _ = n;
            }
        });
        touched
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_hold_their_files() {
        let part = |path: &str| Part { path: path.into(), size: 1, ..Default::default() };
        let parts = [part("b10.mkv"), part("b2.mkv"), part("sub/a.srt"), part("sub/deep/c.srt")];
        let mut tree = Tree::default();
        let names = |t: &Tree| t.lines(&parts).iter().map(|l| (l.depth, l.name.clone(), l.files.len())).collect::<Vec<_>>();
        let line = |d, n: &str, f| (d, n.to_owned(), f);
        assert_eq!(
            names(&tree),
            [line(0, "sub", 2), line(1, "deep", 1), line(2, "c.srt", 1), line(1, "a.srt", 1), line(0, "b2.mkv", 1), line(0, "b10.mkv", 1)]
        );
        tree.closed.insert("/sub".into());
        assert_eq!(names(&tree), [line(0, "sub", 2), line(0, "b2.mkv", 1), line(0, "b10.mkv", 1)]);
    }
}
