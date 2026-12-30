//! Shapes of Windows 11 that the launcher and the players share: tabs, symbol buttons, menus,
//! pictures cut to a frame, and lines of text that are shortened to fit.

use crate::i18n::{rtl, tr};
use crate::icons::{self, Icon};
use crate::prefs::Language;
use crate::ui::{self, c, glyph, part};
use eframe::egui::{
    self, Color32, CursorIcon, Galley, Mesh, Rect, Response, Sense, Shadow, Stroke, StrokeKind, TextureHandle, Ui,
    UiBuilder, Vec2, pos2, vec2,
};
use std::sync::Arc;

/// The corners of cards and pictures.
pub const ROUND: f32 = 8.0;

// --- Text ---

/// Words of the program, which are translated, or the name of a song, film or person, which is not.
#[derive(Clone, Debug, PartialEq)]
pub enum Words {
    Ours(String),
    Name(String),
}

impl Words {
    pub fn ours(text: impl Into<String>) -> Self {
        Words::Ours(text.into())
    }

    pub fn is_empty(&self) -> bool {
        matches!(self, Words::Ours(t) | Words::Name(t) if t.is_empty())
    }
}

type Laid = (Arc<Galley>, bool);

/// One line, cut with an ellipsis where it does not fit.
pub fn fitted(ui: &Ui, text: &Words, size: f32, strong: bool, color: Color32, width: f32) -> Laid {
    let ours = matches!(text, Words::Ours(_));
    let text = match text {
        Words::Ours(t) => tr(t),
        Words::Name(t) => t.clone(),
    };
    let lay = |t: &str| ui::as_is_galley(ui, t, size, strong, color, f32::INFINITY);
    let whole = lay(&text);
    if whole.0.size().x <= width {
        return whole;
    }
    if ours {
        crate::i18n::note_cut(&text);
    }
    shortened(&text, width, lay)
}

/// As much of the beginning as there is room for.
fn shortened(text: &str, width: f32, lay: impl Fn(&str) -> Laid) -> Laid {
    let chars: Vec<char> = text.chars().collect();
    let cut = |n: usize| lay(&(chars[..n].iter().collect::<String>().trim_end().to_owned() + "…"));
    let (mut low, mut high) = (0, chars.len());
    while low < high {
        let middle = (low + high).div_ceil(2);
        if cut(middle).0.size().x <= width { low = middle } else { high = middle - 1 }
    }
    cut(low)
}

/// Draws one line at the reading side of `rect`, from its top. Returns where it went.
pub fn line(ui: &Ui, rect: Rect, text: &Words, size: f32, strong: bool, color: Color32) -> Rect {
    let laid = fitted(ui, text, size, strong, color, rect.width());
    let at = Rect::from_min_size(part(rect, 0.0, laid.0.size().x).min, laid.0.size());
    ui::draw_as_is(ui, at, laid);
    at
}

/// As [`line`], in the direction of the text itself: for what somebody wrote.
pub fn line_written(ui: &Ui, rect: Rect, text: &str, size: f32, color: Color32) -> Rect {
    let lay = |t: &str| ui::own_way_galley(ui, t, size, false, color, f32::INFINITY);
    let whole = lay(text);
    let laid = if whole.0.size().x <= rect.width() { whole } else { shortened(text, rect.width(), lay) };
    let at = Rect::from_min_size(part(rect, 0.0, laid.0.size().x).min, laid.0.size());
    ui::draw_as_is(ui, at, laid);
    at
}

/// As [`line`], at the far side of `rect`.
pub fn line_far(ui: &Ui, rect: Rect, text: &Words, size: f32, strong: bool, color: Color32) -> Rect {
    let laid = fitted(ui, text, size, strong, color, rect.width());
    let at = Rect::from_min_size(part(rect, rect.width() - laid.0.size().x, laid.0.size().x).min, laid.0.size());
    ui::draw_as_is(ui, at, laid);
    at
}

// --- Space ---

