//! A video of YouTube or a post of Instagram in the window for new downloads: its picture and name,
//! and the choice of quality, sound and subtitles.

use crate::downloads::{self as fetching, Kind, Order};
use crate::files::size_text;
use crate::fluent::{self, Words, line};
use crate::i18n::tr;
use crate::icons::Icon;
use crate::media::library;
use crate::media::sites::{self, Page, SOUND};
use crate::media::tags;
use crate::model::Status;
use crate::pages::player::clock;
use crate::ui;
use eframe::egui::{self, Color32, ColorImage, Margin, Rect, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, TextureHandle, Ui, pos2, vec2};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

/// What can be asked of many videos at once. Each takes the best it has up to that.
const HEIGHTS: [u32; 7] = [0, 2160, 1440, 1080, 720, 480, 360];

/// What the user wants of videos: as it was the last time.
pub struct Liking {
    pub word: String,
    pub titles: String,
    touched: bool,
}

impl Liking {
    pub fn new() -> Self {
        let settings = fetching::manager().settings();
        Self { word: sites::height_word(settings.height), titles: settings.titles.clone(), touched: false }
    }

    /// Keeps it for the next time.
    pub fn save(&self) {
        if !self.touched {
            return;
        }
        let manager = fetching::manager();
        let mut settings = (*manager.settings()).clone();
        // Sound alone is wanted now and then, and not as a rule.
        if let Some(height) = sites::height_in(&self.word) {
            settings.height = height;
        }
        settings.titles = self.titles.clone();
        manager.order(Order::Settings(Box::new(settings)));
    }

    fn choose(&mut self, word: &str) {
        (self.word, self.touched) = (word.to_owned(), true);
    }

    /// The choice for several videos.
    pub fn for_many(&mut self, ui: &mut Ui) {
        ui::text(ui, "Quality, at most", 13.0, false, ui::c().muted);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            for height in HEIGHTS {
                let word = sites::height_word(height);
                let name = if height == 0 { Words::ours("The best") } else { Words::Name(format!("{height}p")) };
                if fluent::chip(ui, &name, "", self.word == word) {
                    self.choose(&word);
                }
            }
            if fluent::chip(ui, &Words::ours("Only sound"), "", self.word == SOUND) {
                self.choose(SOUND);
            }
        });
    }
}

enum Picture {
    Comes(Receiver<Option<ColorImage>>),
    Here(Option<TextureHandle>),
}

/// What was found on such a page.
pub struct Shown {
    pub page: Arc<Page>,
    pub ticks: Vec<bool>,
    picture: Picture,
}

impl Shown {
    pub fn new(ctx: &egui::Context, page: Arc<Page>) -> Self {
        let (tell, answer) = channel();
        let (address, wake, here) = (page.picture.clone(), ctx.clone(), ctx.viewport_id());
        if !address.is_empty() {
            std::thread::spawn(move || {
                let _ = tell.send(sites::picture(&address).and_then(|b| tags::picture_in(b, 480)));
                wake.request_repaint_of(here);
            });
        }
        Self { ticks: vec![true; page.parts.len()], page, picture: Picture::Comes(answer) }
    }

    pub fn is_live(&self) -> bool {
        self.page.live.is_some()
    }

    /// Several videos or pictures, of which the user may want some.
    pub fn is_many(&self) -> bool {
        self.page.parts.len() > 1
    }

    fn is_youtube(&self) -> bool {
        self.page.link.starts_with("https://www.youtube.com/")
    }

    pub fn is_ready(&self) -> bool {
        !self.is_live() && (self.page.parts.is_empty() || self.ticks.contains(&true))
    }

    /// The link of the one video, with what was chosen of it.
    pub fn link(&self, liking: &Liking) -> String {
        match &self.page.parts[..] {
            [] if self.is_live() => self.page.link.clone(),
            [] => sites::with(&self.page.link, &self.word(liking)),
            [part, ..] => part.link.clone(),
        }
    }

    /// What this one has of what is wanted.
    fn word(&self, liking: &Liking) -> String {
        self.page.nearest(&liking.word).map_or_else(|| liking.word.clone(), |c| c.word)
    }

    pub fn size(&self, liking: &Liking) -> Option<u64> {
        let files = self.page.files_for(&self.word(liking));
        Some(files.iter().map(|f| f.size).sum()).filter(|s| *s > 0 && !self.is_live())
    }

    pub fn kind(&self, liking: &Liking) -> Kind {
        match self.page.parts.iter().zip(&self.ticks).find(|p| *p.1) {
            _ if self.is_youtube() && liking.word == SOUND => Kind::Music,
            Some((part, _)) if !part.film => Kind::of(&part.name),
            _ => Kind::Video,
        }
    }

