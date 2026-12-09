//! The page of the wallpapers: pictures from the internet to choose from, one of them in large, and what comes by itself.

use crate::fluent::{self, Words, line};
use crate::i18n::{self, tr};
use crate::icons::Icon;
use crate::job::Later;
use crate::model::Status;
use crate::ui;
use crate::wallpaper::{self, Found, Picture, Settings, Source, What, sources};
use crate::win;
use eframe::egui::{self, Align2, Color32, CursorIcon, Key, Margin, Rect, Sense, TextEdit, TextureHandle, TextureOptions, Ui, Vec2, pos2, vec2};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

const GAP: f32 = 14.0;
const UNDER: f32 = 46.0;
/// So many pictures are fetched at a time, and so many stay in memory.
const AT_ONCE: usize = 8;
const MOST: usize = 120;
const TIMES: [u32; 4] = [0, 1, 6, 24];
/// After the sources comes the tab of the pictures that the user keeps.
const KEPT: usize = Source::ALL.len();

enum Load {
    Comes(Receiver<Option<egui::ColorImage>>),
    Here(Option<TextureHandle>),
}

/// Pictures of the internet, each fetched once. They stay in memory only, and never go to the drive.
#[derive(Default)]
struct Pictures(HashMap<String, (Load, Instant)>);

impl Pictures {
    /// Takes in what has come, also for a tab that is not shown any more: it must not hold up the others.
    fn hear(&mut self, ctx: &egui::Context) {
        for (load, _) in self.0.values_mut() {
            if let Load::Comes(answer) = load
                && let Ok(image) = answer.try_recv()
            {
                *load = Load::Here(image.map(|i| ctx.load_texture("wallpaper", i, TextureOptions::LINEAR)));
            }
        }
    }

    /// `Err` says that there is none, `Ok(None)` that it is on its way.
    fn get(&mut self, ctx: &egui::Context, url: &str, side: u32) -> Result<Option<TextureHandle>, ()> {
        if !self.0.contains_key(url) {
            if self.0.values().filter(|l| matches!(l.0, Load::Comes(_))).count() >= AT_ONCE {
                return Ok(None);
            }
            if self.0.len() >= MOST {
                let oldest = self.0.iter().min_by_key(|l| l.1.1).map(|l| l.0.clone());
                oldest.and_then(|o| self.0.remove(&o));
            }
            let (tell, answer) = channel();
            let (address, wake) = (url.to_owned(), ctx.clone());
            std::thread::spawn(move || {
                let _ = tell.send(sources::look(&address, side));
                wake.request_repaint();
            });
            self.0.insert(url.to_owned(), (Load::Comes(answer), Instant::now()));
        }
        let Some((load, seen)) = self.0.get_mut(url) else { return Ok(None) };
        *seen = Instant::now();
        match load {
            Load::Comes(_) => Ok(None),
            Load::Here(t) => t.clone().map(Some).ok_or(()),
        }
    }
}

/// The name of a picture or of who made it, in the direction of its own language, at the reading side of the page.
fn name(ui: &Ui, rect: Rect, text: &str, size: f32, strong: bool, color: Color32) {
    let rtl = i18n::is_rtl(text);
    let lay = |t: &str| i18n::layout_way(ui.painter(), t, ui::font(size, strong), color, f32::INFINITY, rtl);
    let mut g = lay(text);
    if g.size().x > rect.width() {
        let chars: Vec<char> = text.chars().collect();
        let cut = |n: usize| lay(&(chars[..n].iter().collect::<String>().trim_end().to_owned() + "…"));
        let (mut low, mut high) = (0, chars.len());
        while low < high {
            let middle = (low + high).div_ceil(2);
            if cut(middle).size().x <= rect.width() { low = middle } else { high = middle - 1 }
        }
        g = cut(low);
    }
    ui.painter().galley(ui::part(rect, 0.0, g.size().x).left_top(), g, color);
}

#[derive(Default)]
struct List {
    /// It began in the middle of the alphabet, so that not always the same ones come first.
    round: bool,
    pictures: Vec<Picture>,
    more: Option<String>,
    coming: Option<Receiver<Result<Found, String>>>,
    asked: bool,
    fault: Option<String>,
}