/// Darkens a rounded picture, most on the reading side, so that words read over it. One shape, as
/// pieces side by side would show a seam.
pub fn shade(ui: &Ui, rect: Rect, round: f32, strength: f32) {
    let id = egui::Id::unique(("shade", rtl()));
    let texture = ui.data(|d| d.get_temp::<TextureHandle>(id)).unwrap_or_else(|| {
        const STEPS: usize = 64;
        let dark = |i: usize| Color32::from_black_alpha((215.0 - 150.0 * i as f32 / (STEPS - 1) as f32) as u8);
        let pixels = (0..STEPS).map(|i| dark(if rtl() { STEPS - 1 - i } else { i })).collect();
        let image = egui::ColorImage::new([STEPS, 1], pixels);
        let made = ui.ctx().load_texture("shade", image, egui::TextureOptions::LINEAR);
        ui.data_mut(|d| d.insert_temp(id, made.clone()));
        made
    });
    let shape = egui::epaint::RectShape::filled(rect, round, Color32::WHITE.gamma_multiply(strength));
    ui.painter().add(shape.with_texture(texture.id(), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))));
}

/// A row of widgets with its middle at `at`. Their width is known from the time before.
pub fn middle(ui: &mut Ui, name: &str, at: egui::Pos2, height: f32, add: impl FnOnce(&mut Ui)) {
    let id = ui.scope_id().with((name, "middle"));
    let width: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(240.0);
    let near = if rtl() { egui::Layout::right_to_left(egui::Align::Center) } else { egui::Layout::left_to_right(egui::Align::Center) };
    let used = within(ui, Rect::from_center_size(at, vec2(width, height)), near, |ui| {
        add(ui);
        ui.min_rect().width()
    });
    if (used - width).abs() > 1.0 {
        ui.data_mut(|d| d.insert_temp(id, used));
        ui.ctx().request_discard("measured the row");
    }
}

/// A child that draws in `rect` and takes no room of its own.
pub fn within<R>(ui: &mut Ui, rect: Rect, layout: egui::Layout, add: impl FnOnce(&mut Ui) -> R) -> R {
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect).layout(layout));
    add(&mut child)
}

/// A page that scrolls, with its contents in the middle of the window and no wider than `widest`.
pub fn page(ui: &mut Ui, name: &str, widest: f32, add: impl FnOnce(&mut Ui)) {
    const SIDE: f32 = 28.0;
    egui::ScrollArea::vertical().id_salt(name).auto_shrink(false).show(ui, |ui| {
        let room = ui.available_rect_before_wrap();
        let width = (room.width() - 2.0 * SIDE).min(widest);
        let inner = Rect::from_min_size(pos2(room.center().x - width / 2.0, room.top() + 8.0), vec2(width, room.height()));
        ui.scope_builder(UiBuilder::new().max_rect(inner).layout(ui::column()), |ui| {
            add(ui);
            ui.add_space(20.0);
        });
    });
}

// --- Cards and pictures ---

/// The ground of a card, a little lit while pointed at.
pub fn card(ui: &Ui, rect: Rect, response: &Response) {
    let p = c();
    let lit = ui.ctx().animate_bool(response.id, response.hovered());
    let fill = if response.is_pointer_button_down_on() { ui::mix(p.card, p.ground, 0.5) } else { ui::mix(p.card, p.card_hover, lit) };
    ui.painter().rect(rect, ROUND, fill, Stroke::new(1.0, edge(lit)), StrokeKind::Inside);
}

/// The thin line around a card. It shows in both themes, and more while pointed at.
pub fn edge(lit: f32) -> Color32 {
    c().ink.gamma_multiply(0.075 + 0.075 * lit)
}

pub fn shadow(ui: &Ui, rect: Rect, round: f32) {
    let dark = if c().dark { 110 } else { 60 };
    let shadow = Shadow { offset: [0, 8], blur: 28, spread: 0, color: Color32::from_black_alpha(dark) };
    ui.painter().add(shadow.as_shape(rect, egui::CornerRadius::same(round as u8)));
}

