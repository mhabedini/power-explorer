//! Theme and the widgets that every page shares, after the look of Windows 11 Settings.
//!
//! Text goes through these functions, which translate it and lay it out in the right direction.
//! In Farsi and Arabic the whole window is mirrored: "near" is the side where reading starts.

use crate::viewer::reading::Ground;
use crate::i18n::{self, rtl, tr};
use crate::prefs::Language;
use crate::icons::{self, Icon};
use crate::model::{Status, TestId};
use eframe::egui::{
    self, Align, Color32, CornerRadius, CursorIcon, FontData, FontDefinitions, FontFamily, FontId,
    Frame, Galley, Layout, Margin, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind,
    TextStyle, Ui, UiBuilder, Vec2, pos2, vec2,
};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, OnceLock, RwLock};

// --- Colours ---

#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub ground: Color32,
    pub card: Color32,
    pub card_hover: Color32,
    pub card_line: Color32,
    pub control: Color32,
    pub control_hover: Color32,
    pub control_line: Color32,
    /// Behind a sidebar entry that is pointed at, or chosen.
    pub subtle: Color32,
    pub chosen: Color32,
    pub line: Color32,
    pub ink: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub accent_soft: Color32,
    pub on_accent: Color32,
    pub pass: Color32,
    pub warn: Color32,
    pub fail: Color32,
    pass_soft: Color32,
    warn_soft: Color32,
    fail_soft: Color32,
    skip_soft: Color32,
}

const fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

const LIGHT: Palette = Palette {
    dark: false,
    ground: hex(0xF3F3F3),
    card: hex(0xFCFCFC),
    card_hover: hex(0xF7F7F7),
    card_line: hex(0xE5E5E5),
    control: hex(0xFEFEFE),
    control_hover: hex(0xF6F6F6),
    control_line: hex(0xD1D1D1),
    subtle: hex(0xEBEBEB),
    chosen: hex(0xE6E6E6),
    line: hex(0xEAEAEA),
    ink: hex(0x1B1B1B),
    muted: hex(0x5D5D5D),
    accent: hex(0x005FB8),
    accent_hover: hex(0x1A6FC0),
    accent_soft: hex(0xDCEBF8),
    on_accent: hex(0xFFFFFF),
    pass: hex(0x0F7B0F),
    warn: hex(0x9D5D00),
    fail: hex(0xC42B1C),
    pass_soft: hex(0xDFF6DD),
    warn_soft: hex(0xFFF4CE),
    fail_soft: hex(0xFDE7E9),
    skip_soft: hex(0xEDEDED),
};

const DARK: Palette = Palette {
    dark: true,
    ground: hex(0x202020),
    card: hex(0x2B2B2B),
    card_hover: hex(0x323232),
    card_line: hex(0x1D1D1D),
    control: hex(0x373737),
    control_hover: hex(0x3E3E3E),
    control_line: hex(0x4A4A4A),
    subtle: hex(0x2A2A2A),
    chosen: hex(0x303030),
    line: hex(0x383838),
    ink: hex(0xFFFFFF),
    muted: hex(0xC8C8C8),
    accent: hex(0x60CDFF),
    accent_hover: hex(0x5BBDEB),
    accent_soft: hex(0x1F3F4F),
    on_accent: hex(0x000000),
    pass: hex(0x6CCB5F),
    warn: hex(0xFCE100),
    fail: hex(0xFF99A4),
    pass_soft: hex(0x393D1B),
    warn_soft: hex(0x433519),
    fail_soft: hex(0x442726),
    skip_soft: hex(0x333333),
};

/// The colours in use: those of the theme, or for a moment the dark ones, see [`in_dark`].
#[cfg(not(test))]
static PALETTE: RwLock<Palette> = RwLock::new(LIGHT);
/// The colours of the theme, and those of the dark theme.
#[cfg(not(test))]
static THEME: RwLock<[Palette; 2]> = RwLock::new([LIGHT, DARK]);

// Tests run beside each other in one process, some light and some dark.
#[cfg(test)]
thread_local! {
    static PALETTE: &'static RwLock<Palette> = Box::leak(Box::new(RwLock::new(LIGHT)));
    static THEME: &'static RwLock<[Palette; 2]> = Box::leak(Box::new(RwLock::new([LIGHT, DARK])));
}

fn palette() -> &'static RwLock<Palette> {
    #[cfg(not(test))]
    return &PALETTE;
    #[cfg(test)]
    PALETTE.with(|p| *p)
}

fn theme() -> &'static RwLock<[Palette; 2]> {
    #[cfg(not(test))]
    return &THEME;
    #[cfg(test)]
    THEME.with(|t| *t)
}

/// The colours to draw with.
pub fn c() -> Palette {
    *palette().read().unwrap_or_else(|e| e.into_inner())
}

fn using<R>(p: Palette, add: impl FnOnce() -> R) -> R {
    let before = c();
    *palette().write().unwrap_or_else(|e| e.into_inner()) = p;
    let result = add();
    *palette().write().unwrap_or_else(|e| e.into_inner()) = before;
    result
}

/// Draws in the dark colours whatever the theme, on `ground`: for everything around a film.
pub fn in_dark<R>(ground: Color32, add: impl FnOnce() -> R) -> R {
    let [_, dark] = *theme().read().unwrap_or_else(|e| e.into_inner());
    using(Palette { ground, ..dark }, add)
}

/// Draws on the paper that somebody likes for reading.
pub fn on_paper<R>(ground: Ground, add: impl FnOnce() -> R) -> R {
    const SEPIA: Palette = Palette {
        ground: hex(0xEADFC8),
        card: hex(0xF6EDDB),
        card_hover: hex(0xF0E5CF),
        card_line: hex(0xDDCFB2),
        control: hex(0xFBF5E8),
        control_hover: hex(0xF3E9D5),
        control_line: hex(0xCDBC9A),
        subtle: hex(0xEADFC8),
        chosen: hex(0xE3D5B9),
        line: hex(0xE0D3B8),
        ink: hex(0x3B2F22),
        muted: hex(0x6B5B45),
        accent: hex(0x8A4B12),
        accent_hover: hex(0x9A5A20),
        accent_soft: hex(0xEBD5B4),
        ..LIGHT
    };
    let [theme, dark] = *theme().read().unwrap_or_else(|e| e.into_inner());
    match ground {
        Ground::Window => add(),
        Ground::Light => using(if theme.dark { LIGHT } else { theme }, add),
        Ground::Sepia => using(SEPIA, add),
        Ground::Dark => using(dark, add),
    }
}

/// Draws in the colours of the theme again, for a tip or menu that opens over a film.
pub fn in_theme<R>(add: impl FnOnce() -> R) -> R {
    let [theme, _] = *theme().read().unwrap_or_else(|e| e.into_inner());
    using(theme, add)
}

/// Does something that changes the colours in use, and puts them back.
pub fn keeping<R>(add: impl FnOnce() -> R) -> R {
    let before = *theme().read().unwrap_or_else(|e| e.into_inner());
    let result = using(c(), add);
    *theme().write().unwrap_or_else(|e| e.into_inner()) = before;
    result
}

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let one = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
    Color32::from_rgb(one(a.r(), b.r()), one(a.g(), b.g()), one(a.b(), b.b()))
}

