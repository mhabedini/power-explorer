//! The list of work on archives, with what came of it.

use super::Archives;
use crate::archives::queue::{Row, State, What, desk};
use crate::archives::settings::kept;
use crate::archives::sums::Sums;
use crate::archives::unpack::Report;
use crate::archives::{Trouble, names};
use crate::files::size_text;
use crate::fluent::{self, Words, line, line_far, within};
use crate::i18n::{self, tr};
use crate::pages::downloads::bar_of;
use crate::pages::player::clock;
use crate::{ui, win};
use eframe::egui::{self, Color32, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use std::path::{Path, PathBuf};

pub fn color_of(state: State) -> Color32 {
    let p = ui::c();
    match state {
        State::Done => p.pass,
        State::Failed => p.fail,
        State::Warned | State::Asks => p.warn,
        State::Waits | State::Paused | State::Stopped | State::Stopping => p.muted,
        State::Works => p.accent,
    }
}

fn glyph_of(what: What) -> char {
    match what {
        What::Unpack => '\u{E8DE}',
        What::Make => '\u{E7B8}',
        What::Change => '\u{E70F}',
        What::Convert => '\u{E8AB}',
        What::Repair => '\u{E90F}',
        What::Test => '\u{E9D5}',
        What::Sums => '\u{E8EF}',
    }
}

/// What it does or what came of it, in a few words.
pub fn state_text(row: &Row) -> String {
    match row.state {
        State::Waits => "Waits for its turn".into(),
        State::Works => row.what.name().into(),
        State::Paused => "Paused".into(),
        State::Asks => "It has a question".into(),
        State::Stopping => "Stopping".into(),
        State::Stopped => "Stopped".into(),
        State::Failed => row.trouble.as_ref().map_or_else(|| "It did not work".into(), Trouble::text),
        State::Done if row.what == What::Test => "Everything in it is whole".into(),
        State::Done => row.what.done().into(),
        State::Warned => match &row.report {
            Some(r) if !r.bad.is_empty() => format!("{} files are damaged", r.bad.len()),
            Some(r) if !r.left_out.is_empty() => format!("{} links were left out, as they lead elsewhere", r.left_out.len()),
            _ => row.trouble.as_ref().map(Trouble::text).unwrap_or_default(),
        },
    }
}

/// Numbers of what came of it.
fn result_text(report: &Report) -> String {
    let mut parts = Vec::new();
    if report.files > 0 {
        parts.push(tr(&format!("{} files", report.files)));
    }
    if report.bytes > 0 {
        parts.push(tr(&size_text(report.bytes)));
    }
    if report.skipped > 0 {
        parts.push(tr(&format!("{} skipped", report.skipped)));
    }
    if report.renamed > 0 {
        parts.push(tr(&format!("{} renamed for Windows", report.renamed)));
    }
    parts.join(if i18n::farsi() { "، " } else { ", " })
}

/// "3:12 left" and the speed.
pub fn pace(row: &Row) -> String {
    let speed = row.speed.map(|s| tr(&format!("{}/s", size_text(s as u64))));
    let left = row.left.map(|l| tr(&format!("{} left", clock(l as f64))));
    [speed, left].into_iter().flatten().collect::<Vec<_>>().join(if i18n::farsi() { "، " } else { ", " })
}

/// Pause or go on, and stop. Gives where they begin.
fn controls(ui: &mut Ui, rect: Rect, row: &Row) -> f32 {
    let mut used = 0.0;
    let id = ui.scope_id().with(("work", row.id));
    let mut button = |ui: &mut Ui, symbol, hint: &str| {
        used += 34.0;
        let at = Rect::from_center_size(ui::part(rect, rect.width() - used - 4.0, 32.0).center(), vec2(32.0, 32.0));
        fluent::icon_at(ui, at, id.with(hint), symbol, hint).clicked()
    };
    if button(ui, '\u{E711}', "Stop") {
        desk().stop(row.id);
    }
    match row.state {
        State::Paused if button(ui, '\u{E768}', "Go on") => desk().go_on(row.id),
        State::Works if button(ui, '\u{E769}', "Pause") => desk().pause(row.id),
        _ => {}
    }
    used + 10.0
}

/// One piece of work in a line above an archive. True when the user wants to see the list.
pub fn strip(ui: &mut Ui, rect: Rect, row: &Row) -> bool {
    let p = ui::c();
    let response = ui.interact(rect, ui.scope_id().with(("work strip", row.id)), Sense::click());
    let used = controls(ui, rect, row);
    ui::glyph(ui, ui::part(rect, 14.0, 20.0).center(), glyph_of(row.what), 16.0, color_of(row.state));
    let text = ui::part(rect, 46.0, rect.width() - 46.0 - used);
    let end = line_far(ui, text.with_min_y(rect.top() + 9.0), &Words::Name(pace(row)), 12.5, false, p.muted);
    let room = ui::part(text, 0.0, text.width() - end.width() - 12.0);
    let words = format!("{}: {}", tr(&state_text(row)), i18n::whole(&row.name));
    line(ui, room.with_min_y(rect.top() + 8.0), &Words::Name(words), 13.5, false, p.ink);
    bar_of(ui, Rect::from_min_size(pos2(text.left(), rect.bottom() - 14.0), vec2(text.width(), 4.0)), row.share(), color_of(row.state));
    ui::tip(response.on_hover_cursor(egui::CursorIcon::PointingHand), "Show all work").clicked()
}

impl Archives {
    pub(super) fn tasks(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui::c();
        let rows = desk().rows();
        if rows.is_empty() {
            ui.painter().rect(rect, fluent::ROUND, p.card, Stroke::new(1.0, fluent::edge(0.0)), StrokeKind::Inside);
            ui::glyph(ui, rect.center() - vec2(0.0, 50.0), '\u{E9D5}', 40.0, p.muted);
            ui::centered(ui, rect.center(), "Nothing is being worked on", 18.0, true, p.ink);
            return ui::centered(ui, rect.center() + vec2(0.0, 28.0), "What you pack, unpack or test shows here with its result.", 13.0, false, p.muted);
        }
        let top = Rect::from_min_size(rect.min, vec2(rect.width(), 36.0));
        within(ui, top, super::near_row(), |ui| {
            let open = rows.iter().filter(|r| !r.state.is_over()).count();
            ui::text(ui, &if open > 0 { format!("{open} in progress") } else { "Everything is done".to_owned() }, 16.0, true, p.ink);
            ui.with_layout(ui::from_far(), |ui| {
                if rows.iter().any(|r| r.state.is_over()) && ui::secondary(ui, "Clear the finished ones").clicked() {
                    desk().clear();
                }
                if rows.iter().any(|r| r.state == State::Works) && ui::secondary(ui, "Pause all").clicked() {
                    desk().pause_all();
                } else if rows.iter().any(|r| r.state == State::Paused) && ui::secondary(ui, "Go on with all").clicked() {
                    desk().go_on_all();
                }
            });
        });
        let list = rect.with_min_y(top.bottom() + 8.0);
        within(ui, list, ui::column(), |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            ScrollArea::vertical().id_salt("archive work").auto_shrink(false).show(ui, |ui| {
                ui.set_width(ui.available_width() - 12.0);
                // What runs comes first, then the newest results.
                let (open, over): (Vec<_>, Vec<_>) = rows.iter().partition(|r| !r.state.is_over());
                for row in open.into_iter().chain(over.into_iter().rev()) {
                    if let Some(file) = ui.push_id(row.id, |ui| task(ui, row, false)).inner {
                        let ctx = ui.ctx().clone();
                        self.open(&ctx, &file);
                    }
                }
            });
        });
    }

}