/// A picture that fills `rect`, cut at the sides or at top and bottom to keep its shape.
pub fn picture(ui: &Ui, rect: Rect, t: &TextureHandle, round: f32, tint: Color32) {
    let [w, h] = t.resolution().map(|n| n.max(1) as f32);
    let scale = (rect.width() / w).max(rect.height() / h);
    let shown = vec2(w * scale, h * scale);
    let cut = ((shown - rect.size()) / shown / 2.0).max(Vec2::ZERO);
    let uv = Rect::from_min_max(pos2(cut.x, cut.y), pos2(1.0 - cut.x, 1.0 - cut.y));
    ui.painter().add(egui::epaint::RectShape::filled(rect, round, tint).with_texture(t.id(), uv));
}

/// Stands in for a picture that is not there: the app's icon on a quiet ground.
pub fn no_picture(ui: &Ui, rect: Rect, icon: Icon, round: f32) {
    let p = c();
    ui.painter().rect_filled(rect, round, ui::mix(p.card, p.ink, 0.07));
    let side = (rect.height().min(rect.width()) * 0.5).clamp(18.0, 120.0);
    icons::paint(ui, icon, Rect::from_center_size(rect.center(), Vec2::splat(side)));
}

/// A wash of colour that fades from `a` to `b`, from top to bottom or, `across`, from left to right.
pub fn fade(ui: &Ui, rect: Rect, a: Color32, b: Color32, across: bool) {
    let mut mesh = Mesh::default();
    let far = |corner_right: bool, corner_low: bool| if if across { corner_right } else { corner_low } { b } else { a };
    for (at, right, low) in [
        (rect.left_top(), false, false),
        (rect.right_top(), true, false),
        (rect.right_bottom(), true, true),
        (rect.left_bottom(), false, true),
    ] {
        mesh.colored_vertex(at, far(right, low));
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ui.painter().add(mesh);
}

/// How far something has played, as a thin bar from left to right.
pub fn progress(ui: &Ui, rect: Rect, fraction: f32, color: Color32, ground: Color32) {
    let round = rect.height() / 2.0;
    ui.painter().rect_filled(rect, round, ground);
    let done = Rect::from_min_size(rect.min, vec2((rect.width() * fraction.clamp(0.0, 1.0)).max(rect.height()), rect.height()));
    ui.painter().rect_filled(done, round, color);
}

/// Three bars that dance while music plays, and rest while it does not.
pub fn beat(ui: &Ui, rect: Rect, playing: bool, color: Color32) {
    let time = if playing && crate::win::animations() { ui.input(|i| i.time) as f32 } else { 0.0 };
    let width = rect.width() / 5.0;
    for i in 0..3 {
        let height = if time > 0.0 {
            0.55 + 0.45 * (time * (5.1 + 1.7 * i as f32) + i as f32 * 1.9).sin()
        } else {
            [0.45, 0.8, 0.3][i]
        };
        let bar = Rect::from_min_max(
            pos2(rect.left() + 2.0 * i as f32 * width, rect.bottom() - rect.height() * height.max(0.15)),
            pos2(rect.left() + (2.0 * i as f32 + 1.0) * width, rect.bottom()),
        );
        ui.painter().rect_filled(bar, 1.0, color);
    }
}

// --- Buttons ---

/// A square button with one of Windows' symbols. While its setting is `on`, it is in the accent
/// colour with a line below.
pub fn icon_button(ui: &mut Ui, symbol: char, hint: &str, on: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::click());
    icon_face(ui, rect, &response, symbol, 15.0, on);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, tr(hint)));
    ui::tip(response, hint)
}

/// A button that shows a figure, such as how large something is. Always as wide, so that its neighbours stay under the pointer.
pub fn figure_button(ui: &mut Ui, figure: &str, hint: &str) -> Response {
    let p = c();
    let (rect, response) = ui.allocate_exact_size(vec2(56.0, 36.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{figure} {}", tr(hint))));
    let lit = if response.is_pointer_button_down_on() { 0.05 } else if response.hovered() { 0.09 } else { 0.0 };
    ui.painter().rect_filled(rect, 4.0, p.ink.gamma_multiply(lit));
    ui::centered(ui, rect.center(), figure, 13.0, false, p.ink);
    if response.has_focus() {
        ui::focus_ring(ui, rect);
    }
    ui::tip(response, hint)
}

/// An [`icon_button`] at a place of its own, on top of a card or picture.
pub fn icon_at(ui: &Ui, rect: Rect, id: egui::Id, symbol: char, hint: &str) -> Response {
    let response = ui.interact(rect, id, Sense::click());
    icon_face(ui, rect, &response, symbol, 13.0, false);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr(hint)));
    ui::tip(response, hint)
}