/// Contrast between two colours as web accessibility rules measure it, 1 to 21.
pub fn contrast(a: Color32, b: Color32) -> f32 {
    let light = |c: Color32| {
        let one = |v: u8| {
            let v = v as f32 / 255.0;
            if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * one(c.r()) + 0.7152 * one(c.g()) + 0.0722 * one(c.b())
    };
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// The colour that the user picked in Windows, in the shade that Windows uses for this theme.
fn with_accent(mut p: Palette, shades: Option<[[u8; 3]; 8]>) -> Palette {
    let Some(shades) = shades else { return p };
    // Light3, Light2, Light1, plain, Dark1, Dark2, Dark3.
    let [r, g, b] = shades[if p.dark { 1 } else { 4 }];
    let accent = Color32::from_rgb(r, g, b);
    // It also has to be readable as text and as a thin line. A pale one becomes a little stronger for that.
    let stronger = (0..5).map(|n| mix(accent, p.ink, n as f32 * 0.06)).find(|a| contrast(*a, p.ground) >= 4.5 && contrast(*a, p.on_accent) >= 4.5);
    if let Some(accent) = stronger {
        p.accent = accent;
        p.accent_hover = mix(accent, p.ground, 0.1);
        p.accent_soft = mix(accent, p.card, 0.84);
    }
    p
}

// --- Set-up ---

pub fn semibold() -> FontFamily {
    FontFamily::Name("semibold".into())
}
pub fn glyphs() -> FontFamily {
    FontFamily::Name("icons".into())
}

/// Applies a theme. Also call it after a change of language, which needs other fonts.
pub fn install(ctx: &egui::Context, dark: bool) {
    let shades = crate::win::accent_shades();
    let p = with_accent(if dark { DARK } else { LIGHT }, shades);
    *palette().write().unwrap_or_else(|e| e.into_inner()) = p;
    *theme().write().unwrap_or_else(|e| e.into_inner()) = [p, with_accent(DARK, shades)];
    ctx.set_fonts(fonts());
    ctx.set_theme(if dark { egui::Theme::Dark } else { egui::Theme::Light });
    ctx.all_styles_mut(|s| {
        s.text_styles = [
            (TextStyle::Heading, FontId::new(28.0, semibold())),
            (TextStyle::Body, FontId::new(14.0, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(14.0, FontFamily::Proportional)),
            (TextStyle::Small, FontId::new(12.5, FontFamily::Proportional)),
            (TextStyle::Monospace, FontId::new(14.0, FontFamily::Monospace)),
        ]
        .into();
        s.spacing.item_spacing = vec2(8.0, 8.0);
        s.spacing.button_padding = vec2(12.0, 6.0);
        s.spacing.interact_size.y = 32.0;
        // Who has turned off the animations of Windows gets none here.
        s.animation_time = if crate::win::animations() { 0.1 } else { 0.0 };
        color(&mut s.visuals, &p);
    });
}

/// The colours of fields and menus, which egui draws itself.
fn color(v: &mut egui::Visuals, p: &Palette) {
    v.dark_mode = p.dark;
    v.panel_fill = p.ground;
    v.window_fill = p.card;
    v.extreme_bg_color = p.control;
    v.override_text_color = None;
    v.selection.bg_fill = p.accent_soft;
    v.selection.stroke = Stroke::new(1.0, p.accent);
    for (w, fill, line) in [
        (&mut v.widgets.noninteractive, p.card, p.line),
        (&mut v.widgets.inactive, p.control, p.control_line),
        (&mut v.widgets.hovered, p.control_hover, p.control_line),
        (&mut v.widgets.active, p.control_hover, p.accent),
        (&mut v.widgets.open, p.control, p.accent),
    ] {
        w.bg_fill = fill;
        w.weak_bg_fill = fill;
        w.bg_stroke = Stroke::new(1.0, line);
        w.fg_stroke = Stroke::new(1.0, p.ink);
        w.corner_radius = CornerRadius::same(4);
        w.expansion = 0.0;
    }
}

/// Fields in the colours in use, as in a dark panel beside a film while the theme is light.
pub fn color_fields(ui: &mut Ui) {
    color(ui.visuals_mut(), &c());
    // Lists fade into the ground of the window, which has another colour.
    ui.spacing_mut().scroll.fade.strength = 0.0;
}

/// For Farsi and Arabic, in every weight. Built in, because Windows does not have it. SIL Open Font License,
/// see assets/fonts/OFL.txt.
pub const VAZIRMATN: &[u8] = include_bytes!("../assets/fonts/Vazirmatn.ttf");

fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    let folder = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()) + r"\Fonts\";
    // Windows' own fonts, read from the machine. egui's built-in fonts stand in if missing.
    // A piece of Farsi or Arabic must come from one font, or its letters would not join, so there
    // Vazirmatn goes first. In the other languages it only writes names.
    const OWN: &str = "";
    let text = [("text", "SegUIVar.ttf", 400.0), ("farsi", OWN, 400.0), ("plain", "segoeui.ttf", 0.0)];
    let strong = [("strong", "SegUIVar.ttf", 600.0), ("farsi bold", OWN, 650.0), ("bold", "seguisb.ttf", 0.0)];
    let icons = [("fluent", "SegoeIcons.ttf", 0.0), ("mdl2", "segmdl2.ttf", 0.0)];
    // For code. Consolas stands in where the newer one is not installed.
    let code = [("code", "CascadiaMono.ttf", 400.0), ("code plain", "consola.ttf", 0.0), ("farsi", OWN, 400.0), ("plain", "segoeui.ttf", 0.0)];
    let skip = if rtl() { 1 } else { 0 };
    let own = own_script();
    if let Some(i) = own {
        NEEDED.fetch_or(1 << i, Relaxed);
    }
    for (family, files) in [
        (FontFamily::Proportional, &text[skip..]),
        (semibold(), &strong[skip..]),
        (glyphs(), &icons[..]),
        (FontFamily::Monospace, &code[..]),
    ] {
        let mut names = Vec::new();
        for &(name, file, weight) in files {
            let mut data = if file == OWN {
                FontData::from_static(VAZIRMATN)
            } else if let Ok(bytes) = std::fs::read(format!("{folder}{file}")) {
                FontData::from_owned(bytes)
            } else {
                continue;
            };
            if weight > 0.0 {
                data.tweak.coords.push(b"wght", weight);
            }
            fonts.font_data.insert(name.into(), Arc::new(data));
            names.push(name.to_owned());
        }
        // The script of the language goes before the others: Chinese and Japanese draw some of the same signs in
        // different ways.
        if let Some(i) = own.filter(|_| family != glyphs()) {
            if family == semibold() && let Some(bytes) = script(SCRIPTS.len() + i, BOLD[i], &folder) {
                let mut data = FontData::from_static(bytes);
                // The newer Windows has all weights for Hindi in one file, where bold is the second.
                if bytes.starts_with(b"ttcf") && SCRIPTS[i].0 == "indian" {
                    data.index = 1;
                }
                fonts.font_data.insert("own bold".into(), Arc::new(data));
                names.push("own bold".into());
            }
            names.push(SCRIPTS[i].0.to_owned());
        }
        names.extend(fallback.clone());
        fonts.families.insert(family, names);
    }
    let needed = NEEDED.load(Relaxed);
    for (i, (name, files, _)) in SCRIPTS.iter().enumerate().filter(|(i, _)| needed >> i & 1 == 1) {
        let Some(bytes) = script(i, files, &folder) else { continue };
        fonts.font_data.insert((*name).into(), Arc::new(FontData::from_static(bytes)));
        for family in [FontFamily::Proportional, semibold(), FontFamily::Monospace] {
            let names = fonts.families.entry(family).or_default();
            if !names.iter().any(|n| n == name) {
                names.push((*name).to_owned());
            }
        }
    }
    fonts
}

type Script = (&'static str, &'static [&'static str], &'static [(u32, u32)]);

/// Scripts that the usual fonts lack, the fonts of Windows that have them, and their letters. They are large, so each
/// is taken only once a text needs it. Japanese comes before Chinese, as both write some of the same signs.
const SCRIPTS: [Script; 9] = [
    ("japanese", &["YuGothM.ttc", "meiryo.ttc", "msgothic.ttc"], &[(0x3040, 0x30FF), (0x31F0, 0x31FF), (0xFF66, 0xFF9F)]),
    ("chinese", &["msyh.ttc", "msjh.ttc", "simsun.ttc"], &[(0x2E80, 0x303F), (0x3100, 0x312F), (0x3190, 0x31EF), (0x3200, 0x9FFF), (0xF900, 0xFAFF), (0xFE30, 0xFE4F), (0xFF00, 0xFF65), (0xFFE0, 0xFFEF)]),
    ("korean", &["malgun.ttf"], &[(0x1100, 0x11FF), (0x3130, 0x318F), (0xA960, 0xA97F), (0xAC00, 0xD7FF)]),
    ("indian", &["Nirmala.ttc", "Nirmala.ttf"], &[(0x0900, 0x0DFF), (0x1CD0, 0x1CFF), (0xA8E0, 0xA8FF)]),
    ("southeast", &["LeelawUI.ttf"], &[(0x0E00, 0x0EFF), (0x1780, 0x17FF), (0x19E0, 0x19FF)]),
    ("burmese", &["mmrtext.ttf"], &[(0x1000, 0x109F), (0xA9E0, 0xA9FF), (0xAA60, 0xAA7F)]),
    ("african", &["ebrima.ttf"], &[(0x07C0, 0x07FF), (0x1200, 0x139F), (0x2D30, 0x2DDF), (0xA500, 0xA63F)]),
    ("tibetan", &["himalaya.ttf"], &[(0x0F00, 0x0FFF)]),
    // Letters in fancy shapes too, as many titles of videos have them.
    ("signs", &["seguisym.ttf"], &[(0x2070, 0x2BFF), (0x1D400, 0x1D7FF), (0x1F100, 0x1F1FF)]),
];

/// The heavier fonts of the first of them, for headings in these languages.
const BOLD: [&[&str]; 4] = [&["YuGothB.ttc", "meiryob.ttc"], &["msyhbd.ttc", "msjhbd.ttc"], &["malgunbd.ttf"], &["NirmalaB.ttf", "Nirmala.ttc"]];

/// The place among them of the script that the language in use is written in.
fn own_script() -> Option<usize> {
    match i18n::chosen() {
        Language::Japanese => Some(0),
        Language::Chinese => Some(1),
        Language::Korean => Some(2),
        Language::Hindi => Some(3),
        _ => None,
    }
}

static NEEDED: AtomicU32 = AtomicU32::new(0);

/// Takes in the fonts that a text needs. They are there from the next picture on, which is asked for.
pub fn need(ctx: &egui::Context, text: &str) {
    if text.is_ascii() {
        return;
    }
    let mut bits = 0;
    for c in text.chars().map(|c| c as u32).filter(|c| *c >= 0x07C0) {
        if let Some(i) = SCRIPTS.iter().position(|s| s.2.iter().any(|r| (r.0..=r.1).contains(&c))) {
            bits |= 1 << i;
        }
    }
    if bits & !NEEDED.fetch_or(bits, Relaxed) != 0 {
        ctx.set_fonts(fonts());
        ctx.request_repaint();
    }
}

/// The font of a script, as Windows has it in memory for all programs. It stays for as long as the program runs.
fn script(i: usize, files: &[&str], folder: &str) -> Option<&'static [u8]> {
    static KEPT: [OnceLock<Option<&'static [u8]>>; SCRIPTS.len() + BOLD.len()] = [const { OnceLock::new() }; SCRIPTS.len() + BOLD.len()];
    *KEPT[i].get_or_init(|| files.iter().find_map(|f| crate::win::map_file(std::path::Path::new(&format!("{folder}{f}")))))
}

// --- Direction ---

/// The side where reading starts, for columns.
pub fn near() -> Align {
    if rtl() { Align::Max } else { Align::Min }
}

/// A column whose contents start at the reading side. Rows inside it follow.
pub fn column() -> Layout {
    Layout::top_down(near())
}

/// A row that starts at the far side, for buttons at the end of a line.
pub fn from_near() -> Layout {
    if rtl() { Layout::right_to_left(Align::Center) } else { Layout::left_to_right(Align::Center) }
}

pub fn from_far() -> Layout {
    if rtl() { Layout::left_to_right(Align::Center) } else { Layout::right_to_left(Align::Center) }
}

/// A part of `rect` that begins `start` points from the reading side.
pub fn part(rect: Rect, start: f32, width: f32) -> Rect {
    let left = if rtl() { rect.right() - start - width } else { rect.left() + start };
    Rect::from_min_size(pos2(left, rect.top()), vec2(width, rect.height()))
}

/// The filled part of a bar that shows how far something is. From left to right in every language,
/// as the time bars of the players.
pub fn filled(bar: Rect, width: f32) -> Rect {
    Rect::from_min_size(bar.min, vec2(width.clamp(0.0, bar.width()), bar.height()))
}

// --- Text ---

pub fn font(size: f32, strong: bool) -> FontId {
    FontId::new(size, if strong { semibold() } else { FontFamily::Proportional })
}

fn galley(ui: &Ui, text: &str, size: f32, strong: bool, color: Color32, width: f32) -> Arc<Galley> {
    i18n::layout(ui.painter(), &tr(text), font(size, strong), color, width)
}

/// Draws laid-out text so that it fills `rect` from the reading side.
fn draw(ui: &Ui, rect: Rect, g: Arc<Galley>) {
    let at = if rtl() { rect.right_top() } else { rect.left_top() };
    ui.painter().galley(at, g, c().ink);
}

/// Draws text with its middle at a point, whatever the language.
pub fn centered(ui: &Ui, at: Pos2, text: &str, size: f32, strong: bool, color: Color32) {
    let g = galley(ui, text, size, strong, color, f32::INFINITY);
    draw(ui, Rect::from_center_size(at, g.size()), g);
}

/// The same in several lines where it is wider than `width`.
pub fn centered_in(ui: &Ui, at: Pos2, text: &str, size: f32, color: Color32, width: f32) {
    let mut g = Arc::unwrap_or_clone(galley(ui, text, size, false, color, width));
    let middle = if rtl() { -g.size().x / 2.0 } else { g.size().x / 2.0 };
    for row in &mut g.rows {
        row.pos.x += middle - row.rect().center().x;
    }
    draw(ui, Rect::from_center_size(at, g.size()), Arc::new(g));
}

pub fn text(ui: &mut Ui, text: &str, size: f32, strong: bool, color: Color32) -> Response {
    text_within(ui, text, size, strong, color, f32::INFINITY)
}

fn text_within(ui: &mut Ui, text: &str, size: f32, strong: bool, color: Color32, most: f32) -> Response {
    let g = galley(ui, text, size, strong, color, ui.available_width().min(most));
    let (rect, response) = ui.allocate_exact_size(g.size(), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, tr(text)));
    draw(ui, rect, g);
    response
}

/// Laid out as it is, never translated: names of files, songs and folders, and subtitles. Right to
/// left in Farsi, or when the text itself is written that way. The bool says which.
pub fn as_is_galley(ui: &Ui, text: &str, size: f32, strong: bool, color: Color32, width: f32) -> (Arc<Galley>, bool) {
    let rtl = rtl() || i18n::is_rtl(text);
    (i18n::layout_way(ui.painter(), text, font(size, strong), color, width, rtl), rtl)
}

/// As [`as_is_galley`], but the direction is that of the text alone, whatever the language of the program: for what
/// people write to each other.
pub fn own_way_galley(ui: &Ui, text: &str, size: f32, strong: bool, color: Color32, width: f32) -> (Arc<Galley>, bool) {
    let rtl = i18n::is_rtl(text);
    (i18n::layout_way(ui.painter(), text, font(size, strong), color, width, rtl), rtl)
}

/// Draws an [`as_is_galley`] inside `rect`, from its reading side.
pub fn draw_as_is(ui: &Ui, rect: Rect, (g, rtl): (Arc<Galley>, bool)) {
    let at = if rtl { rect.right_top() } else { rect.left_top() };
    ui.painter().galley(at, g, c().ink);
}

/// A line of text as it is, never translated.
pub fn as_is(ui: &mut Ui, text: &str, size: f32, strong: bool, color: Color32) -> Response {
    let laid = as_is_galley(ui, text, size, strong, color, ui.available_width());
    let (rect, response) = ui.allocate_exact_size(laid.0.size(), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
    draw_as_is(ui, rect, laid);
    response
}

/// A bar to click or drag along, for how far a file has played or how loud it is. `fraction` is
/// where it stands, 0 to 1. Always from left to right, like a timeline.
pub fn slider(ui: &mut Ui, fraction: f32, width: f32) -> Slid {
    slider_with(ui, fraction, width, [None, None], &[])
}

/// A [`slider`] with a part of it marked, from the first mark to the second, and with `gaps`, where
/// there is nothing to go to.
pub fn slider_with(ui: &mut Ui, fraction: f32, width: f32, marks: [Option<f32>; 2], gaps: &[(f32, f32)]) -> Slid {
    let p = c();
    let (rect, response) = ui.allocate_exact_size(vec2(width, 26.0), Sense::click_and_drag());
    let at = |x: f32| ((x - rect.left()) / rect.width()).clamp(0.0, 1.0);
    let pointer = response.interact_pointer_pos().or_else(|| response.hover_pos());
    let dragging = response.dragged().then(|| pointer.map(|p| at(p.x))).flatten();
    let set = (response.drag_stopped() || response.clicked()).then(|| pointer.map(|p| at(p.x))).flatten();
    let shown = dragging.or(set).unwrap_or(fraction).clamp(0.0, 1.0);
    let lit = ui.ctx().animate_bool(response.id, response.hovered() || dragging.is_some());
    let track = Rect::from_center_size(rect.center(), vec2(rect.width(), 4.0 + lit));
    let round = track.height() / 2.0;
    let x = |m: f32| track.left() + track.width() * m.clamp(0.0, 1.0);
    // With gaps, what is there stands out more, and a gap is a row of thin dark dashes.
    let there = p.ink.gamma_multiply(match (gaps.is_empty(), p.dark) {
        (true, true) => 0.26,
        (true, false) => 0.2,
        (false, _) => 0.5,
    });
    let mut from = track.left();
    for &(a, b) in gaps.iter().chain([&(1.0, 1.0)]) {
        let part = Rect::from_x_y_ranges(from..=x(a).max(from), track.y_range());
        ui.painter().rect_filled(part, round, there);
        let (end, mut dash) = (x(b), x(a) + 3.0);
        while dash < end {
            let part = Rect::from_x_y_ranges(dash..=(dash + 4.0).min(end), rect.center().y - 1.0..=rect.center().y + 1.0);
            ui.painter().rect_filled(part, 1.0, p.ink.gamma_multiply(0.3));
            dash += 8.0;
        }
        from = end;
    }
    let filled = Rect::from_min_max(track.min, pos2(x(shown), track.max.y));
    ui.painter().rect_filled(filled, round, p.accent);
    if let [Some(a), Some(b)] = marks {
        let part = Rect::from_x_y_ranges(x(a)..=x(b), rect.center().y + 6.0..=rect.center().y + 8.0);
        ui.painter().rect_filled(part, 1.0, p.warn);
    }
    for m in marks.into_iter().flatten() {
        ui.painter().rect_filled(Rect::from_center_size(pos2(x(m), rect.center().y), vec2(2.0, 14.0)), 1.0, p.warn);
    }
    // The knob of Windows 11: a ring of the control's own colour around a dot of the accent.
    let knob = pos2(filled.right(), rect.center().y);
    ui.painter().circle(knob, 8.0, if p.dark { hex(0x454545) } else { hex(0xFFFFFF) }, Stroke::new(1.0, p.ink.gamma_multiply(0.18)));
    ui.painter().circle_filled(knob, 4.2 + 1.2 * lit, p.accent);
    if response.has_focus() {
        focus_ring(ui, rect.shrink2(vec2(-4.0, 4.0)));
    }
    Slid { hover: response.hover_pos().map(|p| at(p.x)), dragging, set, response }
}

/// What was done to a [`slider`]: where the pointer is over it, where it is being dragged, and
/// where it was let go or clicked.
pub struct Slid {
    pub hover: Option<f32>,
    pub dragging: Option<f32>,
    pub set: Option<f32>,
    pub response: Response,
}

pub fn label(ui: &mut Ui, text: &str) -> Response {
    self::text(ui, text, 14.0, false, c().ink)
}

pub fn strong(ui: &mut Ui, text: &str) -> Response {
    self::text(ui, text, 14.0, true, c().ink)
}

pub fn small(ui: &mut Ui, text: &str) {
    self::text(ui, text, 12.5, false, c().muted);
}

/// Body text held to a readable line length.
pub fn paragraph(ui: &mut Ui, text: &str) {
    text_within(ui, text, 14.0, false, c().muted, 640.0);
}

/// The top of a page, with the icon that the sidebar shows for it.
pub fn title(ui: &mut Ui, text: &str, lead: &str) {
    match TestId::all().find(|id| id.name() == text) {
        Some(id) => title_with(ui, Some(id.icon()), text, lead),
        None => title_with(ui, None, text, lead),
    }
}

pub fn title_with(ui: &mut Ui, icon: Option<Icon>, text: &str, lead: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 14.0;
        if let Some(icon) = icon {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover());
            icons::paint(ui, icon, rect);
        }
        self::text(ui, text, 27.0, true, c().ink);
    });
    if !lead.is_empty() {
        paragraph(ui, lead);
    }
    ui.add_space(6.0);
}