/// One piece of work with its result. In a small window it stays on the list. Gives the archive that
/// the user wants to open.
pub fn task(ui: &mut Ui, row: &Row, small: bool) -> Option<PathBuf> {
    let mut open = None;
    let p = ui::c();
    let frame = egui::Frame::new().fill(p.card).stroke(Stroke::new(1.0, fluent::edge(0.0))).corner_radius(fluent::ROUND).inner_margin(egui::Margin::same(0));
    frame.show(ui, |ui| {
        ui.with_layout(ui::column(), |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 66.0), Sense::hover());
            open = task_line(ui, rect, row, small);
            if let Some(report) = &row.report {
                details(ui, report);
            }
            if !row.sums.is_empty() {
                sums(ui, &row.sums);
            }
            if let Some(password) = row.new_password.as_ref().filter(|_| !small) {
                offer(ui, row, password);
            }
        });
    });
    open
}

fn task_line(ui: &mut Ui, rect: Rect, row: &Row, small: bool) -> Option<PathBuf> {
    let mut open = None;
    let p = ui::c();
    let color = color_of(row.state);
    let badge = Rect::from_center_size(ui::part(rect, 14.0, 36.0).center(), vec2(36.0, 36.0));
    ui.painter().rect_filled(badge, 8.0, ui::mix(p.card, color, 0.16));
    ui::glyph(ui, badge.center(), glyph_of(row.what), 16.0, color);
    let used = if row.state.is_over() {
        let mut used = 0.0;
        let id = ui.scope_id().with("result");
        let mut button = |ui: &mut Ui, symbol, hint: &str| {
            used += 34.0;
            let at = Rect::from_center_size(ui::part(rect, rect.width() - used - 4.0, 32.0).center(), vec2(32.0, 32.0));
            fluent::icon_at(ui, at, id.with(hint), symbol, hint).clicked()
        };
        if !small && button(ui, '\u{E711}', "Remove from the list") {
            desk().remove(row.id);
        }
        let to = row.report.as_ref().map(|r| r.to.clone()).filter(|t| !t.as_os_str().is_empty());
        if let Some(to) = to
            && button(ui, '\u{E838}', "Show in folder")
        {
            show(&to);
        }
        let opens = !small && matches!(row.what, What::Make | What::Convert | What::Repair) && matches!(row.state, State::Done | State::Warned);
        if opens && let Some(file) = row.report.as_ref().map(|r| r.to.clone()).filter(|t| super::is_archive(&t.to_string_lossy())) && button(ui, '\u{E8E5}', "Open the archive") {
            open = Some(file);
        }
        used + 10.0
    } else {
        controls(ui, rect, row)
    };
    let text = ui::part(rect, 64.0, rect.width() - 64.0 - used);
    let going = !row.state.is_over() && row.state != State::Waits;
    let first = text.with_min_y(rect.top() + if going { 8.0 } else { 13.0 });
    let far = if going { pace(row) } else { row.report.as_ref().map(result_text).unwrap_or_default() };
    let end = line_far(ui, first.translate(vec2(0.0, 1.0)), &Words::Name(far), 12.5, false, p.muted);
    line(ui, ui::part(first, 0.0, first.width() - end.width() - 12.0), &Words::Name(i18n::whole(&row.name)), 14.0, true, p.ink);
    let second = text.with_min_y(first.top() + 21.0);
    let quiet = matches!(row.state, State::Works | State::Done | State::Waits | State::Stopped | State::Paused | State::Stopping);
    let said = line(ui, second, &Words::Ours(state_text(row)), 12.5, false, if quiet { p.muted } else { color });
    if going {
        // The file it is at, as far as there is room.
        let used = said.width() + 10.0;
        let share = line_far(ui, second, &Words::Ours(format!("{}%", (row.share() * 100.0).floor())), 12.5, false, p.muted);
        line(ui, ui::part(second, used, (second.width() - used - share.width() - 10.0).max(0.0)), &Words::Name(i18n::whole(&row.at)), 12.5, false, p.muted);
        bar_of(ui, Rect::from_min_size(pos2(text.left(), rect.bottom() - 12.0), vec2(text.width(), 4.0)), row.share(), color);
    }
    open
}