fn icon_face(ui: &Ui, rect: Rect, response: &Response, symbol: char, size: f32, on: bool) {
    let p = c();
    let lit = if response.is_pointer_button_down_on() { 0.05 } else if response.hovered() { 0.09 } else { 0.0 };
    ui.painter().rect_filled(rect, 4.0, p.ink.gamma_multiply(lit));
    glyph(ui, rect.center(), symbol, size, if on { p.accent } else { p.ink });
    if on {
        let mark = Rect::from_center_size(pos2(rect.center().x, rect.bottom() - 3.0), vec2(14.0, 3.0));
        ui.painter().rect_filled(mark, 1.5, p.accent);
    }
    if response.has_focus() {
        ui::focus_ring(ui, rect);
    }
}

/// The round button that plays and pauses.
pub fn play_button(ui: &mut Ui, side: f32, playing: bool, hint: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(side), Sense::click());
    play_face(ui, rect, &response, playing);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr(hint)));
    ui::tip(response, hint)
}

pub fn play_at(ui: &Ui, rect: Rect, id: egui::Id, playing: bool, hint: &str) -> Response {
    let response = ui.interact(rect, id, Sense::click());
    play_face(ui, rect, &response, playing);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr(hint)));
    ui::tip(response, hint)
}

fn play_face(ui: &Ui, rect: Rect, response: &Response, playing: bool) {
    let p = c();
    let lit = ui.ctx().animate_bool(response.id, response.hovered());
    let press = if response.is_pointer_button_down_on() { 1.0 } else { 0.0 };
    ui.painter().circle_filled(rect.center(), rect.width() / 2.0 - press, ui::mix(p.accent, p.accent_hover, lit));
    let (symbol, nudge) = if playing { ('\u{F8AE}', 0.0) } else { ('\u{F5B0}', 1.0) };
    glyph(ui, rect.center() + vec2(nudge, 0.0), symbol, rect.width() * 0.38, p.on_accent);
    if response.has_focus() {
        ui.painter().circle_stroke(rect.center(), rect.width() / 2.0 + 3.0, Stroke::new(2.0, p.ink));
    }
}

/// Names in a row, the chosen one underlined, like the tabs of Windows 11. True when it changed.
pub fn tabs(ui: &mut Ui, names: &[&str], chosen: &mut usize) -> bool {
    let p = c();
    let before = *chosen;
    let laid: Vec<_> = names.iter().enumerate().map(|(i, n)| fitted(ui, &Words::ours(*n), 14.0, i == *chosen, p.ink, 300.0)).collect();
    // Closer together in a narrow panel.
    let words: f32 = laid.iter().map(|g| g.0.size().x).sum();
    let pad = ((ui.available_width() - words) / (2 * names.len()) as f32).clamp(4.0, 12.0);
    let width = words + 2.0 * pad * names.len() as f32;
    let (rect, _) = ui.allocate_exact_size(vec2(width, 40.0), Sense::hover());
    let mut start = 0.0;
    for (i, g) in laid.into_iter().enumerate() {
        let size = g.0.size();
        let cell = part(rect, start, size.x + 2.0 * pad);
        start += cell.width();
        let response = ui.interact(cell, ui.scope_id().with(("tab", i)), Sense::click());
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, *chosen == i, tr(names[i])));
        if response.clicked() {
            *chosen = i;
        }
        if response.hovered() {
            ui.painter().rect_filled(cell.shrink2(vec2(1.0, 5.0)), 4.0, p.ink.gamma_multiply(0.06));
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        ui::draw_as_is(ui, Rect::from_center_size(cell.center() - vec2(0.0, 1.0), size), g);
        let on = ui.ctx().animate_bool(response.id.with("on"), *chosen == i);
        if on > 0.0 {
            let pill = Rect::from_center_size(pos2(cell.center().x, cell.bottom() - 4.0), vec2(18.0 * on, 3.0));
            ui.painter().rect_filled(pill, 1.5, p.accent);
        }
        if response.has_focus() {
            ui::focus_ring(ui, cell.shrink2(vec2(2.0, 5.0)));
        }
    }
    before != *chosen
}

