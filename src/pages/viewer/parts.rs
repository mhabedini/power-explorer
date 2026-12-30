//! What the views of pages, texts and tables have in common: the bar to find words, the ones to scroll, and small notes.

use super::find::Find;
use crate::i18n::{self, numerals, tr};
use crate::{fluent, ui};
use eframe::egui::epaint::Shadow;
use eframe::egui::{Color32, Id, Key, Margin, Pos2, Rect, Sense, Stroke, StrokeKind, TextEdit, Ui, Vec2, pos2, vec2};
use std::time::{Duration, Instant};

/// What was pressed in it.
#[derive(Default)]
pub struct Pressed {
    pub close: bool,
    /// To the next one, or to the one before.
    pub step: Option<bool>,
}

/// `covered` is what lies over the upper edge, and `count` tells how many there are.
pub fn find_bar(ui: &mut Ui, rect: Rect, covered: f32, id: Id, find: &mut Find, count: Option<String>) -> Pressed {
    let mut pressed = Pressed::default();
    if !find.open {
        return pressed;
    }
    let p = ui::c();
    let wide = (rect.width() - 30.0).clamp(150.0, 400.0);
    let place = ui::part(rect, rect.width() - wide - 22.0, wide);
    let place = Rect::from_min_size(pos2(place.left(), rect.top() + covered + 8.0), vec2(wide, 46.0));
    // What is below does not feel what is done here.
    ui.interact(place, id.with("bar"), Sense::click_and_drag());
    ui.painter().add(Shadow { offset: [0, 3], blur: 14, spread: 0, color: Color32::from_black_alpha(70) }.as_shape(place, fluent::ROUND));
    ui.painter().rect(place, fluent::ROUND, p.card, Stroke::new(1.0, p.card_line), StrokeKind::Inside);
    fluent::within(ui, place.shrink2(vec2(5.0, 5.0)), ui::from_far(), |ui| {
        ui.spacing_mut().item_spacing.x = 1.0;
        pressed.close = fluent::icon_button(ui, '\u{E711}', "Close (Esc)", false).clicked();
        if fluent::icon_button(ui, '\u{E70D}', "The next one (Enter)", false).clicked() {
            pressed.step = Some(true);
        }
        if fluent::icon_button(ui, '\u{E70E}', "The one before (Shift+Enter)", false).clicked() {
            pressed.step = Some(false);
        }
        if let Some(count) = count.filter(|c| !c.is_empty()) {
            ui.add_space(4.0);
            ui::text(ui, &count, 12.5, false, p.muted);
            ui.add_space(4.0);
        }
        let near = eframe::egui::Align2([ui::near(), eframe::egui::Align::Center]);
        let field = TextEdit::singleline(&mut find.typed).id(id).hint_text(tr("Find in this file")).align(near).margin(Margin::symmetric(8, 7)).desired_width((ui.available_width() - 5.0).max(40.0));
        let response = ui.add(field);
        if std::mem::take(&mut find.focus) {
            response.request_focus();
        }
        if response.lost_focus() {
            let (enter, escape, back) = ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape), i.modifiers.shift));
            pressed.close |= escape;
            if enter {
                pressed.step = Some(!back);
                response.request_focus();
            }
        }
    });
    if pressed.close {
        find.close();
        pressed.step = None;
    }
    pressed
}

/// A thin bar along an edge. `part` of all is in view, and `at` is how far it stands, both of 1. Returns the place it is pulled
/// to. `held` belongs to it alone.
pub fn scroll_bar(ui: &mut Ui, track: Rect, id: Id, held: &mut Option<f32>, part: f32, at: f32) -> Option<f32> {
    let upright = track.height() > track.width();
    let response = ui.interact(track, id, Sense::click_and_drag());
    let along = |p: Pos2| if upright { p.y } else { p.x };
    let (from, room) = (along(track.min), if upright { track.height() } else { track.width() });
    let long = (part * room).clamp(32.0f32.min(room), room);
    let way = (room - long).max(0.0);
    let start = from + at.clamp(0.0, 1.0) * way;
    let mut to = None;
    if let Some(pointer) = response.interact_pointer_pos().filter(|_| response.is_pointer_button_down_on()) {
        let pointer = along(pointer);
        // Beside the handle, its middle goes there.
        let hold = *held.get_or_insert(if (start..start + long).contains(&pointer) { pointer - start } else { long / 2.0 });
        to = Some(((pointer - hold - from) / way.max(1.0)).clamp(0.0, 1.0));
        ui.ctx().request_repaint();
    } else {
        *held = None;
    }
    let lit = ui.ctx().animate_bool(response.id, response.hovered() || held.is_some());
    let thin = 3.0 + 4.0 * lit;
    let handle = if upright {
        Rect::from_min_size(pos2(track.right() - 3.0 - thin, start), vec2(thin, long))
    } else {
        Rect::from_min_size(pos2(start, track.bottom() - 3.0 - thin), vec2(long, thin))
    };
    ui.painter().rect_filled(handle, thin / 2.0, ui::c().ink.gamma_multiply(0.35 + 0.2 * lit));
    to
}