pub fn section(ui: &mut Ui, text: &str) {
    ui.add_space(12.0);
    strong(ui, text);
}

/// One of Windows' own symbols, for marks inside controls.
pub fn glyph(ui: &Ui, at: Pos2, symbol: char, size: f32, color: Color32) {
    glyph_on(ui.painter(), at, symbol, size, color);
}

pub fn glyph_on(painter: &egui::Painter, at: Pos2, symbol: char, size: f32, color: Color32) {
    painter.text(at, egui::Align2::CENTER_CENTER, symbol, FontId::new(size, glyphs()), color);
}

/// The room that the mark of a sorted column takes beside its name.
pub const SORT_MARK: f32 = 22.0;

/// Beside the name of the column by which a list is sorted: which way that is, in the colour of the letters.
/// `size` is that of the letters.
pub fn sort_mark(painter: &egui::Painter, at: Pos2, size: f32, down: bool) {
    glyph_on(painter, at, if down { '\u{E74B}' } else { '\u{E74A}' }, size, c().ink);
}

// --- Cards ---

fn card_frame(fill: Color32) -> Frame {
    Frame::new().fill(fill).stroke(Stroke::new(1.0, c().card_line)).corner_radius(CornerRadius::same(5))
}

pub fn panel<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    card_frame(c().card)
        .inner_margin(Margin::symmetric(16, 14))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// What stands at the end of a card or a sidebar entry.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mark {
    None,
    Running,
    Waiting,
    Status(Status),
}