/// One of several choices, with something about it in small letters.
pub fn chip(ui: &mut Ui, name: &Words, note: &str, on: bool) -> bool {
    let p = ui::c();
    let name_laid = fitted(ui, name, 14.0, on, p.ink, 300.0);
    let note_laid = (!note.is_empty()).then(|| fitted(ui, &Words::Ours(note.to_owned()), 12.5, false, p.muted, 200.0));
    let (wide, beside) = (name_laid.0.size().x, note_laid.as_ref().map_or(0.0, |n| n.0.size().x + 8.0));
    let (rect, response) = ui.allocate_exact_size(vec2((wide + beside + 24.0).max(56.0), 34.0), Sense::click());
    let said = match name {
        Words::Ours(t) => tr(t),
        Words::Name(t) => t.clone(),
    };
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, format!("{said} {note}")));
    let fill = match () {
        _ if on => ui::mix(p.card, p.accent, 0.14),
        _ if response.hovered() => ui::mix(p.control, p.ink, 0.04),
        _ => p.control,
    };
    let edge = if on { Stroke::new(1.5, p.accent) } else { Stroke::new(1.0, p.control_line) };
    ui.painter().rect(rect, 6.0, fill, edge, StrokeKind::Inside);
    let start = (rect.width() - wide - beside) / 2.0;
    let place = |from: f32, size: Vec2| Rect::from_center_size(ui::part(rect, from, size.x).center(), size);
    let size = name_laid.0.size();
    ui::draw_as_is(ui, place(start, size), name_laid);
    if let Some(note) = note_laid {
        let size = note.0.size();
        ui::draw_as_is(ui, place(start + wide + 8.0, size), note);
    }
    if response.has_focus() {
        ui::focus_ring(ui, rect);
    }
    response.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

// --- Menus ---

/// A menu that opens from a button. It stays open while things in it are clicked when `stay`.
pub fn menu(button: &Response, stay: bool, add: impl FnOnce(&mut Ui)) {
    let mut popup = egui::Popup::menu(button);
    if stay {
        popup = popup.close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    }
    popup.show(|ui| {
        ui.set_width(250.0);
        ui.spacing_mut().item_spacing.y = 2.0;
        ui::in_theme(|| add(ui));
    });
}

/// The button with the language in use, and the list that it opens. `Some` when another one was chosen.
pub fn languages(ui: &mut Ui, now: Language) -> Option<Language> {
    let button = ui::quiet(ui, Some('\u{E774}'), now.name(), "Language");
    let mut chosen = None;
    menu(&button, false, |ui| {
        // Only now, as some of their fonts are large.
        ui::need(ui.ctx(), &Language::ALL.map(Language::name).concat());
        let room = (ui.ctx().content_rect().height() - 90.0).max(120.0);
        egui::ScrollArea::vertical().max_height(room).show(ui, |ui| {
            for language in Language::ALL {
                let mark = if language == now { '\u{E73E}' } else { ' ' };
                if item(ui, Some(mark), &Words::Name(language.name().into())) {
                    chosen = Some(language).filter(|l| *l != now);
                }
            }
        });
    });
    chosen
}