fn digit(c: char) -> Option<char> {
    let of = |zero: char| char::from_digit(c as u32 - zero as u32, 10);
    match c {
        '0'..='9' => Some(c),
        '۰'..='۹' => of('۰'),
        '٠'..='٩' => of('٠'),
        _ => None,
    }
}

/// The number of what is in view, which can be typed in, and how many there are. Returns the one to go to.
#[expect(clippy::too_many_arguments)]
pub fn number_field(ui: &mut Ui, id: Id, typed: &mut String, focus: &mut bool, here: u32, of: &str, hint: &str, wide: f32) -> Option<u32> {
    let typing = ui.ctx().memory(|m| m.has_focus(id));
    ui::text(ui, of, 13.0, false, ui::c().ink);
    let now = numerals(&here.to_string());
    let mut shown = if typing { typed.clone() } else { now.clone() };
    let field = TextEdit::singleline(&mut shown).id(id).hint_text(now).align(eframe::egui::Align2::CENTER_CENTER).margin(Margin::symmetric(4, 6)).desired_width(wide);
    let response = ui::tip(ui.add(field), hint);
    if std::mem::take(focus) {
        response.request_focus();
    }
    if !typing {
        typed.clear();
        return None;
    }
    *typed = shown;
    let done = response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    done.then(|| typed.chars().filter_map(digit).collect::<String>().parse().ok()).flatten()
}

/// Where it stands, beside the bar while that is held.
pub fn scroll_label(ui: &Ui, rect: Rect, y: f32, label: &str) {
    let (g, rtl) = ui::as_is_galley(ui, label, 13.0, false, Color32::WHITE, 200.0);
    let field = Rect::from_center_size(pos2(rect.right() - 14.0 - g.size().x / 2.0 - 20.0, y.clamp(rect.top() + 16.0, rect.bottom() - 16.0)), g.size());
    ui.painter().rect_filled(field.expand2(vec2(10.0, 6.0)), 6.0, Color32::from_black_alpha(200));
    ui::draw_as_is(ui, field, (g, rtl));
}

/// Where a link leads, or what was done, in small letters at the lower edge.
pub fn tell(ui: &Ui, rect: Rect, leads: Option<String>, said: &mut Option<(String, Instant)>) {
    const LONG: Duration = Duration::from_secs(3);
    if let Some((_, since)) = said {
        if since.elapsed() > LONG { *said = None } else { ui.ctx().request_repaint_after(LONG) }
    }
    let (text, middle) = match (&leads, said) {
        (Some(leads), _) => (leads.clone(), false),
        (None, Some((said, _))) => (tr(said), true),
        _ => return,
    };
    let (g, rtl) = ui::as_is_galley(ui, &text, 13.0, false, Color32::WHITE, (rect.width() - 50.0).max(60.0));
    let wide = g.size().x;
    let x = match middle {
        true => rect.center().x - wide / 2.0,
        false if i18n::rtl() => rect.right() - wide - 26.0,
        false => rect.left() + 18.0,
    };
    let field = Rect::from_min_size(pos2(x, rect.bottom() - g.size().y - 18.0), g.size());
    ui.painter().rect_filled(field.expand2(vec2(10.0, 7.0)), 6.0, Color32::from_black_alpha(205));
    ui::draw_as_is(ui, field, (g, rtl));
}

/// While it is being opened, or why that is not possible.
/// Said where a link would lead out of the pane of Windows.
pub const STAYS: &str = "Open the file to use this link. It does not work in the preview.";

pub fn not_yet(ui: &mut Ui, rect: Rect, trouble: Option<&str>, since: Option<Instant>) {
    let p = ui::c();
    const STAY: Duration = Duration::from_millis(300);
    match trouble {
        Some(why) => {
            ui::glyph(ui, rect.center() - vec2(0.0, 34.0), '\u{E7BA}', 30.0, p.muted);
            ui::centered_in(ui, rect.center() + vec2(0.0, 18.0), why, 13.5, p.ink, (rect.width() - 24.0).min(420.0));
        }
        None if since.is_some_and(|s| s.elapsed() > STAY) => ui::spinner_at(ui, rect.center(), 28.0),
        None => ui.ctx().request_repaint_after(STAY),
    }
}

/// How far a wheel or a finger moved over it, and how much larger it is to be.
pub fn moved(ui: &Ui, response: &eframe::egui::Response) -> (Vec2, f32) {
    let over = response.contains_pointer() && !eframe::egui::Popup::is_any_open(ui.ctx());
    if !over {
        return (Vec2::ZERO, 1.0);
    }
    let (pinch, turned, touched) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta(), i.any_touches()));
    let by = if pinch != 1.0 { Vec2::ZERO } else { turned } + if touched && response.dragged() { response.drag_delta() } else { Vec2::ZERO };
    (by, pinch)
}