struct Lines {
    title: Arc<Galley>,
    note: Option<Arc<Galley>>,
}

impl Lines {
    fn new(ui: &Ui, title: &str, note: &str, width: f32) -> Self {
        let p = c();
        Self {
            title: galley(ui, title, 14.0, false, p.ink, width),
            note: (!note.is_empty()).then(|| galley(ui, note, 12.5, false, p.muted, width)),
        }
    }

    fn height(&self) -> f32 {
        self.title.size().y + self.note.as_ref().map_or(0.0, |n| n.size().y + 1.0)
    }

    fn draw(self, ui: &Ui, area: Rect) {
        let mut top = area.center().y - self.height() / 2.0;
        for g in [Some(self.title), self.note].into_iter().flatten() {
            let size = g.size();
            let row = Rect::from_min_size(pos2(area.left(), top), vec2(area.width(), size.y));
            draw(ui, part(row, 0.0, size.x), g);
            top += size.y + 1.0;
        }
    }
}

const ICON_ROOM: f32 = 54.0;

fn card_row(ui: &mut Ui, icon: Option<Icon>, title: &str, note: &str, room: f32, sense: Sense) -> (Rect, Response) {
    let width = ui.available_width();
    let start = if icon.is_some() { ICON_ROOM } else { 16.0 };
    let lines = Lines::new(ui, title, note, (width - start - room - 12.0).max(80.0));
    let least = if note.is_empty() { 46.0 } else { 62.0 };
    let height = (lines.height() + 22.0).max(least);
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), sense);
    let p = c();
    let lit = ui.ctx().animate_bool(response.id, response.hovered() && sense.senses_click());
    let fill = mix(p.card, p.card_hover, lit);
    ui.painter().rect(rect, 5.0, fill, Stroke::new(1.0, p.card_line), StrokeKind::Inside);
    if response.has_focus() {
        focus_ring(ui, rect);
    }
    if let Some(icon) = icon {
        let side = 24.0;
        let spot = part(rect, 16.0, side);
        icons::paint(ui, icon, Rect::from_center_size(spot.center(), Vec2::splat(side)));
    }
    lines.draw(ui, part(rect, start, width - start - room - 12.0));
    (rect, response)
}