/// A window over the page, which waits until it is closed. True when the user pressed Escape or
/// clicked beside it.
pub fn dialog(ctx: &egui::Context, name: &str, width: f32, add: impl FnOnce(&mut Ui)) -> bool {
    let p = c();
    let frame = egui::Frame::new()
        .fill(p.card)
        .stroke(Stroke::new(1.0, edge(0.5)))
        .corner_radius(ROUND)
        .inner_margin(egui::Margin::same(22));
    let width = width.min(ctx.content_rect().width() - 80.0);
    let shown = egui::Modal::new(egui::Id::unique(name)).frame(frame).backdrop_color(Color32::from_black_alpha(90)).show(ctx, |ui| {
        ui.set_width(width);
        ui.with_layout(ui::column(), add);
    });
    shown.should_close()
}

/// The switch of Windows 11. True when it was turned.
pub fn switch(ui: &mut Ui, on: &mut bool, name: &str) -> bool {
    let p = c();
    let (rect, response) = ui.allocate_exact_size(vec2(44.0, 28.0), Sense::click());
    if response.clicked() {
        *on = !*on;
    }
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, true, *on, tr(name)));
    let way = ui.ctx().animate_bool(response.id, *on);
    let body = Rect::from_center_size(rect.center(), vec2(40.0, 20.0));
    let fill = ui::mix(p.control, p.accent, way);
    ui.painter().rect(body, 10.0, fill, Stroke::new(1.0, ui::mix(p.muted, p.accent, way)), StrokeKind::Inside);
    let x = part(body, 4.0 + 20.0 * way, 12.0).center();
    let size = if response.hovered() { 7.0 } else { 6.0 };
    ui.painter().circle_filled(x, size, ui::mix(p.muted, p.on_accent, way));
    if response.has_focus() {
        ui::focus_ring(ui, body);
    }
    response.clicked()
}

/// A line of a menu: a tick or symbol, and its text.
pub fn item(ui: &mut Ui, symbol: Option<char>, text: &Words) -> bool {
    item_below(ui, symbol, text, 0)
}

/// With the key that does the same.
pub fn item_key(ui: &mut Ui, symbol: Option<char>, text: &Words, key: &str) -> bool {
    one_item(ui, symbol, text, 0, key)
}

/// So many steps below the others, as the parts of a chapter.
pub fn item_below(ui: &mut Ui, symbol: Option<char>, text: &Words, deep: u8) -> bool {
    one_item(ui, symbol, text, deep, "")
}

fn one_item(ui: &mut Ui, symbol: Option<char>, text: &Words, deep: u8, key: &str) -> bool {
    let p = c();
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
    let name = match text {
        Words::Ours(t) => tr(t),
        Words::Name(t) => t.clone(),
    };
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::MenuItem, true, &name));
    if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(rect, 4.0, p.ink.gamma_multiply(0.06));
    }
    if let Some(symbol) = symbol {
        glyph(ui, part(rect, 8.0, 16.0).center(), symbol, 13.0, p.ink);
    }
    let shift = 34.0 + 14.0 * f32::from(deep);
    let mut room = part(rect, shift, rect.width() - shift - 8.0);
    if !key.is_empty() {
        let laid = fitted(ui, &Words::Name(key.to_owned()), 12.0, false, p.muted, 60.0);
        let size = laid.0.size();
        ui::draw_as_is(ui, Rect::from_center_size(part(rect, rect.width() - size.x - 10.0, size.x).center(), size), laid);
        room = part(rect, shift, rect.width() - shift - size.x - 22.0);
    }
    let laid = fitted(ui, text, 14.0, false, p.ink, room.width());
    let size = laid.0.size();
    ui::draw_as_is(ui, Rect::from_center_size(part(room, 0.0, size.x).center(), size), laid);
    if response.has_focus() {
        ui::focus_ring(ui, rect.shrink(2.0));
    }
    response.clicked()
}

// --- Things to play ---