    /// Whether the one of it can be played while it comes.
    pub fn plays(&self) -> bool {
        !self.is_many() && self.page.parts.first().is_none_or(|p| p.film)
    }

    /// Each link with the name of its file and its size.
    pub fn wanted(&self, name: &str, liking: &Liking) -> Vec<(String, String, Option<u64>)> {
        if !self.is_many() {
            let link = self.link(liking);
            let theirs = self.page.name_for(&link);
            let name = match (name.trim(), theirs.rsplit_once('.')) {
                ("", _) => theirs,
                (name, Some((_, end))) => format!("{name}.{end}"),
                (name, None) => name.to_owned(),
            };
            return vec![(link, name, self.size(liking))];
        }
        let chosen = self.page.parts.iter().zip(&self.ticks).filter(|p| *p.1).map(|p| p.0);
        chosen.map(|p| {
            let film = sites::is_youtube(&p.link);
            let link = if film { sites::with(&p.link, &liking.word) } else { p.link.clone() };
            let end = if liking.word == SOUND { "m4a" } else { "mp4" };
            (link, if film { format!("{}.{end}", p.name) } else { p.name.clone() }, None)
        }).collect()
    }

    fn picture(&mut self, ui: &Ui) -> Option<TextureHandle> {
        if let Picture::Comes(answer) = &self.picture
            && let Ok(image) = answer.try_recv()
        {
            let load = |i| ui.ctx().load_texture(format!("page {}", self.page.link), i, egui::TextureOptions::LINEAR);
            self.picture = Picture::Here(image.map(load));
        }
        match &self.picture {
            Picture::Here(t) => t.clone(),
            Picture::Comes(_) => None,
        }
    }