/// A card that opens something.
pub fn link_card(ui: &mut Ui, icon: Icon, title: &str, note: &str, mark: Mark) -> Response {
    let (rect, response) = card_row(ui, Some(icon), title, note, 92.0, Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr(title)));
    let end = part(rect, rect.width() - 34.0, 20.0).center();
    glyph(ui, end, if rtl() { '\u{E76B}' } else { '\u{E76C}' }, 11.0, c().muted);
    paint_mark(ui, part(rect, rect.width() - 76.0, 20.0).center(), mark);
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// A line of the sidebar.
pub fn entry(ui: &mut Ui, height: f32, icon: Icon, name: &str, active: bool, mark: Mark) -> Response {
    let p = c();
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, active, tr(name)));
    if active || response.hovered() {
        ui.painter().rect_filled(rect, 5.0, if active { p.chosen } else { p.subtle });
    }
    if active {
        let pill = Rect::from_center_size(part(rect, 0.0, 3.0).center(), vec2(3.0, (height * 0.5).min(16.0)));
        ui.painter().rect_filled(pill, 1.5, p.accent);
    }
    let side = (height - 6.0).clamp(13.0, 20.0);
    icons::paint(ui, icon, Rect::from_center_size(part(rect, 12.0, 20.0).center(), Vec2::splat(side)));
    let g = galley(ui, name, if height < 20.0 { 12.5 } else { 14.0 }, false, p.ink, f32::INFINITY);
    let size = g.size();
    draw(ui, Rect::from_center_size(part(rect, 42.0, size.x).center(), size), g);
    paint_mark(ui, part(rect, rect.width() - 28.0, 18.0).center(), mark);
    if response.has_focus() {
        focus_ring(ui, rect);
    }
    response
}

/// One of two answers to a question. It takes the colour of its meaning when chosen.
pub fn answer(ui: &mut Ui, text: &str, on: bool, status: Status) -> Response {
    let p = c();
    let g = galley(ui, text, 14.0, false, if on { status_color(status) } else { p.ink }, f32::INFINITY);
    let (rect, response) = ui.allocate_exact_size(vec2((g.size().x + 24.0).max(70.0), 30.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, tr(text)));
    let fill = match (on, response.hovered()) {
        (true, _) => status_soft(status),
        (_, true) => p.control_hover,
        _ => p.control,
    };
    let line = if on { status_color(status) } else { p.control_line };
    ui.painter().rect(rect, 4.0, fill, Stroke::new(1.0, line), StrokeKind::Inside);
    draw(ui, Rect::from_center_size(rect.center(), g.size()), g);
    if response.has_focus() {
        focus_ring(ui, rect);
    }
    response
}

/// One of several ways, as a card with a round mark, a title and a note on what it means.
pub fn option(ui: &mut Ui, on: bool, title: &str, note: &str) -> Response {
    let p = c();
    let width = ui.available_width();
    let lines = Lines::new(ui, title, note, width - 64.0);
    let (rect, response) = ui.allocate_exact_size(vec2(width, (lines.height() + 22.0).max(46.0)), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, tr(title)));
    let lit = ui.ctx().animate_bool(response.id, response.hovered());
    let fill = if on { p.chosen } else { mix(p.card, p.card_hover, lit) };
    let line = if on { p.accent } else { p.card_line };
    ui.painter().rect(rect, 5.0, fill, Stroke::new(1.0, line), StrokeKind::Inside);
    let spot = part(rect, 16.0, 20.0).center();
    if on {
        ui.painter().circle_filled(spot, 9.0, p.accent);
        ui.painter().circle_filled(spot, 4.0, p.on_accent);
    } else {
        ui.painter().circle_stroke(spot, 8.5, Stroke::new(1.0, mix(p.muted, p.ground, 0.3)));
    }
    lines.draw(ui, part(rect, 48.0, width - 64.0));
    if response.has_focus() {
        focus_ring(ui, rect);
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// A card with controls at its end. `room` is the width kept free for them.
pub fn setting<R>(ui: &mut Ui, icon: Option<Icon>, title: &str, note: &str, room: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let (rect, _) = card_row(ui, icon, title, note, room, Sense::hover());
    let end = part(rect, rect.width() - room - 14.0, room);
    // Its own height must not move what comes below the row.
    add(&mut ui.new_child(UiBuilder::new().max_rect(end).layout(from_far())))
}

/// What was done to a [`file_row`].
#[derive(Default)]
pub struct FileRow {
    pub toggled: bool,
    pub show: bool,
}

/// A file in a list: a tick box when it may be chosen, its name and folder, its size, and a button
/// that shows it in Explorer. Names and folders are drawn as they are, never translated.
/// `tick` is `None` for a file that cannot be chosen, and `Some((on, allowed))` otherwise.
pub fn file_row(ui: &mut Ui, tick: Option<(bool, bool)>, name: &str, folder: &str, size: &str, why_not: &str) -> FileRow {
    let p = c();
    let width = ui.available_width();
    let size_g = galley(ui, size, 14.0, false, p.ink, f32::INFINITY);
    let room = size_g.size().x + 54.0;
    let start = 48.0;
    let text_width = (width - start - room - 12.0).max(80.0);
    let name_g = i18n::layout(ui.painter(), name, font(14.0, false), p.ink, text_width);
    let folder_g = i18n::layout(ui.painter(), folder, font(12.5, false), p.muted, text_width);
    let height = (name_g.size().y + folder_g.size().y + 23.0).max(56.0);
    let can = tick.is_some_and(|(on, allowed)| on || allowed);
    let sense = if can { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), sense);
    let on = tick.is_some_and(|(on, _)| on);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, can, on, name));
    let lit = ui.ctx().animate_bool(response.id, response.hovered() && can);
    let fill = if on { mix(p.card, p.accent_soft, 0.55) } else { mix(p.card, p.card_hover, lit) };
    let line = if on { mix(p.card_line, p.accent, 0.5) } else { p.card_line };
    ui.painter().rect(rect, 5.0, fill, Stroke::new(1.0, line), StrokeKind::Inside);
    if response.has_focus() {
        focus_ring(ui, rect);
    }
    let spot = part(rect, 16.0, 20.0).center();
    match tick {
        Some((on, allowed)) if on || allowed => check_box(ui, spot, on),
        // The last copy of a file, or a file of Windows: a lock instead of a box.
        _ => glyph(ui, spot, '\u{E72E}', 14.0, mix(p.muted, p.ground, 0.3)),
    }
    let mut top = rect.center().y - (name_g.size().y + folder_g.size().y + 1.0) / 2.0;
    for g in [name_g, folder_g] {
        let s = g.size();
        let row = Rect::from_min_size(pos2(rect.left(), top), vec2(rect.width(), s.y));
        draw(ui, part(row, start, s.x), g);
        top += s.y + 1.0;
    }
    let s = size_g.size();
    let at = part(rect, rect.width() - room, s.x);
    draw(ui, Rect::from_center_size(at.center(), s), size_g);
    let button = Rect::from_center_size(part(rect, rect.width() - 38.0, 30.0).center(), Vec2::splat(30.0));
    let show = ui.interact(button, response.id.with("show"), Sense::click());
    show.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr("Show in folder")));
    if show.hovered() {
        ui.painter().rect_filled(button, 4.0, p.subtle);
    }
    glyph(ui, button.center(), '\u{E838}', 15.0, p.ink);
    let show = tip(show, "Show in folder");
    if !can && response.hovered() && !why_not.is_empty() {
        tip(response.clone(), why_not);
    }
    FileRow { toggled: can && response.clicked() && !show.clicked(), show: show.clicked() }
}