/// A song, film, folder or playlist, for a row or a poster.
pub struct Item {
    pub picture: Option<TextureHandle>,
    pub icon: Icon,
    pub title: String,
    pub note: Words,
    /// At the far end of a row, like how long it is.
    pub end: String,
    /// How far it was played, 0 to 1.
    pub progress: f32,
    pub watched: bool,
    /// It is the one loaded, and whether it plays now.
    pub current: bool,
    pub playing: bool,
    pub missing: bool,
    /// What the cross does, or empty for no cross.
    pub remove: &'static str,
    /// One more button: its symbol and what it does.
    pub extra: Option<(char, &'static str)>,
    /// A wide picture, of a film, rather than a square one.
    pub wide: bool,
}

/// What was asked of an [`Item`].
#[derive(Default, Clone, Copy)]
pub struct Asked {
    pub open: bool,
    pub remove: bool,
    pub extra: bool,
}

pub fn row(ui: &mut Ui, item: &Item) -> Asked {
    let p = c();
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 56.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, !item.missing, item.current, &item.title));
    let lit = ui.ctx().animate_bool(response.id, response.hovered() && !item.missing);
    let fill = if item.current { 0.055 } else { 0.0 } + 0.05 * lit;
    ui.painter().rect_filled(rect, 6.0, p.ink.gamma_multiply(fill));
    if item.current {
        ui.painter().rect_filled(Rect::from_center_size(part(rect, 0.0, 3.0).center(), vec2(3.0, 18.0)), 1.5, p.accent);
    }
    let size = if item.wide { vec2(74.0, 42.0) } else { Vec2::splat(42.0) };
    let thumb = Rect::from_center_size(part(rect, 10.0, size.x).center(), size);
    thumbnail(ui, thumb, item, lit, 4.0);
    // Buttons at the far end, then how long it is.
    let mut asked = Asked::default();
    let mut end = 8.0;
    let spot = |end: f32| Rect::from_center_size(part(rect, rect.width() - end - 30.0, 30.0).center(), Vec2::splat(30.0));
    if !item.remove.is_empty() {
        asked.remove = icon_at(ui, spot(end), response.id.with("remove"), '\u{E711}', item.remove).clicked();
        end += 32.0;
    }
    if let Some((symbol, hint)) = item.extra {
        asked.extra = icon_at(ui, spot(end), response.id.with("extra"), symbol, hint).clicked();
        end += 32.0;
    }
    if !item.end.is_empty() {
        let room = part(rect, rect.width() - end - 78.0, 70.0);
        let laid = fitted(ui, &Words::Name(item.end.clone()), 12.5, false, p.muted, room.width());
        let size = laid.0.size();
        ui::draw_as_is(ui, Rect::from_center_size(part(room, room.width() - size.x, size.x).center(), size), laid);
        end += 78.0;
    }
    let start = 10.0 + size.x + 12.0;
    let text = part(rect, start, (rect.width() - start - end - 8.0).max(20.0));
    let ink = if item.missing { p.muted } else if item.current { p.accent } else { p.ink };
    let alone = item.note.is_empty();
    let top = rect.top() + if alone { 18.0 } else { 9.0 };
    line(ui, text.with_min_y(top), &Words::Name(item.title.clone()), 14.0, item.current, ink);
    if !alone {
        line(ui, text.with_min_y(rect.top() + 30.0), &item.note, 12.5, false, p.muted);
    }
    finish(ui, rect, &response, item, asked)
}

/// How high a poster is for its width.
pub fn poster_height(width: f32) -> f32 {
    width * 9.0 / 16.0 + 50.0
}