impl List {
    fn ask(&mut self, ctx: &egui::Context, source: Source, what: What) {
        let (tell, answer) = channel();
        if !self.asked && source == Source::Commons && matches!(what, What::Theme(_)) {
            let [letter] = crate::together::random_bytes::<1>();
            (self.round, self.more) = (true, Some(format!("letter {}", (b'A' + letter % 20) as char)));
        }
        let (more, wake) = (self.more.clone().unwrap_or_default(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tell.send(sources::find(source, &what, &more));
            wake.request_repaint();
        });
        (self.asked, self.fault, self.coming) = (true, None, Some(answer));
    }

    fn hear(&mut self) {
        let Some(answer) = self.coming.as_ref().and_then(|c| c.try_recv().ok()) else { return };
        self.coming = None;
        match answer {
            Ok(found) => {
                for p in found.pictures {
                    if !self.pictures.iter().any(|k| k.id == p.id) {
                        self.pictures.push(p);
                    }
                }
                self.more = found.more;
                if self.more.is_none() && std::mem::take(&mut self.round) {
                    self.more = Some("letter ".into());
                }
            }
            Err(why) => self.fault = Some(why),
        }
    }
}

/// What is done with a picture on another thread.
enum Work {
    Put(Receiver<Result<(), String>>),
    Save(Receiver<Result<PathBuf, String>>),
    Back(Receiver<Result<(), String>>),
}

#[derive(Default)]
pub struct Page {
    now: Later<Option<Settings>>,
    looked: Option<Instant>,
    tab: usize,
    themes: [usize; Source::ALL.len()],
    /// In the field, and what was looked for with it.
    words: String,
    search: Option<String>,
    lists: HashMap<(Source, What), List>,
    pictures: Pictures,
    /// The one that is shown large, and its place in the list.
    open: Option<Picture>,
    work: Option<Work>,
    note: Option<(Status, String)>,
    saved: Option<PathBuf>,
}

impl Page {
    pub fn enter(&mut self) {
        self.looked = None;
    }

    pub fn leave(&mut self) {
        self.pictures = Pictures::default();
        self.open = None;
        self.note = None;
    }

    /// Whether new ones come by themselves.
    pub fn is_on(&mut self) -> bool {
        self.now.get().as_ref().is_some_and(|s| s.every > 0)
    }

    pub fn refresh(&mut self, ctx: &egui::Context, after: Duration) {
        if self.looked.is_none_or(|t| t.elapsed() > after) {
            self.looked = Some(Instant::now());
            self.now.look(ctx, || Some(Settings::load()));
        }
    }

    fn change(&mut self, ctx: &egui::Context, what: impl FnOnce() + Send + 'static) {
        self.looked = Some(Instant::now());
        self.now.look(ctx, || {
            what();
            Some(Settings::load())
        });
    }

    /// For the picture tour: the next thing to look at.
    pub fn tour_on(&mut self) {
        let first = self.shown().first().cloned();
        match (self.tab, &self.open) {
            (0, None) => self.open = first,
            (at, _) => (self.open, self.tab) = (None, (at + 1).min(KEPT)),
        }
    }

    fn work(&mut self, ctx: &egui::Context, now: Option<&Settings>) {
        let done = match &self.work {
            Some(Work::Put(r) | Work::Back(r)) => r.try_recv().ok(),
            Some(Work::Save(r)) => r.try_recv().ok().map(|a| a.map(|file| self.saved = Some(file))),
            None => None,
        };
        if let Some(done) = done {
            self.work = None;
            self.note = done.err().map(|why| (Status::Warn, why));
            self.change(ctx, || {});
        }
        // Somebody turned it off in the meantime, or a new one came.
        if now.is_some_and(|s| s.every > 0) {
            self.refresh(ctx, Duration::from_secs(5));
        }
    }