fn show(to: &Path) {
    let to = names::short(to).to_string_lossy().into_owned();
    let _ = crate::explorer::reveal(&to);
}

/// The files that did not come out whole, and what was left out.
fn details(ui: &mut Ui, report: &Report) {
    let p = ui::c();
    const MOST: usize = 6;
    let left = report.left_out.iter().map(|n| (n, "A link that leads out of the folder".to_owned()));
    let all: Vec<(&String, String)> = report.bad.iter().map(|(n, t)| (n, t.text())).chain(left).collect();
    if all.is_empty() {
        return;
    }
    for (name, why) in all.iter().take(MOST) {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
        let text = ui::part(rect, 64.0, rect.width() - 84.0);
        let end = line_far(ui, ui::part(text, text.width() * 0.45, text.width() * 0.55), &Words::Ours(why.clone()), 12.5, false, p.muted);
        line(ui, ui::part(text, 0.0, text.width() - end.width() - 12.0), &Words::Name(i18n::whole(name)), 12.5, false, p.ink);
    }
    ui.horizontal(|ui| {
        ui.add_space(64.0);
        if all.len() > MOST {
            ui::text(ui, &format!("and {} more", all.len() - MOST), 12.5, false, p.muted);
        }
        if ui::quiet(ui, Some('\u{E8C8}'), "Copy the list", "").clicked() {
            win::copy_text(&all.iter().map(|(n, w)| format!("{n}\t{}", tr(w))).collect::<Vec<_>>().join("\r\n"));
        }
    });
    ui.add_space(8.0);
}