    pub fn show(&mut self, ui: &mut Ui, name: &mut String, liking: &mut Liking) {
        let p = ui::c();
        let youtube = self.is_youtube();
        let (whole, _) = ui.allocate_exact_size(vec2(ui.available_width(), 108.0), Sense::hover());
        let place = ui::part(whole, 0.0, 192.0);
        match self.picture(ui) {
            Some(t) => {
                ui.painter().rect_filled(place, 8.0, Color32::BLACK);
                let size = t.resolution_vec2();
                let scale = (place.width() / size.x).max(place.height() / size.y).min(if size.y > size.x { place.height() / size.y } else { f32::INFINITY });
                fluent::picture(ui, Rect::from_center_size(place.center(), (size * scale).min(place.size())), &t, if size.y > size.x { 0.0 } else { 8.0 }, Color32::WHITE);
            }
            None => fluent::no_picture(ui, place, Icon::AppVideo, 8.0),
        }
        if self.page.seconds > 0 {
            let text = clock(self.page.seconds as f64);
            let g = ui.painter().layout_no_wrap(text, egui::FontId::proportional(12.0), Color32::WHITE);
            let end = Rect::from_min_max(place.right_bottom() - g.size() - vec2(16.0, 10.0), place.right_bottom() - vec2(6.0, 6.0));
            ui.painter().rect_filled(end, 4.0, Color32::from_black_alpha(190));
            ui.painter().galley(end.center() - g.size() / 2.0, g, Color32::WHITE);
        }
        let text = ui::part(whole, 206.0, whole.width() - 206.0);
        let mut below = text.top() + 6.0;
        if self.is_many() || self.is_live() {
            line(ui, text.with_min_y(below), &Words::Name(self.page.title.clone()), 16.0, true, p.ink);
            below += 30.0;
        } else {
            let field = Rect::from_min_size(pos2(text.left(), text.top()), vec2(text.width(), 34.0));
            fluent::within(ui, field, ui::column(), |ui| {
                let field = TextEdit::singleline(name).margin(Margin::symmetric(10, 7)).desired_width(f32::INFINITY);
                ui.add(field).widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, tr("Name of the file")));
            });
            below += 40.0;
        }
        if !self.page.author.is_empty() {
            line(ui, text.with_min_y(below), &Words::Name(self.page.author.clone()), 14.0, false, p.muted);
            below += 24.0;
        }
        line(ui, text.with_min_y(below), &Words::Name(if youtube { "YouTube" } else { "Instagram" }.into()), 13.0, false, p.muted);

        ui.add_space(4.0);
        match () {
            _ if self.is_live() => ui::notice(ui, Status::Pass, "This is a live broadcast. It can be watched here, and saved once it is over."),
            _ if self.is_many() => {
                if youtube {
                    liking.for_many(ui);
                }
                self.list(ui, youtube);
            }
            _ if youtube => self.qualities(ui, liking),
            _ => {}
        }
    }

    fn qualities(&mut self, ui: &mut Ui, liking: &mut Liking) {
        let p = ui::c();
        let word = self.word(liking);
        ui::text(ui, "Quality", 13.0, false, p.muted);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            for choice in self.page.choices() {
                if fluent::chip(ui, &Words::Name(choice.name), &size_text(choice.size), word == choice.word) {
                    liking.choose(&choice.word);
                }
            }
            if let Some(sound) = self.page.sound()
                && fluent::chip(ui, &Words::ours("Only sound"), &size_text(sound.size), word == SOUND)
            {
                liking.choose(SOUND);
            }
        });
        if self.page.titles.is_empty() || word == SOUND {
            return;
        }
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(vec2(70.0, 32.0), super::near_row(), |ui| ui::text(ui, "Subtitles", 13.0, false, p.muted));
            let now = self.page.titles_in(&liking.titles);
            let button = opener(ui, &now.map_or_else(|| Words::ours("None"), |t| Words::Name(t.name.clone())), "Subtitles");
            let mut chosen = None;
            fluent::menu(&button, false, |ui| {
                if fluent::item(ui, now.is_none().then_some(DONE), &Words::ours("None")) {
                    chosen = Some(String::new());
                }
                ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                    for t in &self.page.titles {
                        if fluent::item(ui, (now == Some(t)).then_some(DONE), &Words::Name(t.name.clone())) {
                            chosen = Some(t.code.clone());
                        }
                    }
                });
            });
            if let Some(code) = chosen {
                (liking.titles, liking.touched) = (code, true);
            }
        });
    }

    fn list(&mut self, ui: &mut Ui, youtube: bool) {
        let p = ui::c();
        let on = self.ticks.iter().filter(|t| **t).count();
        let text = if youtube { format!("{on} of {} videos", self.ticks.len()) } else { format!("{on} of {} files", self.ticks.len()) };
        if let Some(all) = ui::tick_all(ui, on, self.ticks.len(), &text) {
            self.ticks.fill(all);
        }
        const HIGH: f32 = 32.0;
        let height = (self.ticks.len() as f32 * HIGH + 10.0).clamp(70.0, 190.0);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        ui.painter().rect(rect, 5.0, p.ground, Stroke::new(1.0, p.card_line), StrokeKind::Inside);
        fluent::within(ui, rect.shrink(4.0), ui::column(), |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ScrollArea::vertical().id_salt("parts").auto_shrink(false).show_rows(ui, HIGH, self.ticks.len(), |ui, rows| {
                for i in rows {
                    let part = &self.page.parts[i];
                    let name = if youtube { part.name.clone() } else { library::title(&part.name) };
                    let (row, response) = ui.allocate_exact_size(vec2(ui.available_width(), HIGH), Sense::click());
                    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, self.ticks[i], &name));
                    if response.clicked() {
                        self.ticks[i] = !self.ticks[i];
                    }
                    if response.hovered() {
                        ui.painter().rect_filled(row, 4.0, p.ink.gamma_multiply(0.05));
                    }
                    if response.has_focus() {
                        ui::focus_ring(ui, row.shrink(1.0));
                    }
                    ui::tick_box(ui, ui::part(row, 6.0, 18.0).center(), self.ticks[i], false);
                    let kind = if part.film { Kind::Video } else { Kind::of(&part.name) };
                    ui::glyph(ui, ui::part(row, 34.0, 18.0).center(), kind.glyph(), 15.0, p.muted);
                    let text = ui::part(row, 60.0, row.width() - 78.0);
                    line(ui, text.with_min_y(row.top() + 6.0), &Words::Name(name), 14.0, false, p.ink);
                }
            });
        });
    }
}

const DONE: char = '\u{E73E}';


/// A button that shows what is chosen and opens a menu.
fn opener(ui: &mut Ui, text: &Words, name: &str) -> egui::Response {
    let p = ui::c();
    let laid = fluent::fitted(ui, text, 14.0, false, p.ink, 260.0);
    let size = laid.0.size();
    let (rect, response) = ui.allocate_exact_size(vec2((size.x + 46.0).max(120.0), 32.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, tr(name)));
    let fill = if response.hovered() { ui::mix(p.control, p.ink, 0.04) } else { p.control };
    ui.painter().rect(rect, 5.0, fill, Stroke::new(1.0, p.control_line), StrokeKind::Inside);
    ui::draw_as_is(ui, Rect::from_center_size(ui::part(rect, 12.0, size.x).center(), size), laid);
    ui::glyph(ui, ui::part(rect, rect.width() - 26.0, 14.0).center(), '\u{E70D}', 11.0, p.muted);
    if response.has_focus() {
        ui::focus_ring(ui, rect);
    }
    response
}