/// A line that is ticked by clicking anywhere on it.
pub fn check(ui: &mut Ui, on: &mut bool, text: &str) -> Response {
    let width = ui.available_width();
    let p = c();
    let g = galley(ui, text, 14.0, false, p.ink, width - 58.0);
    let (rect, mut response) = ui.allocate_exact_size(vec2(width, (g.size().y + 22.0).max(44.0)), Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, *on, tr(text)));
    let fill = if response.hovered() { p.card_hover } else { p.card };
    ui.painter().rect(rect, 5.0, fill, Stroke::new(1.0, p.card_line), StrokeKind::Inside);
    check_box(ui, part(rect, 16.0, 20.0).center(), *on);
    let size = g.size();
    let row = part(rect, 48.0, size.x);
    draw(ui, Rect::from_center_size(row.center(), size), g);
    if response.has_focus() {
        focus_ring(ui, rect);
    }
    response
}

/// A small tick box with its text, for use inside a row.
pub fn tick(ui: &mut Ui, on: &mut bool, text: &str) {
    let g = galley(ui, text, 14.0, false, c().ink, f32::INFINITY);
    let (rect, response) = ui.allocate_exact_size(vec2(g.size().x + 30.0, 32.0), Sense::click());
    if response.clicked() {
        *on = !*on;
    }
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, *on, tr(text)));
    check_box(ui, part(rect, 0.0, 20.0).center(), *on);
    let size = g.size();
    draw(ui, Rect::from_center_size(part(rect, 28.0, size.x).center(), size), g);
}

/// The line above a list with ticks that chooses all of it or nothing, and says how many are chosen. Gives what it
/// was turned to.
pub fn tick_all(ui: &mut Ui, on: usize, of: usize, count: &str) -> Option<bool> {
    let p = c();
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on == of, tr("Select all")));
    if response.hovered() {
        ui.painter().rect_filled(rect, 4.0, p.ink.gamma_multiply(0.05));
    }
    if response.has_focus() {
        focus_ring(ui, rect.shrink(1.0));
    }
    tick_box(ui, part(rect, 10.0, 18.0).center(), on == of, on > 0 && on < of);
    let words = galley(ui, "Select all", 14.0, true, p.ink, f32::INFINITY);
    let size = words.size();
    draw(ui, Rect::from_center_size(part(rect, 40.0, size.x).center(), size), words);
    let much = galley(ui, count, 13.0, false, p.muted, f32::INFINITY);
    let size = much.size();
    draw(ui, Rect::from_center_size(part(rect, rect.width() - size.x - 10.0, size.x).center(), size), much);
    // From some of them it goes to all.
    response.on_hover_cursor(CursorIcon::PointingHand).clicked().then_some(on < of)
}

fn check_box(ui: &Ui, at: Pos2, on: bool) {
    tick_box(ui, at, on, false);
}

/// `part` when only some of what it stands for is chosen.
pub fn tick_box(ui: &Ui, at: Pos2, on: bool, part: bool) {
    let p = c();
    let (tick, on) = (if part { '\u{E738}' } else { '\u{E73E}' }, on || part);
    let rect = Rect::from_center_size(at, Vec2::splat(18.0));
    let (fill, line) = if on { (p.accent, p.accent) } else { (p.control, mix(p.muted, p.ground, 0.3)) };
    ui.painter().rect(rect, 4.0, fill, Stroke::new(1.0, line), StrokeKind::Inside);
    if on {
        glyph(ui, at, tick, 11.0, p.on_accent);
    }
}

pub fn focus_ring(ui: &Ui, rect: Rect) {
    ui.painter().rect_stroke(rect.expand(2.0), 6.0, Stroke::new(2.0, c().ink), StrokeKind::Inside);
}

// --- Buttons ---

fn button(ui: &mut Ui, text: &str, main: bool) -> Response {
    let p = c();
    let ink = if main { p.on_accent } else { p.ink };
    let g = galley(ui, text, 14.0, false, ink, f32::INFINITY);
    let size = vec2((g.size().x + 24.0).max(64.0), 32.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), tr(text)));
    let lit = ui.ctx().animate_bool(response.id, response.hovered());
    let (mut fill, line) = if main {
        (mix(p.accent, p.accent_hover, lit), p.accent_hover)
    } else {
        (mix(p.control, p.control_hover, lit), p.control_line)
    };
    if response.is_pointer_button_down_on() {
        fill = mix(fill, p.ground, 0.18);
    }
    ui.painter().rect(rect, 4.0, fill, Stroke::new(1.0, line), StrokeKind::Inside);
    draw(ui, Rect::from_center_size(rect.center(), g.size()), g);
    if response.has_focus() {
        focus_ring(ui, rect);
    }
    response
}

pub fn primary(ui: &mut Ui, text: &str) -> Response {
    button(ui, text, true)
}

pub fn secondary(ui: &mut Ui, text: &str) -> Response {
    button(ui, text, false)
}

/// A button without a frame, for the window's own controls.
pub fn quiet(ui: &mut Ui, symbol: Option<char>, text: &str, hint: &str) -> Response {
    let p = c();
    let g = (!text.is_empty()).then(|| galley(ui, text, 13.0, false, p.ink, f32::INFINITY));
    let width = g.as_ref().map_or(0.0, |g| g.size().x) + if symbol.is_some() { 16.0 } else { 0.0 } + 14.0;
    let (rect, response) = ui.allocate_exact_size(vec2(width.max(30.0), 30.0), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, true, tr(if hint.is_empty() { text } else { hint }))
    });
    if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(rect, 4.0, p.ink.gamma_multiply(0.06));
    }
    if let Some(symbol) = symbol {
        let at = if g.is_some() { part(rect, 7.0, 16.0).center() } else { rect.center() };
        glyph(ui, at, symbol, 14.0, p.ink);
    }
    if let Some(g) = g {
        let size = g.size();
        let start = if symbol.is_some() { 26.0 } else { (rect.width() - size.x) / 2.0 };
        draw(ui, Rect::from_center_size(part(rect, start, size.x).center(), size), g);
    }
    if response.has_focus() {
        focus_ring(ui, rect.shrink(1.0));
    }
    if hint.is_empty() { response } else { tip(response, hint) }
}

pub fn tip(response: Response, text: &str) -> Response {
    let text = text.to_owned();
    response.on_hover_ui(move |ui| {
        ui.set_max_width(320.0);
        in_theme(|| label(ui, &text));
    })
}