    fn put(&mut self, ctx: &egui::Context, picture: &Picture) {
        if self.work.is_some() {
            return;
        }
        let (tell, answer) = channel();
        let (p, wake) = (picture.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tell.send(wallpaper::put(&p));
            wake.request_repaint();
        });
        (self.note, self.work) = (None, Some(Work::Put(answer)));
    }

    fn save(&mut self, ctx: &egui::Context, picture: &Picture) {
        if self.work.is_some() {
            return;
        }
        let (tell, answer) = channel();
        let (p, wake) = (picture.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tell.send(wallpaper::save(&p));
            wake.request_repaint();
        });
        (self.note, self.saved, self.work) = (None, None, Some(Work::Save(answer)));
    }

    fn back(&mut self, ctx: &egui::Context) {
        if self.work.is_some() {
            return;
        }
        let (tell, answer) = channel();
        let wake = ctx.clone();
        std::thread::spawn(move || {
            let _ = tell.send(wallpaper::own_back());
            wake.request_repaint();
        });
        (self.note, self.work) = (None, Some(Work::Back(answer)));
    }

    fn key(&self) -> Option<(Source, What)> {
        let source = *Source::ALL.get(self.tab)?;
        let what = match &self.search {
            Some(words) if source.can_search() => What::Words(words.clone()),
            _ => What::Theme(self.themes[self.tab]),
        };
        Some((source, what))
    }

    fn shown(&mut self) -> Vec<Picture> {
        match self.key() {
            Some(key) => self.lists.get(&key).map(|l| l.pictures.clone()).unwrap_or_default(),
            None => self.now.get().as_ref().map(|s| s.kept.clone()).unwrap_or_default(),
        }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.refresh(&ctx, Duration::from_secs(60));
        let now = self.now.get().clone();
        self.work(&ctx, now.as_ref());
        self.pictures.hear(&ctx);
        ui::title_with(ui, Some(Icon::AppWallpaper), "Wallpapers", "Free pictures from the internet for your desktop.");
        let now = now.unwrap_or_default();
        self.by_itself(ui, &ctx, &now);
        if let (None, Some((status, why))) = (&self.open, &self.note) {
            ui::notice(ui, *status, why);
        }
        ui.add_space(4.0);

        let mut names: Vec<&str> = Source::ALL.iter().map(|s| s.name()).collect();
        names.push("Kept");
        if fluent::tabs(ui, &names, &mut self.tab) {
            self.note = None;
        }
        self.choices(ui);
        let key = self.key();
        if let Some(key) = &key {
            ui::small(ui, key.0.note());
            let list = self.lists.entry(key.clone()).or_default();
            list.hear();
            if !list.asked {
                list.ask(&ctx, key.0, key.1.clone());
            }
        }
        ui.add_space(2.0);
        let shown = self.shown();
        self.grid(ui, &ctx, &shown, &now);
        match &key {
            Some(key) => self.end_of_list(ui, &ctx, key, shown.len()),
            None if shown.is_empty() => nothing(ui, "Nothing is kept yet", "Open a picture and press the heart. Then it is here."),
            None => {}
        }
        self.large(&ctx, &shown, &now);
    }

    /// What comes without being asked for, and the way back.
    fn by_itself(&mut self, ui: &mut Ui, ctx: &egui::Context, now: &Settings) {
        ui.spacing_mut().item_spacing.y = 4.0;
        ui::setting(ui, Some(Icon::Automatic), "A new picture by itself", "It stops when you choose another wallpaper in Windows.", 330.0, |ui| {
            let mut at = TIMES.iter().position(|t| *t == now.every).unwrap_or(0);
            if ui::choice(ui, &["Off", "Every hour", "6 hours", "Every day"], &mut at) {
                let from = now.from;
                self.change(ctx, move || wallpaper::turn(TIMES[at], from));
            }
        });
        if now.every > 0 {
            ui::setting(ui, Some(Icon::AppWallpaper), "Where it comes from", "", 400.0, |ui| {
                let mut at = Source::ALL.iter().position(|s| *s == now.from).unwrap_or(0);
                if ui::choice(ui, &Source::ALL.map(Source::name), &mut at) {
                    let every = now.every;
                    self.change(ctx, move || wallpaper::turn(every, Source::ALL[at]));
                }
            });
        }
        if let (Some(picture), Some(_)) = (&now.now, &now.before) {
            // The name of a picture is no text of the program.
            let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 62.0), Sense::hover());
            let p = ui::c();
            ui.painter().rect(row, 5.0, p.card, egui::Stroke::new(1.0, p.card_line), egui::StrokeKind::Inside);
            let place = ui::part(row, 14.0, 74.0).shrink2(vec2(0.0, 10.0));
            match self.pictures.get(ctx, &picture.small, 480) {
                Ok(Some(t)) => fluent::picture(ui, place, &t, 4.0, Color32::WHITE),
                _ => fluent::no_picture(ui, place, Icon::AppWallpaper, 4.0),
            }
            let text = ui::part(row, 102.0, row.width() - 102.0 - 250.0);
            name(ui, text.with_min_y(row.top() + 12.0), &picture.title, 14.0, true, p.ink);
            line(ui, text.with_min_y(row.top() + 33.0), &Words::Name(credit(picture)), 12.5, false, p.muted);
            let end = ui::part(row, row.width() - 244.0, 230.0);
            let (mut open, mut back) = (false, false);
            fluent::within(ui, end, ui::from_far(), |ui| {
                back = ui::secondary(ui, "My own one back").clicked();
                open = ui::quiet(ui, None, "Show", "").clicked();
            });
            if open {
                self.open = Some(picture.clone());
            }
            if back {
                self.back(ctx);
            }
        }
        ui.spacing_mut().item_spacing.y = 8.0;
    }

    /// The themes of a source and the field to search it.
    fn choices(&mut self, ui: &mut Ui) {
        let Some(source) = Source::ALL.get(self.tab).copied().filter(|s| s.can_search()) else { return };
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            let field = TextEdit::singleline(&mut self.words)
                .hint_text(tr("Search, in English"))
                .align(Align2([ui::near(), egui::Align::Center]))
                .margin(Margin::symmetric(10, 7))
                .desired_width(190.0);
            let response = ui.add(field);
            if response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                self.search = Some(self.words.trim().to_owned()).filter(|w| !w.is_empty());
            }
            if self.search.is_some() && fluent::icon_button(ui, '\u{E894}', "End the search", false).clicked() {
                (self.search, self.words) = (None, String::new());
            }
            for (i, (name, _)) in source.themes().iter().enumerate() {
                if fluent::chip(ui, &Words::ours(*name), "", self.search.is_none() && self.themes[self.tab] == i) {
                    (self.themes[self.tab], self.search, self.words) = (i, None, String::new());
                }
            }
        });
    }

    fn grid(&mut self, ui: &mut Ui, ctx: &egui::Context, shown: &[Picture], now: &Settings) {
        let width = ui.available_width();
        let columns = (((width + GAP) / (220.0 + GAP)) as usize).clamp(2, 4);
        let wide = ((width - GAP * (columns - 1) as f32) / columns as f32).floor();
        let high = (wide * 9.0 / 16.0).round() + UNDER;
        let p = ui::c();
        ui.spacing_mut().item_spacing.y = 10.0;
        // Places for those that are on their way, so that nothing jumps when they come.
        let empty = self.key().and_then(|k| self.lists.get(&k)).is_some_and(|l| l.coming.is_some()) as usize * if shown.is_empty() { 3 * columns } else { 0 };
        for row in 0..(shown.len() + empty).div_ceil(columns) {
            let (line_of, _) = ui.allocate_exact_size(vec2(width, high), Sense::hover());
            if !ui.is_rect_visible(line_of) {
                continue;
            }
            for i in 0..columns {
                let cell = ui::part(line_of, i as f32 * (wide + GAP), wide);
                let image = cell.with_max_y(cell.bottom() - UNDER);
                let Some(picture) = shown.get(row * columns + i) else {
                    if shown.is_empty() {
                        waiting(ui, image, i);
                    }
                    continue;
                };
                let response = ui.interact(cell, ui.scope_id().with(("wallpaper", &picture.id)), Sense::click());
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &picture.title));
                let lit = ctx.animate_bool(response.id, response.hovered());
                if lit > 0.0 {
                    fluent::shade(ui, image, fluent::ROUND, 0.5 * lit);
                }
                match self.pictures.get(ctx, &picture.small, 480) {
                    Ok(Some(t)) => {
                        let come = ctx.animate_bool_with_time(response.id.with("here"), true, 0.2);
                        ui.painter().rect_filled(image, fluent::ROUND, ui::mix(p.card, p.ink, 0.06));
                        fluent::picture(ui, image, &t, fluent::ROUND, Color32::WHITE.gamma_multiply(come));
                    }
                    Ok(None) => waiting(ui, image, i),
                    Err(()) => fluent::no_picture(ui, image, Icon::AppWallpaper, fluent::ROUND),
                }
                let edge = egui::Stroke::new(1.0 + lit, if lit > 0.0 { p.accent.gamma_multiply(lit) } else { fluent::edge(0.0) });
                ui.painter().rect_stroke(image, fluent::ROUND, edge, egui::StrokeKind::Inside);
                let is_now = now.now.as_ref().is_some_and(|n| (n.source, &n.id) == (picture.source, &picture.id));
                let marks = [(is_now, '\u{E73E}', p.accent, p.on_accent), (now.keeps(picture), '\u{EB52}', Color32::from_black_alpha(150), Color32::WHITE)];
                for (n, (_, symbol, ground, ink)) in marks.into_iter().filter(|m| m.0).enumerate() {
                    let at = ui::part(image, 10.0 + 30.0 * n as f32, 24.0).with_min_y(image.top() + 10.0).left_top() + Vec2::splat(12.0);
                    ui.painter().circle_filled(at, 12.0, ground);
                    ui::glyph(ui, at, symbol, 11.0, ink);
                }
                let under = cell.with_min_y(image.bottom() + 6.0);
                name(ui, under, &picture.title, 13.5, true, p.ink);
                name(ui, under.with_min_y(under.top() + 19.0), &picture.by, 12.0, false, p.muted);
                if response.has_focus() {
                    ui::focus_ring(ui, cell.expand(3.0));
                }
                if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    (self.open, self.note, self.saved) = (Some(picture.clone()), None, None);
                }
            }
        }
        ui.spacing_mut().item_spacing.y = 8.0;
    }

    fn end_of_list(&mut self, ui: &mut Ui, ctx: &egui::Context, key: &(Source, What), count: usize) {
        let Some(list) = self.lists.get_mut(key) else { return };
        if let Some(why) = &list.fault {
            ui::notice(ui, Status::Warn, why);
            if ui::secondary(ui, "Try again").clicked() {
                list.ask(ctx, key.0, key.1.clone());
            }
        } else if list.coming.is_some() {
            if count > 0 {
                ui::working(ui, "More pictures are coming…");
            }
        } else if count == 0 && list.more.is_none() {
            nothing(ui, "No picture was found", "Try another word. The sources understand English best.");
        } else if list.more.is_some() {
            // It goes on by itself when the end comes into view, or with the button.
            if ui::secondary(ui, "More pictures").clicked() || count < 6 {
                list.ask(ctx, key.0, key.1.clone());
            }
        }
    }

    /// One picture in large, with what can be done with it.
    fn large(&mut self, ctx: &egui::Context, shown: &[Picture], now: &Settings) {
        let Some(picture) = self.open.clone() else { return };
        let room = ctx.content_rect().size();
        let width = 860.0_f32.min(room.x - 80.0).min((room.y - 270.0).max(200.0) * 16.0 / 9.0).max(420.0);
        let at = shown.iter().position(|p| (p.source, &p.id) == (picture.source, &picture.id));
        let (mut step, mut closes) = (0_isize, false);
        let is_now = now.now.as_ref().is_some_and(|n| (n.source, &n.id) == (picture.source, &picture.id));
        let away = fluent::dialog(ctx, "wallpaper large", width, |ui| {
            let p = ui::c();
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), (ui.available_width() * 9.0 / 16.0).round()), Sense::hover());
            ui.painter().rect_filled(rect, fluent::ROUND, ui::mix(p.card, p.ink, 0.06));
            // The small one is there already.
            let small = self.pictures.get(ctx, &picture.small, 480);
            let middle = self.pictures.get(ctx, &picture.middle, 1280);
            match (&middle, &small) {
                (Ok(Some(t)), _) | (_, Ok(Some(t))) => fluent::picture(ui, rect, t, fluent::ROUND, Color32::WHITE),
                (Err(()), _) => fluent::no_picture(ui, rect, Icon::AppWallpaper, fluent::ROUND),
                _ => {}
            }
            if matches!(middle, Ok(None)) {
                ui::spinner_at(ui, rect.center(), 26.0);
            }
            if let Some(at) = at {
                let ends = [(at > 0, -1, "The one before"), (at + 1 < shown.len(), 1, "The next one")];
                for (there, way, hint) in ends {
                    // Right to left, the next one is at the left.
                    let left = (way < 0) != i18n::farsi();
                    let x = if left { rect.left() + 30.0 } else { rect.right() - 30.0 };
                    let button = Rect::from_center_size(pos2(x, rect.center().y), Vec2::splat(38.0));
                    let key = if left { Key::ArrowLeft } else { Key::ArrowRight };
                    if !there {
                        continue;
                    }
                    let response = ui.interact(button, ui.scope_id().with(("step", way)), Sense::click());
                    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr(hint)));
                    let dark = if response.hovered() { 200 } else { 120 };
                    ui.painter().circle_filled(button.center(), 19.0, Color32::from_black_alpha(dark));
                    ui::glyph(ui, button.center(), if left { '\u{E76B}' } else { '\u{E76C}' }, 14.0, Color32::WHITE);
                    if response.has_focus() {
                        ui.painter().circle_stroke(button.center(), 21.0, egui::Stroke::new(2.0, Color32::WHITE));
                    }
                    if ui::tip(response, hint).on_hover_cursor(CursorIcon::PointingHand).clicked() || ui.input(|i| i.key_pressed(key)) {
                        step = way;
                    }
                }
            }
            ui.add_space(4.0);
            let (words, _) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::hover());
            name(ui, words, &picture.title, 17.0, true, p.ink);
            line(ui, words.with_min_y(words.top() + 25.0), &Words::Name(credit(&picture)), 13.0, false, p.muted);
            if let Some((status, why)) = &self.note {
                ui::notice(ui, *status, why);
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                match &self.work {
                    Some(Work::Put(..)) => ui::working(ui, "The picture is coming…"),
                    Some(_) => ui::working(ui, "One moment…"),
                    None if is_now => ui::step(ui, true, "This is your wallpaper"),
                    None => {
                        if ui::primary(ui, "Set as wallpaper").clicked() {
                            self.put(ctx, &picture);
                        }
                    }
                }
                if self.work.is_none() {
                    // Bing allows its pictures only as a wallpaper.
                    match &self.saved {
                        Some(file) => {
                            if ui::secondary(ui, "Show in folder").clicked() {
                                let _ = crate::explorer::reveal(&file.to_string_lossy());
                            }
                        }
                        None if picture.source != Source::Bing => {
                            if ui::secondary(ui, "Save the picture").clicked() {
                                self.save(ctx, &picture);
                            }
                        }
                        None => {}
                    }
                }
                ui.with_layout(ui::from_far(), |ui| {
                    if fluent::icon_button(ui, '\u{E8BB}', "Close", false).clicked() {
                        closes = true;
                    }
                    if picture.page.starts_with("https://") && fluent::icon_button(ui, '\u{E774}', "Open its page in the browser", false).clicked() {
                        let _ = win::shell_open(&picture.page);
                    }
                    let kept = now.keeps(&picture);
                    let (heart, hint) = if kept { ('\u{EB52}', "Do not keep it any more") } else { ('\u{EB51}', "Keep it") };
                    if fluent::icon_button(ui, heart, hint, kept).clicked() {
                        let p = picture.clone();
                        self.change(ctx, move || wallpaper::keep(&p));
                    }
                });
            });
        });
        if let Some(next) = at.and_then(|a| shown.get(a.checked_add_signed(step)?)).filter(|_| step != 0) {
            (self.open, self.note, self.saved) = (Some(next.clone()), None, None);
        } else if away || closes {
            (self.open, self.note, self.saved) = (None, None, None);
        }
    }
}