fn sums(ui: &mut Ui, all: &[Sums]) {
    let p = ui::c();
    const MOST: usize = 20;
    for one in all.iter().take(MOST) {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
        let row = ui::part(rect, 64.0, rect.width() - 84.0);
        let end = line_far(ui, row, &Words::Ours(size_text(one.size)), 12.5, false, p.muted);
        line(ui, ui::part(row, 0.0, row.width() - end.width() - 12.0), &Words::Name(i18n::whole(&one.name)), 13.0, true, p.ink);
        for (name, sum) in [("CRC-32", &one.crc), ("MD5", &one.md5), ("SHA-1", &one.sha1), ("SHA-256", &one.sha256)] {
            let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::click());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{name} {sum}")));
            let row = ui::part(rect, 64.0, rect.width() - 84.0);
            if response.hovered() {
                ui.painter().rect_filled(row.expand2(vec2(6.0, 0.0)), 4.0, p.subtle);
            }
            line(ui, ui::part(row, 0.0, 70.0), &Words::Name(name.into()), 12.0, false, p.muted);
            line(ui, ui::part(row, 74.0, row.width() - 74.0), &Words::Name(sum.clone()), 12.0, false, p.ink);
            if response.has_focus() {
                ui::focus_ring(ui, row.expand2(vec2(6.0, 0.0)));
            }
            if response.clicked() {
                win::copy_text(sum);
            }
            ui::tip(response, "Click to copy");
        }
        ui.add_space(8.0);
    }
    ui.horizontal(|ui| {
        ui.add_space(64.0);
        if all.len() > MOST {
            ui::text(ui, &format!("and {} more", all.len() - MOST), 12.5, false, p.muted);
        }
        if ui::quiet(ui, Some('\u{E8C8}'), "Copy all", "As lines of SHA-256 and name").clicked() {
            win::copy_text(&all.iter().map(|s| format!("{} *{}", s.sha256, s.name)).collect::<Vec<_>>().join("\r\n"));
        }
    });
    ui.add_space(8.0);
}

/// The password that opened it can be kept.
fn offer(ui: &mut Ui, row: &Row, password: &str) {
    ui.horizontal(|ui| {
        ui.add_space(64.0);
        ui::text(ui, "Save the password for the next time?", 13.0, false, ui::c().ink);
        if ui::secondary(ui, "Save").clicked() {
            kept().save_password(&row.name, password);
            desk().password_is_saved(row.id);
        }
        if ui::secondary(ui, "No").clicked() {
            desk().password_is_saved(row.id);
        }
    });
    ui.add_space(12.0);
}

/// For the picture tour.
pub fn made_up() -> Vec<Row> {
    let row = |id, what, name: &str, state| Row {
        id,
        what,
        name: name.into(),
        path: name.into(),
        state,
        done: 0,
        all: 0,
        at: String::new(),
        speed: None,
        left: None,
        question: None,
        report: None,
        sums: Vec::new(),
        trouble: None,
        new_password: None,
        by_itself: false,
    };
    let report = |files, bytes: u64| Some(Report { to: "C:\\Users".into(), files, bytes, ..Report::default() });
    vec![
        Row { report: report(214, 1_840 << 20), new_password: Some("x".into()), ..row(1, What::Unpack, "Photos of the lake.rar", State::Done) },
        Row { trouble: Some(Trouble::PartMissing("Old letters.7z.002".into())), ..row(2, What::Unpack, "Old letters.7z.001", State::Failed) },
        Row { report: Some(Report { bad: vec![("Album\\Song 4.flac".into(), Trouble::Damaged), ("Album\\Song 5.flac".into(), Trouble::CutOff)], ..report(12, 410 << 20).unwrap_or_default() }), ..row(3, What::Test, "Music collection.zip", State::Warned) },
        Row { done: 620 << 20, all: 1_490 << 20, at: "Garden\\Garden video.mp4".into(), speed: Some(74e6), left: Some(12), ..row(4, What::Make, "Holiday photos.7z", State::Works) },
        Row { done: 30, all: 100, at: "Travel plans.pdf".into(), ..row(5, What::Convert, "Travel.rar", State::Paused) },
        row(6, What::Test, "Travel plans.cbz", State::Waits),
    ]
}