/// A choice between a few options, drawn as joined buttons.
pub fn choice(ui: &mut Ui, options: &[&str], selected: &mut usize) -> bool {
    let before = *selected;
    let p = c();
    let galleys: Vec<_> = options.iter().map(|o| galley(ui, o, 14.0, false, p.ink, f32::INFINITY)).collect();
    let widths: Vec<f32> = galleys.iter().map(|g| (g.size().x + 26.0).max(60.0)).collect();
    let (rect, _) = ui.allocate_exact_size(vec2(widths.iter().sum(), 32.0), Sense::hover());
    ui.painter().rect(rect, 5.0, mix(p.ground, p.ink, 0.04), Stroke::new(1.0, p.card_line), StrokeKind::Inside);
    let mut start = 0.0;
    for (i, g) in galleys.into_iter().enumerate() {
        let cell = part(rect, start, widths[i]);
        start += widths[i];
        let response = ui.interact(cell, ui.scope_id().with(("choice", options[i], i)), Sense::click());
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, *selected == i, tr(options[i])));
        if response.clicked() {
            *selected = i;
        }
        if *selected == i {
            ui.painter().rect(cell, 5.0, p.control, Stroke::new(1.0, p.control_line), StrokeKind::Inside);
            let pill = Rect::from_center_size(pos2(cell.center().x, cell.bottom() - 3.0), vec2(18.0, 3.0));
            ui.painter().rect_filled(pill, 1.5, p.accent);
        } else if response.hovered() {
            ui.painter().rect_filled(cell.shrink(3.0), 4.0, p.subtle);
        }
        if response.has_focus() {
            focus_ring(ui, cell);
        }
        draw(ui, Rect::from_center_size(cell.center(), g.size()), g);
    }
    before != *selected
}

// --- Status ---

pub fn status_color(status: Status) -> Color32 {
    let p = c();
    match status {
        Status::Pass => p.pass,
        Status::Warn => p.warn,
        Status::Fail => p.fail,
        Status::Skipped => p.muted,
    }
}

fn status_soft(status: Status) -> Color32 {
    let p = c();
    match status {
        Status::Pass => p.pass_soft,
        Status::Warn => p.warn_soft,
        Status::Fail => p.fail_soft,
        Status::Skipped => p.skip_soft,
    }
}

pub fn status_word(status: Status) -> &'static str {
    match status {
        Status::Pass => "Good",
        Status::Warn => "Check",
        Status::Fail => "Problem",
        Status::Skipped => "Skipped",
    }
}

/// A filled circle with a symbol. Status is always a shape as well as a colour.
pub fn badge(ui: &Ui, at: Pos2, size: f32, status: Status) {
    let p = c();
    let color = if status == Status::Skipped { mix(p.muted, p.ground, 0.35) } else { status_color(status) };
    ui.painter().circle_filled(at, size / 2.0, color);
    let on = if p.dark { Color32::BLACK } else { Color32::WHITE };
    let line = Stroke::new(size * 0.1, on);
    let s = size;
    let seg = |a: (f32, f32), b: (f32, f32)| {
        ui.painter().line_segment([at + vec2(a.0 * s, a.1 * s), at + vec2(b.0 * s, b.1 * s)], line);
    };
    match status {
        Status::Pass => {
            let points = [(-0.22, 0.02), (-0.06, 0.17), (0.22, -0.14)].map(|(x, y)| at + vec2(x * s, y * s));
            ui.painter().add(Shape::line(points.to_vec(), line));
        }
        Status::Warn => {
            seg((0.0, -0.25), (0.0, 0.07));
            ui.painter().circle_filled(at + vec2(0.0, 0.22 * s), s * 0.065, on);
        }
        Status::Fail => {
            seg((-0.16, -0.16), (0.16, 0.16));
            seg((0.16, -0.16), (-0.16, 0.16));
        }
        Status::Skipped => seg((-0.19, 0.0), (0.19, 0.0)),
    }
}

pub fn paint_mark(ui: &Ui, at: Pos2, mark: Mark) {
    match mark {
        Mark::None => {}
        Mark::Running => spinner_at(ui, at, 14.0),
        Mark::Waiting => {
            let color = mix(c().muted, c().ground, 0.45);
            for x in [-5.0, 0.0, 5.0] {
                ui.painter().circle_filled(at + vec2(x, 0.0), 1.5, color);
            }
        }
        Mark::Status(s) => badge(ui, at, 16.0, s),
    }
}

pub fn spinner_at(ui: &Ui, at: Pos2, size: f32) {
    // Not without a pause between two pictures, as the one of the library: Windows would let the
    // other windows of the program wait for theirs.
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(40));
    let time = ui.input(|i| i.time);
    let (start, sweep) = (time * std::f64::consts::TAU, 240f64.to_radians() * time.sin());
    let points = (0..=16).map(|i| at + Vec2::angled((start + sweep * i as f64 / 16.0) as f32) * (size / 2.0 - 2.0)).collect();
    ui.painter().add(egui::Shape::line(points, Stroke::new(3.0, c().accent)));
}

/// The next picture of something that moves. With other windows open there is a short pause before
/// it, or Windows would let them wait.
pub fn next_picture(ctx: &egui::Context) {
    let (alone, one) = ctx.input(|i| (i.raw.viewports.len() < 2, i.predicted_dt));
    if alone {
        ctx.request_repaint();
    } else {
        ctx.request_repaint_after(std::time::Duration::from_secs_f32(one + 0.004));
    }
}

/// Something is going on, with a word about what.
pub fn working(ui: &mut Ui, text: &str) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
        spinner_at(ui, rect.center(), 16.0);
        label(ui, text);
    });
}

/// A coloured bar with a badge, for results and messages.
pub fn notice(ui: &mut Ui, status: Status, text: &str) {
    let p = c();
    let width = ui.available_width();
    let g = galley(ui, text, 14.0, false, p.ink, width - 60.0);
    let (rect, response) = ui.allocate_exact_size(vec2(width, g.size().y + 26.0), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, tr(text)));
    ui.painter().rect(rect, 5.0, status_soft(status), Stroke::new(1.0, p.card_line), StrokeKind::Inside);
    let spot = part(rect, 15.0, 18.0);
    badge(ui, pos2(spot.center().x, rect.top() + 13.0 + 9.5), 17.0, status);
    let size = g.size();
    draw(ui, Rect::from_center_size(part(rect, 46.0, size.x).center(), size), g);
}

/// A short line with a badge, for a step that is or is not done.
pub fn step(ui: &mut Ui, done: bool, text: &str) {
    let p = c();
    let g = galley(ui, text, 14.0, false, if done { p.ink } else { p.muted }, f32::INFINITY);
    // One unit, so that a line break cannot part the mark from its text.
    let (rect, _) = ui.allocate_exact_size(vec2(g.size().x + 26.0, 24.0), Sense::hover());
    let spot = part(rect, 0.0, 18.0).center();
    if done {
        badge(ui, spot, 16.0, Status::Pass);
    } else {
        ui.painter().circle_stroke(spot, 7.5, Stroke::new(1.2, mix(p.muted, p.ground, 0.4)));
    }
    let size = g.size();
    draw(ui, Rect::from_center_size(part(rect, 24.0, size.x).center(), size), g);
}

// --- Readings ---

/// Label and value pairs in two columns.
pub fn rows<K: AsRef<str>, V: AsRef<str>>(ui: &mut Ui, rows: impl IntoIterator<Item = (K, V)>) {
    let width = ui.available_width();
    let first = 190.0_f32.min(width * 0.36);
    let p = c();
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for (i, (k, v)) in rows.into_iter().enumerate() {
            let key = galley(ui, k.as_ref(), 14.0, false, p.muted, first - 12.0);
            let value = galley(ui, v.as_ref(), 14.0, false, p.ink, width - first);
            let height = key.size().y.max(value.size().y) + 11.0;
            let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
            response.widget_info(|| {
                let text = format!("{}: {}", tr(k.as_ref()), tr(v.as_ref()));
                egui::WidgetInfo::labeled(egui::Role::Label, true, text)
            });
            if i > 0 {
                ui.painter().hline(rect.x_range(), rect.top(), Stroke::new(1.0, p.line));
            }
            let inner = rect.translate(vec2(0.0, 5.5));
            let (a, b) = (key.size().x, value.size().x);
            draw(ui, part(inner, 0.0, a), key);
            draw(ui, part(inner, first, b), value);
        }
    });
}