/// The place of a picture that is on its way. It breathes softly, one after the other.
fn waiting(ui: &Ui, rect: Rect, at: usize) {
    let p = ui::c();
    let moves = win::animations();
    let wave = if moves { (ui.input(|i| i.time) * 3.2 - at as f64 * 0.6).sin() as f32 * 0.5 + 0.5 } else { 0.5 };
    ui.painter().rect_filled(rect, fluent::ROUND, ui::mix(p.card, p.ink, 0.04 + 0.05 * wave));
    if moves {
        ui.ctx().request_repaint_after(Duration::from_millis(33));
    }
}

/// Who made it, what is allowed and how large it is, in one line.
fn credit(p: &Picture) -> String {
    let license = tr(&p.license);
    let size = if p.size[0] > 0 { format!("{} × {}", p.size[0], p.size[1]) } else { String::new() };
    [p.by.clone(), license, size].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join("  ·  ")
}

fn nothing(ui: &mut Ui, text: &str, note: &str) {
    let p = ui::c();
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 150.0), Sense::hover());
    ui::glyph(ui, rect.center() - vec2(0.0, 34.0), '\u{EB9F}', 32.0, p.muted);
    ui::centered(ui, rect.center() + vec2(0.0, 8.0), text, 15.0, true, p.ink);
    ui::centered(ui, rect.center() + vec2(0.0, 32.0), note, 13.0, false, p.muted);
}