/// A film as a card: its picture, how far it was seen, its name and a note.
pub fn poster(ui: &mut Ui, rect: Rect, item: &Item) -> Asked {
    let p = c();
    let response = ui.interact(rect, ui.scope_id().with(("poster", &item.title, rect.left() as i32, rect.top() as i32)), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, !item.missing, &item.title));
    let lit = ui.ctx().animate_bool(response.id, response.hovered() && !item.missing);
    let frame = Rect::from_min_size(rect.min, vec2(rect.width(), rect.width() * 9.0 / 16.0));
    if lit > 0.0 {
        shadow(ui, frame.shrink(4.0 * (1.0 - lit)), ROUND);
    }
    thumbnail(ui, frame, item, lit, ROUND);
    let line_color = if item.current { p.accent } else { edge(lit) };
    ui.painter().rect_stroke(frame, ROUND, Stroke::new(if item.current { 2.0 } else { 1.0 }, line_color), StrokeKind::Inside);
    let mut asked = Asked::default();
    // The buttons come up on the picture when it is pointed at. A right click has them too.
    let near = ui.rect_contains_pointer(rect);
    let mut end = 6.0;
    for (what, button) in [(0, (!item.remove.is_empty()).then_some(('\u{E711}', item.remove))), (1, item.extra)] {
        let Some((symbol, hint)) = button else { continue };
        let spot = Rect::from_min_size(part(frame, frame.width() - end - 30.0, 30.0).min + vec2(0.0, 6.0), Vec2::splat(30.0));
        end += 34.0;
        if near {
            ui.painter().rect_filled(spot, 6.0, Color32::from_black_alpha(170));
            let clicked = ui::in_dark(Color32::BLACK, || icon_at(ui, spot, response.id.with(("on", what)), symbol, hint)).clicked();
            if what == 0 { asked.remove = clicked } else { asked.extra = clicked }
        }
    }
    egui::Popup::context_menu(&response).show(|ui| {
        ui.set_width(220.0);
        ui::in_theme(|| {
            if let Some((symbol, hint)) = item.extra {
                asked.extra |= self::item(ui, Some(symbol), &Words::ours(hint));
            }
            if !item.remove.is_empty() {
                asked.remove |= self::item(ui, Some('\u{E711}'), &Words::ours(item.remove));
            }
        });
    });
    let text = Rect::from_min_max(pos2(rect.left() + 2.0, frame.bottom() + 8.0), rect.max - vec2(2.0, 0.0));
    line(ui, text, &Words::Name(item.title.clone()), 14.0, true, if item.missing { p.muted } else { p.ink });
    line(ui, text.with_min_y(text.top() + 20.0), &item.note, 12.5, false, p.muted);
    finish(ui, rect, &response, item, asked)
}

fn finish(ui: &Ui, rect: Rect, response: &Response, item: &Item, mut asked: Asked) -> Asked {
    if response.has_focus() {
        ui::focus_ring(ui, rect);
    }
    if response.hovered() && !item.missing {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    asked.open = response.clicked() && !item.missing && !asked.remove && !asked.extra;
    asked
}

fn thumbnail(ui: &Ui, rect: Rect, item: &Item, lit: f32, round: f32) {
    let p = c();
    match &item.picture {
        Some(t) => {
            ui.painter().rect_filled(rect, round, Color32::BLACK);
            picture(ui, rect, t, round, if item.missing { Color32::from_gray(110) } else { Color32::WHITE });
        }
        None => no_picture(ui, rect, item.icon, round),
    }
    let big = rect.height() > 60.0;
    if item.current {
        ui.painter().rect_filled(rect, round, Color32::from_black_alpha(120));
        beat(ui, Rect::from_center_size(rect.center(), Vec2::splat(if big { 26.0 } else { 16.0 })), item.playing, Color32::WHITE);
    } else if lit > 0.0 {
        let r = if big { 22.0 } else { 13.0 };
        ui.painter().circle_filled(rect.center(), r, Color32::from_black_alpha((190.0 * lit) as u8));
        glyph(ui, rect.center() + vec2(1.0, 0.0), '\u{F5B0}', r * 0.8, Color32::WHITE.gamma_multiply(lit));
    }
    if item.watched {
        let spot = pos2(if rtl() { rect.left() + 12.0 } else { rect.right() - 12.0 }, rect.bottom() - if big { 18.0 } else { 12.0 });
        ui.painter().circle_filled(spot, 8.0, Color32::from_black_alpha(190));
        glyph(ui, spot, '\u{E73E}', 9.0, Color32::WHITE);
    } else if item.progress > 0.0 {
        let inset = if big { 10.0 } else { 4.0 };
        let bar = Rect::from_min_max(pos2(rect.left() + inset, rect.bottom() - inset - 1.0), pos2(rect.right() - inset, rect.bottom() - inset + 3.0));
        ui.painter().rect_filled(bar.expand(1.0), 3.0, Color32::from_black_alpha(120));
        progress(ui, bar, item.progress, p.accent, Color32::from_white_alpha(90));
    }
}