pub fn bar(ui: &mut Ui, fraction: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 12.0), Sense::hover());
    let track = Rect::from_center_size(rect.center(), vec2(rect.width(), 4.0));
    let p = ui.painter();
    p.rect_filled(track, 2.0, mix(c().ground, c().ink, 0.16));
    let width = track.width() * fraction.clamp(0.0, 1.0);
    if width > 1.0 {
        p.rect_filled(filled(track, width), 2.0, color);
    }
}

/// A ring that fills up in the direction of a clock, with a figure in the middle.
pub fn ring(ui: &mut Ui, size: f32, fraction: f32, color: Color32, figure: &str) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let (middle, radius) = (rect.center(), size / 2.0 - 4.0);
    ui.painter().circle_stroke(middle, radius, Stroke::new(5.0, mix(c().ground, c().ink, 0.12)));
    let shown = ui.ctx().animate_value_with_time(ui.scope_id().with("ring"), fraction, 0.4);
    let count = (64.0 * shown).ceil() as usize;
    if count > 0 {
        let points = (0..=count)
            .map(|i| {
                let a = std::f32::consts::TAU * shown * i as f32 / count as f32;
                middle + vec2(a.sin(), -a.cos()) * radius
            })
            .collect();
        ui.painter().add(Shape::line(points, Stroke::new(5.0, color)));
    }
    centered(ui, middle, figure, size * 0.23, true, c().ink);
}

/// One series over time, from zero, with its peak labelled.
pub fn chart(ui: &mut Ui, values: &[f32], caption: &str, unit: impl Fn(f32) -> String) {
    const HEIGHT: f32 = 130.0;
    let p = c();
    small(ui, caption);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEIGHT), Sense::hover());
    let plot = Rect::from_min_max(rect.min + vec2(0.0, 18.0), rect.max - vec2(0.0, 2.0));
    for y in [plot.bottom(), plot.center().y, plot.top()] {
        ui.painter().hline(plot.x_range(), y, Stroke::new(1.0, p.line));
    }
    let peak = values.iter().copied().fold(0.0, f32::max);
    if values.len() < 2 || peak <= 0.0 {
        centered(ui, plot.center() - vec2(0.0, 14.0), "Collecting readings", 13.0, false, p.muted);
        return;
    }
    let g = galley(ui, &unit(peak), 12.0, false, p.muted, f32::INFINITY);
    let size = g.size();
    let above = Rect::from_min_size(pos2(plot.left(), plot.top() - size.y - 2.0), vec2(plot.width(), size.y));
    draw(ui, part(above, 0.0, size.x), g);
    let points: Vec<Pos2> = values
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let x = plot.left() + plot.width() * i as f32 / (values.len() - 1) as f32;
            pos2(x, plot.bottom() - plot.height() * (v / peak))
        })
        .collect();
    let mut area = egui::Mesh::default();
    for (i, at) in points.iter().enumerate() {
        area.colored_vertex(*at, p.accent.gamma_multiply(0.22));
        area.colored_vertex(pos2(at.x, plot.bottom()), p.accent.gamma_multiply(0.03));
        if i > 0 {
            let n = i as u32 * 2;
            area.add_triangle(n - 2, n - 1, n);
            area.add_triangle(n - 1, n, n + 1);
        }
    }
    ui.painter().add(area);
    let last = points[points.len() - 1];
    ui.painter().add(Shape::line(points, Stroke::new(2.0, p.accent)));
    ui.painter().circle_filled(last, 4.0, p.accent);
}

/// Light text on a dark box, readable over any picture on the full screen.
pub fn floating_hint(ui: &Ui, at: Pos2, text: &str, opacity: f32) {
    let width = ui.max_rect().width() - 80.0;
    let g = galley(ui, text, 18.0, false, Color32::WHITE, width);
    let rect = Rect::from_center_size(at, g.size());
    let mut p = ui.painter().clone();
    p.set_opacity(opacity);
    p.rect_filled(rect.expand2(vec2(18.0, 11.0)), 8.0, Color32::from_black_alpha(215));
    p.galley(if rtl() { rect.right_top() } else { rect.left_top() }, g, Color32::WHITE);
}

// --- Grids ---

/// A key cap or grid cell.
pub fn cell(ui: &Ui, rect: Rect, fill: Color32, line: Color32) {
    ui.painter().rect(rect, 5.0, fill, Stroke::new(1.0, line), StrokeKind::Inside);
}

/// Marks grid cells that a pointer passed through, including those it skipped between frames.
pub struct Coverage {
    pub columns: usize,
    pub rows: usize,
    pub hit: Vec<bool>,
}

impl Coverage {
    pub fn new(columns: usize, rows: usize) -> Self {
        Self { columns, rows, hit: vec![false; columns * rows] }
    }

    pub fn fraction(&self) -> f32 {
        self.hit.iter().filter(|h| **h).count() as f32 / self.hit.len() as f32
    }

    pub fn mark(&mut self, area: Rect, from: Option<Pos2>, to: Pos2) {
        let from = from.unwrap_or(to);
        let steps = (from.distance(to) / 6.0).ceil().max(1.0) as usize;
        for i in 0..=steps {
            let p = from.lerp(to, i as f32 / steps as f32);
            if !area.contains(p) {
                continue;
            }
            let at = (p - area.min) / area.size();
            let column = ((at.x * self.columns as f32) as usize).min(self.columns - 1);
            let row = ((at.y * self.rows as f32) as usize).min(self.rows - 1);
            self.hit[row * self.columns + column] = true;
        }
    }

    pub fn paint(&self, ui: &Ui, area: Rect) {
        let p = c();
        let size = area.size() / vec2(self.columns as f32, self.rows as f32);
        for (i, hit) in self.hit.iter().enumerate() {
            let at = vec2((i % self.columns) as f32, (i / self.columns) as f32) * size;
            let rect = Rect::from_min_size(area.min + at, size).shrink(1.5);
            let (fill, line) = if *hit { (p.accent_soft, p.accent) } else { (p.card, p.control_line) };
            cell(ui, rect, fill, line);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bars_fill_from_the_left_in_every_language() {
        let bar = Rect::from_min_size(pos2(10.0, 0.0), vec2(100.0, 4.0));
        assert_eq!(filled(bar, 30.0).x_range(), egui::Rangef::new(10.0, 40.0));
        assert_eq!(filled(bar, 300.0), bar);
    }

    #[test]
    fn a_fast_stroke_marks_every_cell_it_crosses() {
        let area = Rect::from_min_size(pos2(0.0, 0.0), vec2(100.0, 50.0));
        let mut c = Coverage::new(10, 5);
        c.mark(area, Some(pos2(1.0, 5.0)), pos2(99.0, 5.0));
        assert_eq!(c.hit.iter().filter(|h| **h).count(), 10);
        c.mark(area, None, pos2(500.0, 500.0));
        assert_eq!(c.fraction(), 0.2);
    }

    /// 4.5 to 1 is the accepted least for text of this size.
    #[test]
    fn text_is_readable_in_both_themes() {
        for p in [LIGHT, DARK] {
            for (on, under) in [
                (p.ink, p.ground), (p.ink, p.card), (p.muted, p.ground), (p.muted, p.card),
                (p.on_accent, p.accent), (p.accent, p.card),
                (p.ink, p.pass_soft), (p.ink, p.warn_soft), (p.ink, p.fail_soft), (p.ink, p.skip_soft),
                (p.pass, p.card), (p.warn, p.card), (p.fail, p.card),
            ] {
                assert!(contrast(on, under) >= 4.5, "{on:?} on {under:?} is {}", contrast(on, under));
            }
        }
    }

    #[test]
    fn an_unreadable_windows_accent_is_not_used() {
        let yellow = Some([[0xFF, 0xF0, 0x40]; 8]);
        assert_eq!(with_accent(LIGHT, yellow).accent, LIGHT.accent);
        let green = Some([[0x10, 0x60, 0x20]; 8]);
        assert_eq!(with_accent(LIGHT, green).accent, hex(0x106020));
    }
}
