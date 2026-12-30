//! How the two players look. Music: the cover and names beside the queue and library, on a wash of
//! the cover's own colours, with the controls along the bottom. Video: a wall of films, and the
//! film itself from edge to edge with the controls over it.

use super::*;
use crate::files::size_text;
use crate::fluent::{self, Asked, Item, Words, icon_button, item, item_key, line, menu, within};
use crate::i18n::rtl;
use crate::icons;
use crate::media::engine::Plate;
use crate::media::subs;
use super::online::ONLINE;
use crate::ui;
use crate::widths::Pane;
use eframe::egui::{Align, CursorIcon, Layout, Rect, Response, Sense, Ui, Vec2, pos2, vec2};

/// The controls stay this long after the mouse last moved over a film.
const REST: Duration = Duration::from_millis(2500);
/// The ground of the panel beside a film.
const PANEL: Color32 = Color32::from_rgb(0x1C, 0x1C, 0x1C);
const WIDEST: f32 = 1160.0;

/// The film keeps so much beside its panel.
const FILM: f32 = 360.0;
/// The music keeps so much beside its cover.
const LISTS: f32 = 400.0;

/// The panel beside a film. Until the user pulls it, it goes with the window.
fn side_of(whole: Rect) -> Pane {
    Pane::new("film-side", (whole.width() * 0.4).clamp(340.0, 440.0), 300.0)
}

/// The room for the film, and that for a panel at its side.
fn beside(whole: Rect) -> (Rect, Rect) {
    let width = side_of(whole).wide(whole.width(), FILM);
    let panel = ui::part(whole, whole.width() - width, width);
    (if rtl() { whole.with_min_x(panel.right()) } else { whole.with_max_x(panel.left()) }, panel)
}

/// From left to right in every language, like the buttons on a player.
fn ltr() -> Layout {
    Layout::left_to_right(Align::Center)
}

impl Player {
    /// The whole window below the top bar, unless a film is open: that is [`Player::show_stage`].
    pub fn show(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.was_full = false;
        self.enter(&ctx);
        self.paste(&ctx);
        self.keys(&ctx);
        if self.playing() {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
        if self.kind == Kind::Video && self.side.open {
            let whole = ui.max_rect();
            let (screen, panel) = beside(whole);
            self.show_side(ui, panel);
            let mut rest = ui.new_child(egui::UiBuilder::new().max_rect(screen));
            rest.set_clip_rect(screen);
            fluent::page(&mut rest, self.kind.file(), WIDEST, |ui| self.show_library(ui));
            return side_of(whole).handle(ui, panel, true, whole.width(), FILM);
        }
        if self.at.is_some() {
            self.show_music(ui);
        } else {
            fluent::page(ui, self.kind.file(), WIDEST, |ui| self.show_library(ui));
        }
    }

    /// A film that is open fills the window below the top bar, and in full screen the screen: the
    /// picture edge to edge, with the controls over it, hidden while the mouse rests. The queue and
    /// library open in a panel at the side.
    pub fn theater(&self) -> bool {
        self.kind == Kind::Video && self.at.is_some()
    }

    /// For the top bar, where it is in sight as long as something is open.
    pub fn pin_button(&mut self, ui: &mut Ui) {
        if self.at.is_none() {
            return;
        }
        let (symbol, hint) = if self.pinned { (glyph::PINNED, "Unpin the window (T)") } else { (glyph::PIN, "Keep the window on top (T)") };
        if icon_button(ui, symbol, hint, self.pinned).clicked() {
            self.pin();
        }
    }

    pub fn show_fullscreen(&mut self, ui: &mut Ui) {
        self.show_stage(ui);
    }

    // --- Nothing is open: the library fills the page ---

    fn show_library(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let p = ui::c();
        ui.spacing_mut().item_spacing.y = 8.0;
        let empty = self.memory.files.is_empty() && self.memory.folders.is_empty() && self.memory.playlists.is_empty();
        let empty = empty && self.view != ONLINE && !self.has_saved();
        let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::hover());
        icons::paint(ui, self.kind.icon(), Rect::from_center_size(ui::part(head, 0.0, 36.0).center(), Vec2::splat(36.0)));
        line(ui, ui::part(head, 50.0, 400.0).with_min_y(head.top() + 8.0), &Words::ours(self.kind.name()), 26.0, true, p.ink);
        within(ui, head, ui::from_far(), |ui| {
            self.more_menu(ui);
            if self.kind == Kind::Video {
                self.show_side_button(ui);
            }
            // On an empty page these two are in its middle.
            if !empty {
                self.open_buttons(ui);
            }
        });
        if let Some(Err(e)) = &self.engine {
            ui::notice(ui, Status::Fail, e);
            return;
        }
        if !empty {
            let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
            line(ui, row.with_min_y(row.top() + 8.0), &Words::ours("Play a link or torrent"), 14.0, true, p.ink);
            let start = if rtl() { 150.0 } else { 176.0 };
            self.show_field(ui, ui::part(row, start, row.width() - start));
        }
        self.say(ui);
        self.show_looking(ui);
        if empty {
            return self.welcome(ui);
        }
        if self.kind == Kind::Video && self.view == 0 {
            self.go_on_card(ui, &ctx);
        }
        self.lists(ui, false, self.kind == Kind::Video);
    }

    /// Lets the user choose files, and plays them. False when none were chosen.
    pub fn ask_for_files(&mut self, ctx: &egui::Context) -> bool {
        let files = win::open_files("Open files", &filters(self.kind), true);
        if !files.is_empty() {
            self.enter(ctx);
            self.open_paths(ctx, &files);
        }
        !files.is_empty()
    }

    fn open_buttons(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if ui::primary(ui, "Open files").clicked() {
            self.ask_for_files(&ctx);
        }
        if ui::secondary(ui, "Open a folder").clicked()
            && let Some(folder) = win::pick_folder("Open a folder")
        {
            self.open_paths(&ctx, &[folder]);
        }
    }

    /// The first time: what it plays, and the ways to open something.
    fn welcome(&mut self, ui: &mut Ui) {
        let p = ui::c();
        let height = (ui.ctx().content_rect().height() - 190.0).clamp(400.0, 540.0);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        ui.painter().rect(rect, fluent::ROUND, p.card, egui::Stroke::new(1.0, fluent::edge(0.0)), egui::StrokeKind::Inside);
        let middle = rect.center();
        let icon = Rect::from_center_size(middle - vec2(0.0, 134.0), Vec2::splat(104.0));
        fluent::shadow(ui, icon.shrink(8.0), 22.0);
        icons::paint(ui, self.kind.icon(), icon);
        ui::centered(ui, middle - vec2(0.0, 44.0), "Open something to play", 22.0, true, p.ink);
        let note = match self.kind {
            Kind::Music => "Songs, a folder of them or a playlist. You can also drop them on this window.",
            Kind::Video => "Videos, a folder of them or a playlist. You can also drop them on this window.",
        };
        ui::centered(ui, middle - vec2(0.0, 13.0), note, 14.0, false, p.muted);
        fluent::middle(ui, "welcome", middle + vec2(0.0, 32.0), 34.0, |ui| self.open_buttons(ui));
        ui::centered(ui, middle + vec2(0.0, 88.0), "Or play a link or torrent from the internet", 14.0, true, p.ink);
        let wide = (rect.width() - 80.0).min(640.0);
        self.show_field(ui, Rect::from_center_size(middle + vec2(0.0, 124.0), vec2(wide, 34.0)));
    }

    /// The film that was stopped last, large, at the top of its page.
    fn go_on_card(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let Some(seen) = self.to_go_on_with(1).pop() else { return };
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 250.0), Sense::click());
        let picture = self.large_picture(ctx, &seen.path);
        let title = if seen.title.is_empty() { library::title(&seen.path) } else { seen.title.clone() };
        let left = format!("{} left", clock(seen.duration - seen.position));
        if film_card(ui, rect, &response, picture.as_ref(), "Continue watching", &title, &left, seen.progress()) {
            self.go_on_with(ctx, &seen.path);
        }
    }

    // --- Music that is open ---

    fn show_music(&mut self, ui: &mut Ui) {
        let whole = ui.max_rect();
        let p = ui::c();
        let bar = whole.with_min_y(whole.bottom() - 100.0);
        let body = whole.with_max_y(bar.top());
        let path = self.current().unwrap_or_default().to_owned();
        self.ground(ui, body, &path, if p.dark { 0.34 } else { 0.16 });
        let inner = body.shrink2(vec2(32.0, 20.0));
        // The cover is a square with the names below it, so it cannot be wider than that leaves.
        let cover = Pane::new("music-cover", (inner.width() * 0.36).clamp(240.0, 380.0), 180.0);
        let left = LISTS.max(inner.width() - (inner.height() - 118.0));
        let near = cover.wide(inner.width(), left);
        // The cover and the room around it, but not the lists.
        let held = ui.interact(ui::part(body, 0.0, near + 50.0), ui.scope_id().with("cover"), Sense::click_and_drag());
        self.move_window(&ui.ctx().clone(), &held, held.rect);
        self.now_playing_card(ui, ui::part(inner, 0.0, near), &path);
        let side = ui::part(inner, near + 36.0, inner.width() - near - 36.0);
        within(ui, side, ui::column(), |ui| {
            ui.set_clip_rect(side.expand2(vec2(6.0, 0.0)).with_max_y(bar.top()));
            self.say(ui);
            self.lists(ui, true, false);
        });
        cover.handle(ui, ui::part(inner, 0.0, near), false, inner.width(), left);
        ui.painter().rect_filled(bar, 0.0, p.card);
        ui.painter().hline(bar.x_range(), bar.top(), egui::Stroke::new(1.0, fluent::edge(0.0)));
        self.controls(ui, bar.shrink2(vec2(20.0, 8.0)), false);
    }

    /// The colours of the cover, soft, fading into the ground of the window.
    fn ground(&self, ui: &Ui, rect: Rect, path: &str, strength: f32) {
        let p = ui::c();
        ui.painter().rect_filled(rect, 0.0, p.ground);
        let Some(wash) = self.wash_of(path) else { return };
        let whole = Rect::from_min_max(pos2(0.08, 0.08), pos2(0.92, 0.92));
        ui.painter().image(wash.id(), rect, whole, Color32::WHITE.gamma_multiply(strength));
        fluent::fade(ui, rect.with_min_y(rect.center().y), p.ground.gamma_multiply(0.0), p.ground.gamma_multiply(0.85), false);
        // No hard edge below the top bar.
        if !self.full {
            fluent::fade(ui, rect.with_max_y(rect.top() + 72.0), p.ground, p.ground.gamma_multiply(0.0), false);
        }
    }

    /// The cover, the names under it, and the way to start over.
    fn now_playing_card(&mut self, ui: &mut Ui, room: Rect, path: &str) {
        let p = ui::c();
        let art = Rect::from_min_size(room.min, Vec2::splat(room.width()));
        fluent::shadow(ui, art, fluent::ROUND);
        match self.large_picture(ui.ctx(), path) {
            Some(t) => fluent::picture(ui, art, &t, fluent::ROUND, Color32::WHITE),
            None => fluent::no_picture(ui, art, self.kind.icon(), fluent::ROUND),
        }
        ui.painter().rect_stroke(art, fluent::ROUND, egui::Stroke::new(1.0, fluent::edge(0.0)), egui::StrokeKind::Inside);
        let tags = self.tags.get(path).cloned().unwrap_or_default();
        let mut text = Rect::from_min_max(pos2(room.left(), art.bottom() + 16.0), room.max);
        text.min.y = line(ui, text, &Words::Name(self.title_of(path)), 22.0, true, p.ink).bottom() + 2.0;
        if let Some(artist) = tags.artist {
            text.min.y = line(ui, text, &Words::Name(artist), 15.0, false, p.ink).bottom() + 1.0;
        }
        if let Some(album) = tags.album {
            text.min.y = line(ui, text, &Words::Name(album), 13.0, false, p.muted).bottom();
        }
        if !self.arrival.1.is_empty() {
            text.min.y = line(ui, text, &Words::Ours(self.arrival.1.clone()), 13.0, false, p.muted).bottom();
            if self.arrival.2.is_some() && text.height() > 30.0 {
                let row = Rect::from_min_size(text.min + vec2(0.0, 2.0), vec2(text.width(), 30.0));
                self.pause_button(ui, row);
                text.min.y = row.bottom();
            }
        }
        if self.resumed.is_some() && text.bottom() - text.top() > 24.0 {
            within(ui, text.with_min_y(text.top() + 2.0), ui::column(), |ui| self.resumed_note(ui));
        }
    }

    /// Pauses the download of what is open, or goes on with it.
    fn pause_button(&mut self, ui: &mut Ui, rect: Rect) {
        let Some(paused) = self.arrival.2 else { return };
        let near = if rtl() { Layout::right_to_left(Align::Center) } else { ltr() };
        let (symbol, text) = if paused { (glyph::DOWNLOAD, "Resume download") } else { (glyph::PAUSE, "Pause download") };
        if within(ui, rect, near, |ui| ui::quiet(ui, Some(symbol), text, "").clicked()) {
            self.toggle_download(&ui.ctx().clone());
        }
    }

    /// Over a film that has reached the end of what is here, while its download is paused.
    fn show_held(&mut self, ui: &mut Ui, screen: Rect) {
        let card = Rect::from_center_size(screen.center(), vec2(400.0_f32.min(screen.width() - 24.0), 148.0));
        ui.painter().rect(card, fluent::ROUND, PANEL.gamma_multiply(0.95), egui::Stroke::new(1.0, Color32::from_white_alpha(30)), egui::StrokeKind::Inside);
        let middle = card.center();
        ui::centered(ui, middle - vec2(0.0, 44.0), "The download is paused", 17.0, true, Color32::WHITE);
        ui::centered(ui, middle - vec2(0.0, 16.0), "This part is not on the computer yet.", 13.5, false, Color32::from_gray(205));
        fluent::middle(ui, "held", middle + vec2(0.0, 32.0), 34.0, |ui| {
            if ui::primary(ui, "Resume download").clicked() {
                self.toggle_download(&ui.ctx().clone());
            }
        });
    }

    fn resumed_note(&mut self, ui: &mut Ui) {
        let Some(at) = self.resumed else { return };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui::text(ui, &format!("Taken up again at {}", clock(at)), 12.5, false, ui::c().muted);
            if ui::quiet(ui, None, "Start over", "").clicked() {
                self.seek(0.0);
                self.resumed = None;
            }
        });
    }

    /// What the player has to say, with a cross to be done with it.
    fn say(&mut self, ui: &mut Ui) {
        let Some((status, text)) = self.message.clone() else { return };
        let p = ui::c();
        egui::Frame::new()
            .fill(p.card)
            .stroke(egui::Stroke::new(1.0, fluent::edge(0.0)))
            .corner_radius(6)
            .inner_margin(egui::Margin::symmetric(12, 4))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (spot, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                    ui::paint_mark(ui, spot.center(), ui::Mark::Status(status));
                    ui.with_layout(ui::from_far(), |ui| {
                        if ui::quiet(ui, Some(glyph::CLOSE), "", "Close").clicked() {
                            self.message = None;
                        }
                        ui.with_layout(ui::column(), |ui| ui::text(ui, &text, 13.0, false, p.ink));
                    });
                });
            });
    }

    // --- The queue and the library ---

    /// The queue and the four lists of the library, as tabs. `grid` shows films as a wall.
    fn lists(&mut self, ui: &mut Ui, with_queue: bool, grid: bool) {
        let ctx = ui.ctx().clone();
        let queue = format!("Queue ({})", self.queue.len());
        let mut names: Vec<&str> = Kind::library().to_vec();
        if with_queue {
            names.insert(0, &queue);
        }
        let first = with_queue as usize;
        let mut chosen = if with_queue && self.on_queue { 0 } else { self.view + first };
        if fluent::tabs(ui, &names, &mut chosen) {
            self.on_queue = with_queue && chosen == 0;
            if chosen >= first {
                self.view = chosen - first;
            }
            self.folder = None;
            self.remember_session();
        }
        let on_queue = with_queue && self.on_queue;
        ui.spacing_mut().item_spacing.y = 2.0;
        if on_queue {
            self.queue_tools(ui);
        }
        let mut show = |ui: &mut Ui| {
            ui.spacing_mut().item_spacing.y = if grid { 16.0 } else { 2.0 };
            match self.view {
                _ if on_queue => self.show_queue(ui),
                0 | 1 => self.history(ui, &ctx, grid),
                2 => self.folders(ui, &ctx, grid),
                3 => self.playlists(ui, &ctx),
                _ => self.show_online(ui, &ctx),
            }
        };
        if with_queue {
            // Room at the far side for the scroll bar.
            egui::ScrollArea::vertical().id_salt(("list", chosen)).auto_shrink(false).show(ui, |ui| {
                let room = ui.available_rect_before_wrap();
                let rows = ui::part(room, 0.0, room.width() - 12.0);
                ui.scope_builder(egui::UiBuilder::new().max_rect(rows).layout(ui::column()), |ui| {
                    show(ui);
                    ui.add_space(12.0);
                });
            });
        } else {
            show(ui);
        }
    }

    fn queue_tools(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            // In a narrow panel only the first keeps its words.
            let narrow = ui.available_width() < 400.0;
            let words = |text: &'static str| if narrow { "" } else { text };
            if ui::quiet(ui, Some(glyph::ADD), "Add files", "").clicked() {
                let files = win::open_files("Add files", &filters(self.kind), true);
                self.add(files);
            }
            if self.queue.len() > 1 && ui::quiet(ui, Some(glyph::SAVE), words("Save as playlist"), if narrow { "Save as playlist" } else { "" }).clicked() {
                self.save_playlist();
            }
            if ui::quiet(ui, Some(glyph::CLEAR), words("Clear queue"), "Empty the queue and stop").clicked() {
                self.clear();
            }
        });
    }

    fn item(&mut self, path: &str, seen: Option<&Seen>) -> Item {
        let picture = self.picture_of(path);
        let current = self.current() == Some(path);
        let length = seen.map_or(0.0, |s| s.duration);
        let (note, end) = match self.kind {
            Kind::Music => {
                let tags = self.tags.get(path).cloned().unwrap_or_default();
                let names: Vec<String> = [tags.artist, tags.album].into_iter().flatten().collect();
                (Words::Name(names.join("  ·  ")), if length > 0.0 { clock(length) } else { String::new() })
            }
            Kind::Video if current => (Words::ours("Playing now"), String::new()),
            Kind::Video => (Words::Ours(left_note(seen)), String::new()),
        };
        let missing = !links::is_there(path);
        Item {
            picture: picture.filter(|_| !missing),
            icon: self.kind.icon(),
            title: match seen {
                Some(s) if missing && !s.title.is_empty() => s.title.clone(),
                _ => self.title_of(path),
            },
            note: if missing { Words::ours("Not found. Add its folder under Folders to find it again.") } else { note },
            end,
            progress: seen.map_or(0.0, |s| if s.resume_at().is_some() { s.progress() } else { 0.0 }),
            watched: self.kind == Kind::Video && seen.is_some_and(|s| (s.finished || s.watched) && s.resume_at().is_none()),
            current,
            playing: current && self.playing(),
            missing,
            remove: "",
            extra: None,
            wide: self.kind == Kind::Video,
        }
    }

    /// Rows, or a wall of posters. Returns which one was asked for something.
    fn show_items(&self, ui: &mut Ui, items: &[Item], grid: bool) -> Option<(usize, Asked)> {
        let any = |a: &Asked| a.open || a.remove || a.extra;
        let mut asked = None;
        if !grid {
            for (i, it) in items.iter().enumerate() {
                let a = ui.push_id(i, |ui| fluent::row(ui, it)).inner;
                if any(&a) {
                    asked = Some((i, a));
                }
            }
            return asked;
        }
        let width = ui.available_width();
        const GAP: f32 = 16.0;
        let columns = (((width + GAP) / (220.0 + GAP)).floor() as usize).max(1);
        let each = (width - GAP * (columns - 1) as f32) / columns as f32;
        for (r, chunk) in items.chunks(columns).enumerate() {
            let (whole, _) = ui.allocate_exact_size(vec2(width, fluent::poster_height(each)), Sense::hover());
            for (i, it) in chunk.iter().enumerate() {
                let a = fluent::poster(ui, ui::part(whole, i as f32 * (each + GAP), each), it);
                if any(&a) {
                    asked = Some((r * columns + i, a));
                }
            }
        }
        asked
    }

    fn show_queue(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        // The files around the one playing, in the order of play.
        let place = self.at.and_then(|a| self.order.iter().position(|&i| i == a)).unwrap_or(0);
        let shown: Vec<usize> = self.order.iter().skip(place.saturating_sub(5)).take(ROWS).copied().collect();
        let items: Vec<Item> = shown
            .iter()
            .map(|&i| {
                let path = self.queue[i].clone();
                let seen = self.memory.by_path(&path).cloned();
                let current = self.at == Some(i);
                Item { current, playing: current && self.playing(), remove: "Take out of the queue", ..self.item(&path, seen.as_ref()) }
            })
            .collect();
        if let Some((n, asked)) = self.show_items(ui, &items, false) {
            if asked.remove {
                self.take_out(&ctx, shown[n]);
            } else if self.at == Some(shown[n]) {
                self.toggle();
            } else {
                self.load(&ctx, shown[n], true);
            }
        }
    }

    fn history(&mut self, ui: &mut Ui, ctx: &egui::Context, grid: bool) {
        // The first one of the films to go on with is the large card above.
        let above = (grid && self.view == 0) as usize * self.to_go_on_with(1).len();
        let list: Vec<Seen> = if self.view == 0 { self.memory.unfinished() } else { self.memory.recent() }
            .into_iter()
            .take(ROWS)
            .skip(above)
            .cloned()
            .collect();
        if list.is_empty() {
            if above == 0 {
                hint(ui, if self.view == 0 { "Files you stop before the end show here, to go on with them." } else { "Files you play show here." });
            }
            return;
        }
        let items: Vec<Item> = list
            .iter()
            .map(|s| {
                let extra = links::local(&s.path).map(|_| (glyph::FOLDER, "Show in folder"));
                Item { remove: "Forget this file", extra, ..self.item(&s.path, Some(s)) }
            })
            .collect();
        if let Some((i, asked)) = self.show_items(ui, &items, grid) {
            let seen = &list[i];
            if asked.remove {
                self.memory.files.retain(|s| s.key != seen.key);
                self.dirty = true;
            } else if asked.extra {
                if let Some(file) = links::local(&seen.path) {
                    let _ = crate::explorer::reveal(&file.to_string_lossy());
                }
            } else {
                self.go_on_with(ctx, &seen.path);
            }
        }
    }

    fn folders(&mut self, ui: &mut Ui, ctx: &egui::Context, grid: bool) {
        if let Some((folder, files)) = self.folder.clone() {
            ui.horizontal(|ui| {
                if ui::quiet(ui, Some(if rtl() { '\u{E72A}' } else { '\u{E72B}' }), "Folders", "").clicked() {
                    self.folder = None;
                }
                let name = Path::new(&folder).file_name().map_or_else(|| folder.clone(), |n| n.to_string_lossy().into_owned());
                ui::as_is(ui, &name, 15.0, true, ui::c().ink);
                if !files.is_empty() {
                    ui.with_layout(ui::from_far(), |ui| {
                        if ui::primary(ui, &format!("Play all ({})", files.len())).clicked() {
                            self.play_list(ctx, files.clone(), 0);
                        }
                    });
                }
            });
            if files.is_empty() {
                return hint(ui, "No video or music in this folder.");
            }
            ui.add_space(4.0);
            let shown: Vec<&String> = files.iter().take(200).collect();
            let items: Vec<Item> = shown
                .iter()
                .map(|path| {
                    let seen = self.memory.by_path(path).cloned();
                    self.item(path, seen.as_ref())
                })
                .collect();
            if let Some((i, _)) = self.show_items(ui, &items, grid) {
                self.play_list(ctx, files, i);
            }
            return;
        }
        ui.horizontal(|ui| {
            if ui::quiet(ui, Some(glyph::ADD), "Add a folder", "").clicked()
                && let Some(folder) = win::pick_folder("Add a folder")
            {
                if !self.memory.folders.contains(&folder) {
                    self.memory.folders.push(folder.clone());
                }
                let files = self.files_in(&folder);
                let again = self.memory.find_again(&files);
                if again > 0 {
                    self.message = Some((Status::Pass, format!("Found {again} files again that had been moved.")));
                }
                self.folder = Some((folder, files));
                self.dirty = true;
            }
        });
        ui.spacing_mut().item_spacing.y = 2.0;
        if self.memory.folders.is_empty() {
            return hint(ui, "Add the folders where you keep video and music, to find them here.");
        }
        let folders = self.memory.folders.clone();
        let items: Vec<Item> = folders
            .iter()
            .map(|folder| {
                let name = Path::new(folder).file_name().map_or_else(|| folder.clone(), |n| n.to_string_lossy().into_owned());
                Item { missing: !Path::new(folder).exists(), remove: "Take out of the list", ..plain(Icon::Files, name, Words::Name(folder.clone())) }
            })
            .collect();
        if let Some((i, asked)) = self.show_items(ui, &items, false) {
            if asked.remove {
                self.memory.folders.remove(i);
                self.dirty = true;
            } else {
                let files = self.files_in(&folders[i]);
                self.dirty |= self.memory.find_again(&files) > 0;
                self.folder = Some((folders[i].clone(), files));
            }
        }
    }

    fn files_in(&self, folder: &str) -> Vec<String> {
        library::scan(folder).into_iter().filter(|p| self.kind.plays(p)).collect()
    }

    fn playlists(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        ui.horizontal(|ui| {
            if ui::quiet(ui, Some(glyph::ADD), "Import M3U", "").clicked() {
                let filter = [("Playlists", "*.m3u;*.m3u8".to_owned())];
                for file in win::open_files("Import M3U", &filter, true) {
                    let paths = library::read_m3u(&file);
                    self.memory.playlists.push(Playlist { name: library::title(&file), paths });
                    self.dirty = true;
                }
            }
        });
        ui.spacing_mut().item_spacing.y = 2.0;
        if self.memory.playlists.is_empty() {
            return hint(ui, "Save the queue as a playlist, or import an M3U file.");
        }
        let items: Vec<Item> = self
            .memory
            .playlists
            .iter()
            .map(|list| Item {
                remove: "Delete this playlist",
                extra: Some((glyph::SAVE, "Export M3U")),
                ..plain(self.kind.icon(), list.name.clone(), Words::Ours(format!("{} files", list.paths.len())))
            })
            .collect();
        let Some((i, asked)) = self.show_items(ui, &items, false) else { return };
        if asked.remove {
            self.memory.playlists.remove(i);
            self.dirty = true;
        } else if asked.extra {
            let list = self.memory.playlists[i].clone();
            let filter = [("Playlists", "*.m3u8".to_owned())];
            if let Some(path) = win::save_file("Export M3U", &format!("{}.m3u8", list.name), &filter, "m3u8") {
                self.message = Some(match library::write_m3u(&path, &list.paths) {
                    Ok(()) => (Status::Pass, format!("Saved the playlist as {path}.")),
                    Err(e) => (Status::Fail, format!("The playlist could not be saved: {e}")),
                });
            }
        } else {
            let files: Vec<String> = self.memory.playlists[i].paths.iter().filter(|p| links::is_there(p)).cloned().collect();
            if files.is_empty() {
                self.message = Some((Status::Warn, "None of the files of this playlist are there any more.".into()));
            } else {
                self.play_list(ctx, files, 0);
            }
        }
    }

    // --- The controls ---

    /// Above the time bar: the film at the place the pointer is on, and the time there.
    fn show_preview(&mut self, ui: &mut Ui, bar: Rect, at: f32, duration: f64, lacks: Option<&'static str>) {
        let missing = lacks.is_some();
        let ctx = ui.ctx().clone();
        let time = at as f64 * duration;
        let picture = if missing { None } else { self.preview(&ctx, time, duration) };
        const WIDTH: f32 = 224.0;
        const TALLEST: f32 = 200.0;
        let shape = picture.as_ref().map(|t| t.resolution_vec2()).filter(|s| s.x > 0.0);
        let room = shape.map_or(Vec2::ZERO, |s| s * (WIDTH / s.x).min(TALLEST / s.y));
        let note = if missing { 176.0 } else { 0.0 };
        let half = (room.x.max(note) / 2.0).max(34.0);
        let x = bar.left() + bar.width() * at;
        // Whole at the ends of the bar too, where the pointer is no longer in its middle.
        let middle = x.clamp(bar.left() + half - 50.0, (bar.right() - half + 50.0).max(bar.left() + half - 50.0));
        let low = bar.top() - 6.0;
        let layer = egui::LayerId::new(egui::Order::Tooltip, ui.scope_id().with("preview"));
        let ui = ui.new_child(egui::UiBuilder::new().layer_id(layer).max_rect(ctx.content_rect()));
        let height = if missing { 44.0 } else { 26.0 };
        let words = Rect::from_min_max(pos2(middle - half, low - height), pos2(middle + half, low));
        if let Some(t) = &picture {
            let place = Rect::from_center_size(pos2(middle, words.top() - 4.0 - room.y / 2.0), room);
            fluent::shadow(&ui, place, 6.0);
            fluent::picture(&ui, place, t, 6.0, Color32::WHITE);
            ui.painter().rect_stroke(place, 6.0, egui::Stroke::new(1.0, Color32::from_white_alpha(60)), egui::StrokeKind::Outside);
        }
        let ground = if missing { words } else { Rect::from_center_size(words.center(), vec2(68.0, 24.0)) };
        ui.painter().rect_filled(ground, 6.0, Color32::from_black_alpha(200));
        ui::centered(&ui, pos2(middle, ground.top() + 12.0), &clock(time), 13.0, true, Color32::WHITE);
        if let Some(lacks) = lacks {
            ui::centered(&ui, pos2(middle, ground.top() + 31.0), lacks, 12.0, false, Color32::from_white_alpha(200));
        }
    }

    fn preview(&mut self, ctx: &egui::Context, time: f64, duration: f64) -> Option<TextureHandle> {
        self.prepare_previews(ctx, duration);
        self.previews.as_mut()?.at(ctx, time)
    }

    /// Whether what is open is still downloaded. Looks once a second which parts are not here yet.
    fn look_what_came(&mut self, ctx: &egui::Context) -> bool {
        let Some(path) = self.current().filter(|p| links::is_link(p)).map(str::to_owned) else { return false };
        if self.to_come.as_ref().is_none_or(|t| t.0.elapsed() >= Duration::from_secs(1) || t.1 != path) {
            let gaps = links::stands(&path).and_then(|s| Some(self.engine()?.yet_to_come(&s))).unwrap_or_default();
            self.to_come = Some((Instant::now(), path, gaps));
        }
        let comes = self.to_come.as_ref().is_some_and(|t| !t.2.is_empty());
        if comes {
            // Also while the film is paused.
            ctx.request_repaint_after(Duration::from_secs(1));
        }
        comes
    }

    /// The time bar, and below it the volume, the buttons to play, and the rest. `over` a film.
    fn controls(&mut self, ui: &mut Ui, rect: Rect, over: bool) {
        let ctx = ui.ctx().clone();
        let p = ui::c();
        let (time, duration) = self.engine().map_or((0.0, None), |e| (e.time(), e.duration()));
        // In a room the button is everybody's: it shows what was pressed, also while the film waits.
        let playing = self.plays_together().unwrap_or_else(|| self.playing());
        const TIME: f32 = 58.0;
        let seek = Rect::from_min_size(rect.min, vec2(rect.width(), 28.0));
        within(ui, seek, ltr(), |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let write = |ui: &mut Ui, text: &str| {
                let (room, _) = ui.allocate_exact_size(vec2(TIME, 28.0), Sense::hover());
                ui::centered(ui, room.center(), text, 12.5, false, p.ink);
            };
            write(ui, &clock(self.dragging.unwrap_or(time)));
            let part = |t: f64| duration.map_or(0.0, |d| (t / d) as f32);
            let marks = [self.loop_ab.0.map(part), self.loop_ab.1.map(part)];
            let gaps = self.engine().map(|e| e.gaps()).unwrap_or_default();
            let mut parts: Vec<_> = gaps.iter().map(|g| (part(g.0), part(g.1))).collect();
            let comes = duration.is_some() && self.look_what_came(ui.ctx());
            if comes {
                parts = self.to_come.as_ref().map(|t| t.2.clone()).unwrap_or_default();
            }
            let lacks = if comes { "Not downloaded yet" } else { "Missing from this file" };
            let slid = ui::slider_with(ui, part(time), rect.width() - 2.0 * TIME, marks, &parts);
            if let Some(d) = duration {
                self.dragging = slid.dragging.map(|f| f as f64 * d);
                if let Some(f) = slid.set {
                    self.seek(f as f64 * d);
                }
                let point = self.point.or(slid.dragging).or(slid.hover);
                if self.kind == Kind::Video && self.engine().is_some_and(Engine::has_video) {
                    if let Some(h) = point {
                        let missing = parts.iter().any(|g| (g.0..g.1).contains(&h));
                        self.show_preview(ui, slid.response.rect, h, d, missing.then_some(lacks));
                    }
                } else if let Some(h) = slid.hover {
                    slid.response.on_hover_ui_at_pointer(|ui| {
                        ui::in_theme(|| {
                            ui::label(ui, &clock(h as f64 * d));
                            if parts.iter().any(|g| (g.0..g.1).contains(&h)) {
                                ui::small(ui, lacks);
                            }
                        });
                    });
                }
            }
            let live = self.is_live();
            write(ui, &duration.map(clock).unwrap_or_else(|| if live { "Live" } else { "--:--" }.into()));
        });

        let row = Rect::from_min_size(pos2(rect.left(), seek.bottom() + 2.0), vec2(rect.width(), 48.0));
        const MIDDLE: f32 = 4.0 * 36.0 + 46.0 + 4.0 * 6.0;
        // Beside the open panel there is no room for the volume bar, nor to stand in the middle.
        let roomy = row.width() > 780.0;
        let middle = if roomy { Rect::from_center_size(row.center(), vec2(MIDDLE, 48.0)) } else { row.with_max_x(row.left() + MIDDLE) };
        within(ui, middle, ltr(), |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if self.kind == Kind::Music {
                let on = self.memory.shuffle;
                if icon_button(ui, glyph::SHUFFLE, if on { "Shuffle: on" } else { "Shuffle: off" }, on).clicked() {
                    self.toggle_shuffle();
                }
            } else if icon_button(ui, glyph::PREVIOUS, "Previous (P)", false).clicked() {
                self.previous(&ctx);
            }
            if self.kind == Kind::Music {
                if icon_button(ui, glyph::PREVIOUS, "Previous (P)", false).clicked() {
                    self.previous(&ctx);
                }
            } else if icon_button(ui, glyph::BACK_10, "Back 10 seconds", false).clicked() {
                self.jump(time - 10.0);
            }
            if fluent::play_button(ui, 46.0, playing, if playing { "Pause (Space)" } else { "Play (Space)" }).clicked() {
                self.toggle();
            }
            if self.kind == Kind::Music {
                if icon_button(ui, glyph::NEXT, "Next (N)", false).clicked() {
                    self.next(&ctx);
                }
            } else if icon_button(ui, glyph::ON_30, "Forward 30 seconds", false).clicked() {
                self.jump(time + 30.0);
            }
            if self.kind == Kind::Music {
                self.repeat_button(ui);
            } else if icon_button(ui, glyph::NEXT, "Next (N)", false).clicked() {
                self.next(&ctx);
            }
        });

        let volume = if roomy { row.with_max_x(row.left() + 180.0) } else { Rect::from_min_size(pos2(middle.right() + 4.0, row.top()), vec2(40.0, 48.0)) };
        within(ui, volume, ltr(), |ui| {
            let muted = self.memory.muted;
            if icon_button(ui, if muted { glyph::MUTE } else { glyph::VOLUME }, if muted { "Unmute (M)" } else { "Mute (M)" }, false).clicked() {
                self.toggle_mute();
            }
            if roomy {
                // 100% stands in the middle, and holds on a little to the knob.
                let slid = ui::slider(ui, if muted { 0.0 } else { self.memory.volume as f32 / 2.0 }, 104.0);
                if let Some(v) = slid.dragging.or(slid.set) {
                    self.set_volume(if (v - 0.5).abs() < 0.03 { 1.0 } else { v as f64 * 2.0 });
                }
                let place = slid.response.rect;
                let mark = Rect::from_center_size(pos2(place.center().x, place.bottom() - 3.0), vec2(1.5, 4.0));
                ui.painter().rect_filled(mark, 0.0, p.muted);
                ui::tip(slid.response, &format!("Volume: {:.0}%", self.memory.volume * 100.0));
            }
        });

        within(ui, row, Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let (symbol, hint) = if self.full { (glyph::WINDOW, "Leave full screen (Esc)") } else { (glyph::FULL, "Full screen (Enter)") };
            if icon_button(ui, symbol, hint, false).clicked() {
                self.full = !self.full;
            }
            if over && self.kind == Kind::Video && icon_button(ui, glyph::LIST, "Queue and library (L)", self.drawer).clicked() {
                self.drawer = !self.drawer;
                self.side.open &= !self.drawer;
            }
            if over && self.kind == Kind::Video {
                self.show_side_button(ui);
            }
            self.more_menu(ui);
            self.speed_menu(ui);
            self.track_menu(ui);
            self.subtitle_menu(ui);
        });
    }

    fn repeat_button(&mut self, ui: &mut Ui) {
        let (symbol, hint, next) = match self.memory.repeat {
            Repeat::Off => (glyph::REPEAT_ALL, "Repeat: off", Repeat::All),
            Repeat::All => (glyph::REPEAT_ALL, "Repeat: the whole queue", Repeat::One),
            Repeat::One => (glyph::REPEAT_ONE, "Repeat: this file", Repeat::Off),
        };
        if icon_button(ui, symbol, hint, self.memory.repeat != Repeat::Off).clicked() {
            self.memory.repeat = next;
            self.dirty = true;
        }
    }

    pub(super) fn next_repeat(&mut self) {
        let (symbol, text, next) = match self.memory.repeat {
            Repeat::Off => (glyph::REPEAT_ALL, "", Repeat::All),
            Repeat::All => (glyph::REPEAT_ONE, "", Repeat::One),
            Repeat::One => (glyph::REPEAT_ALL, "Off", Repeat::Off),
        };
        self.memory.repeat = next;
        self.dirty = true;
        self.flash(symbol, text.into());
    }

    /// The list of keys. True when it is to be closed.
    pub(super) fn show_keys(&mut self, ctx: &egui::Context) -> bool {
        let video = self.kind == Kind::Video;
        let mut keys = vec![
            ("Space, K", "Play or pause"),
            ("Enter, F, F11", "Full screen"),
            ("Esc", "Leave full screen"),
            ("T", "Keep the window on top"),
            ("← →", "5 seconds back or on"),
            ("Ctrl + ← →", "30 seconds back or on"),
            ("Shift + ← →", "A minute back or on"),
            ("Home", "Back to the start"),
            ("0 … 9", "Go to 0% … 90%"),
            ("↑ ↓", "Louder or quieter, up to 200%"),
            ("M", "Sound off or on"),
            ("N, Page Down", "Next file"),
            ("P, Page Up", "Previous file"),
            ("[ ]", "Slower or faster"),
            ("Backspace", "Normal speed"),
            ("B", "Repeat a part: start, end, off"),
        ];
        if video {
            keys.extend([
                ("V", "Subtitles off or on"),
                ("G, H", "Subtitles earlier or later"),
                ("A", "Next audio track"),
                ("S", "Save this picture"),
                ("L", "Queue and library"),
                ("W", "Watch together"),
            ]);
        } else {
            keys.extend([("S", "Shuffle"), ("R", "Repeat")]);
        }
        keys.extend([("Ctrl + O", "Open files"), ("Ctrl + V", "Play a copied link"), ("Ctrl + Shift + N", "New window"), ("F1", "This list")]);
        let mut close = false;
        let closed = fluent::dialog(ctx, "keys", 700.0, |ui| {
            let p = ui::c();
            ui::text(ui, "Keyboard shortcuts", 20.0, true, p.ink);
            ui.add_space(6.0);
            let rows = keys.len().div_ceil(2);
            const HIGH: f32 = 28.0;
            egui::ScrollArea::vertical().max_height((ctx.content_rect().height() - 200.0).max(120.0)).show(ui, |ui| {
                let (whole, _) = ui.allocate_exact_size(vec2(ui.available_width(), rows as f32 * HIGH), Sense::hover());
                let half = whole.width() / 2.0;
                for (i, (key, what)) in keys.iter().enumerate() {
                    let place = ui::part(whole, (i / rows) as f32 * half, half - 12.0);
                    let row = Rect::from_min_size(pos2(place.left(), whole.top() + (i % rows) as f32 * HIGH), vec2(place.width(), HIGH));
                    line(ui, ui::part(row, 0.0, 124.0), &Words::Name(crate::i18n::whole(key)), 13.5, true, p.ink);
                    line(ui, ui::part(row, 130.0, row.width() - 130.0), &Words::ours(*what), 13.5, false, p.muted);
                }
            });
            ui.add_space(10.0);
            close = ui::secondary(ui, "Close").clicked();
        });
        closed || close
    }

    pub(super) fn toggle_shuffle(&mut self) {
        self.memory.shuffle = !self.memory.shuffle;
        match (self.memory.shuffle, self.at) {
            (true, Some(at)) => self.shuffle(at),
            _ => self.order = (0..self.queue.len()).collect(),
        }
        self.dirty = true;
    }

    fn speed_menu(&mut self, ui: &mut Ui) {
        let button = ui::quiet(ui, None, &format!("{}x", trim(self.rate)), "Speed ([ and ])");
        let mut chosen = None;
        menu(&button, false, |ui| {
            for s in SPEEDS {
                if item(ui, ((s - self.rate).abs() < 0.01).then_some(glyph::DONE), &Words::Ours(format!("{}x", trim(s)))) {
                    chosen = Some(s);
                }
            }
        });
        if let Some(s) = chosen {
            self.set_rate(s);
        }
    }

    fn track_menu(&mut self, ui: &mut Ui) {
        if self.tracks.len() < 2 {
            return;
        }
        let button = icon_button(ui, glyph::AUDIO, "Audio track", false);
        let mut chosen = None;
        menu(&button, false, |ui| {
            for t in &self.tracks {
                if item(ui, t.on.then_some(glyph::DONE), &Words::Name(t.name())) {
                    chosen = Some(t.stream);
                }
            }
        });
        if let (Some(stream), Some(engine)) = (chosen, self.engine()) {
            engine.choose_track(stream);
            self.tracks = engine.tracks();
            self.note();
        }
    }

    fn subtitle_menu(&mut self, ui: &mut Ui) {
        let Some(path) = self.current().map(str::to_owned) else { return };
        if self.kind == Kind::Music {
            return;
        }
        let on = self.subtitles.as_ref().map(|s| s.path.clone());
        let any = on.is_some() || self.titles.iter().any(|t| t.on);
        let button = icon_button(ui, glyph::SUBTITLES, "Subtitles", any);
        if std::mem::take(&mut self.show_titles_menu) {
            egui::Popup::open_id(ui.ctx(), egui::Popup::default_response_id(&button));
        }
        let mut pick: Option<Option<String>> = None;
        let mut inside = None;
        let mut browse = false;
        let mut shift = 0.0;
        menu(&button, true, |ui| {
            if item(ui, (!any).then_some(glyph::DONE), &Words::ours("Off")) {
                pick = Some(None);
            }
            egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                for t in &self.titles {
                    if item(ui, t.on.then_some(glyph::DONE), &Words::Name(t.name())) {
                        inside = Some(t.stream);
                    }
                }
            });
            for file in links::subtitles(&path) {
                let name = Path::new(&file).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                if item(ui, (on.as_deref() == Some(file.as_str())).then_some(glyph::DONE), &Words::Name(name)) {
                    pick = Some(Some(file));
                }
            }
            if item(ui, Some(glyph::FOLDER), &Words::ours("Choose a file…")) {
                browse = true;
            }
            if any {
                ui.separator();
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    ui::text(ui, &format!("Delay: {} s", trim(self.delay)), 13.0, false, ui::c().muted);
                    if ui::quiet(ui, None, "−0.5 s", "Show subtitles earlier").clicked() {
                        shift = -0.5;
                    }
                    if ui::quiet(ui, None, "+0.5 s", "Show subtitles later").clicked() {
                        shift = 0.5;
                    }
                });
            }
        });
        if browse {
            let patterns: Vec<String> = subs::ENDINGS.iter().map(|e| format!("*.{e}")).collect();
            let filter = [("Subtitles", patterns.join(";"))];
            pick = win::open_files("Choose subtitles", &filter, false).into_iter().next().map(Some);
        }
        if let Some(choice) = pick {
            let read = choice.as_deref().and_then(Subtitles::load);
            if choice.is_some() && read.is_none() {
                self.message = Some((Status::Warn, "No subtitles could be read from that file.".into()));
            } else {
                self.wish = if read.is_some() { Wish::File } else { Wish::Off };
                self.subtitles = read;
                self.show_titles(None);
            }
        }
        if let Some(stream) = inside {
            self.wish = Wish::Inside(stream);
            self.subtitles = None;
            self.show_titles(Some(stream));
        }
        if shift != 0.0 {
            self.delay = ((self.delay + shift) * 10.0).round() / 10.0;
            self.note();
        }
    }

    /// Shows these subtitles from inside the film, or none of them.
    pub(super) fn show_titles(&mut self, stream: Option<u32>) {
        if let Some(engine) = self.engine() {
            engine.choose_subtitles(stream);
            self.titles = engine.subtitles();
        }
        self.plate = None;
        self.note();
    }

    /// What is wanted less often, and what the player may remember.
    fn more_menu(&mut self, ui: &mut Ui) {
        let button = icon_button(ui, glyph::MORE, "More", self.loop_ab.0.is_some());
        if std::mem::take(&mut self.show_more_menu) {
            egui::Popup::open_id(ui.ctx(), egui::Popup::default_response_id(&button));
        }
        let open = self.at.is_some();
        let (mut ab, mut still, mut remember, mut forget) = (false, false, false, false);
        let (mut link, mut hold, mut even) = (false, false, false);
        // Those of a video from YouTube, once it is open.
        let path = self.current().filter(|p| self.kind == Kind::Video && sites::is_youtube(p)).unwrap_or_default().to_owned();
        let page = sites::known(&path);
        let qualities = page.as_ref().map(|p| p.choices()).unwrap_or_default();
        let now = page.and_then(|p| p.nearest(sites::chosen(&path))).map(|c| c.word);
        let mut quality = None;
        menu(&button, false, |ui| {
            link = item(ui, Some(glyph::LINK), &Words::ours("Play a link or torrent"));
            if let Some(paused) = self.arrival.2.filter(|_| open) {
                hold = item(ui, Some(if paused { glyph::DOWNLOAD } else { glyph::PAUSE }), &Words::ours(if paused { "Resume download" } else { "Pause download" }));
            }
            ui.separator();
            if open {
                ab = item_key(
                    ui,
                    Some(glyph::REPEAT_ONE),
                    &Words::ours(match self.loop_ab {
                        (None, _) => "Repeat a part: start here",
                        (Some(_), None) => "Repeat a part: end here",
                        _ => "Stop repeating the part",
                    }),
                    "B",
                );
                if self.kind == Kind::Video {
                    still = item_key(ui, Some(glyph::STILL), &Words::ours("Save this picture"), "S");
                }
                ui.separator();
            }
            if !qualities.is_empty() {
                ui::small(ui, "Quality");
                egui::ScrollArea::vertical().id_salt("qualities").max_height(170.0).show(ui, |ui| {
                    for choice in &qualities {
                        let size = format!("{}   {}", choice.name, size_text(choice.size));
                        if item(ui, (now.as_ref() == Some(&choice.word)).then_some(glyph::DONE), &Words::Name(size)) {
                            quality = Some(choice.word.clone());
                        }
                    }
                });
                ui.separator();
            }
            even = item(ui, self.memory.even.then_some(glyph::DONE), &Words::ours("Make quiet sound louder"));
            self.help |= item_key(ui, Some(glyph::KEYS), &Words::ours("Keyboard shortcuts"), "F1");
            ui.separator();
            remember = item(ui, self.memory.remember.then_some(glyph::DONE), &Words::ours("Remember where I left off"));
            forget = item(ui, Some(glyph::HISTORY), &Words::ours("Clear history"));
        });
        if link {
            self.ask_for_link();
        }
        if even {
            self.memory.even = !self.memory.even;
            self.dirty = true;
            if let Some(engine) = self.engine() {
                engine.set_even(self.memory.even);
            }
        }
        if let Some(word) = quality {
            self.choose_quality(&ui.ctx().clone(), &word);
        }
        if hold {
            self.toggle_download(&ui.ctx().clone());
        }
        if ab {
            self.mark_ab();
        }
        if still {
            self.save_still(ui.ctx());
        }
        if remember {
            self.memory.remember = !self.memory.remember;
            if !self.memory.remember {
                self.memory.forget();
            }
            self.memory.save_to(&self.places);
            self.key = None;
        }
        if forget {
            self.memory.forget();
            self.memory.save_to(&self.places);
            self.message = Some((Status::Pass, "The history is cleared.".into()));
        }
    }

    // --- The film, or music in full screen ---

    pub fn show_stage(&mut self, ui: &mut Ui) {
        ui::in_dark(Color32::BLACK, || self.stage(ui));
    }

    /// Pulling this moves the window, unless the press was outside `room`, as on a button.
    fn move_window(&self, ctx: &egui::Context, response: &egui::Response, room: Rect) {
        let there = |i: &egui::InputState| i.pointer.press_origin().is_some_and(|at| room.contains(at));
        if response.drag_started_by(egui::PointerButton::Primary) && !self.full && ctx.input(there) {
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
    }

    fn stage(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.enter(&ctx);
        self.paste(&ctx);
        self.keys(&ctx);
        if self.playing() {
            if self.kind == Kind::Video { ui::next_picture(&ctx) } else { ctx.request_repaint_after(Duration::from_millis(50)) }
        }
        let whole = ui.max_rect();
        ui.painter().rect_filled(whole, 0.0, Color32::BLACK);
        if !self.was_full {
            self.was_full = true;
            self.stirred = Instant::now();
        }
        if ctx.input(|i| i.pointer.delta() != Vec2::ZERO || i.pointer.any_pressed()) {
            self.stirred = Instant::now();
        }
        // The panel takes its room from the picture, which stays whole beside it.
        let mut screen = whole;
        if self.drawer {
            let panel;
            (screen, panel) = beside(whole);
            self.show_panel(ui, panel);
        } else if self.side.open && self.kind == Kind::Video {
            let panel;
            (screen, panel) = beside(whole);
            ui::in_dark(PANEL, || self.show_side(ui, panel));
        }

        let response = ui.interact(screen, ui.scope_id().with("film"), Sense::click_and_drag());
        let path = self.current().unwrap_or_default().to_owned();
        let busy = !self.playing() || self.drawer || self.side.open || self.message.is_some() || egui::Popup::is_any_open(&ctx);
        let awake = busy || self.toured > 0 || self.stirred.elapsed() < REST;
        if awake && !busy {
            ctx.request_repaint_after(REST);
        }
        let seen = ctx.animate_bool(ui.scope_id().with("controls"), awake);
        // The faces stand on the controls, and sink to the edge when these go.
        let faces = screen.bottom() - 16.0 - if self.kind == Kind::Video { 134.0 * seen } else { 0.0 };
        let room = if self.kind == Kind::Video { self.make_room_for_faces(ui, screen, faces) } else { screen };
        let shown = self.film(ui, room, &path);
        // Held and pulled, the picture moves the window, as the top bar does.
        self.move_window(&ctx, &response, screen.with_max_y(screen.bottom() - 90.0));
        if response.double_clicked() {
            // The first of the two clicks paused it.
            self.toggle();
            self.full = !self.full;
        } else if response.clicked() {
            self.toggle();
            self.flash(if self.playing() { glyph::PLAY } else { glyph::PAUSE }, String::new());
        }
        if response.hovered() {
            let turned = ctx.input(|i| i.smooth_scroll_delta().y);
            if turned != 0.0 {
                self.louder((turned / 1200.0) as f64);
            }
        }

        let bar = Rect::from_min_max(pos2(screen.left() + 16.0, screen.bottom() - 90.0), pos2(screen.right() - 16.0, screen.bottom() - 8.0));
        if seen > 0.0 {
            let clear = Color32::TRANSPARENT;
            let dark = |a: f32| Color32::from_black_alpha((a * seen) as u8);
            fluent::fade(ui, screen.with_min_y(screen.bottom() - 190.0), clear, dark(215.0), false);
            fluent::fade(ui, screen.with_max_y(screen.top() + 90.0), dark(170.0), clear, false);
        }
        if self.kind == Kind::Video {
            self.lift = if seen > 0.0 { bar.top() + (screen.bottom() - bar.top()) * (1.0 - seen) } else { f32::INFINITY };
            if !self.film_is_small() {
                self.draw_subtitles(ui, shown);
            }
            self.show_faces(ui, screen, faces);
        }
        self.draw_flash(ui, screen);
        if self.held() {
            self.show_held(ui, screen);
        }
        if seen > 0.0 {
            let mut over = ui.new_child(egui::UiBuilder::new().max_rect(screen));
            over.set_opacity(seen);
            self.controls(&mut over, bar, true);
            if self.kind == Kind::Video {
                let top = Rect::from_min_size(screen.min + vec2(24.0, 16.0), vec2(screen.width() - 48.0, 30.0));
                let name = line(&over, top, &Words::Name(self.title_of(&path)), 18.0, true, Color32::WHITE);
                if !self.arrival.1.is_empty() {
                    let at = line(&over, top.with_min_y(name.bottom() + 2.0), &Words::Ours(self.arrival.1.clone()), 13.0, false, Color32::from_gray(205));
                    let beside = ui::part(top, at.width() + 8.0, top.width() - at.width() - 8.0);
                    self.pause_button(&mut over, Rect::from_center_size(pos2(beside.center().x, at.center().y), vec2(beside.width(), 30.0)));
                }
            }
            self.toast(&mut over, bar);
            if self.kind == Kind::Video {
                self.show_call_bar(&mut over, screen, bar.top() - 8.0);
            }
        }
        if self.kind == Kind::Video {
            self.show_over_film(ui, screen, if seen > 0.0 { bar.top() - 56.0 } else { screen.bottom() - 24.0 });
            self.show_still(ui, screen);
        }
        if screen != whole {
            let panel = ui::part(whole, screen.width(), whole.width() - screen.width());
            side_of(whole).handle(ui, panel, true, whole.width(), FILM);
        }
        if !awake {
            ctx.set_cursor_icon(CursorIcon::None);
        }
    }

    /// The picture as large as it fits. Returns where it went.
    fn film(&mut self, ui: &mut Ui, screen: Rect, path: &str) -> Rect {
        let picture = match &mut self.engine {
            Some(Ok(engine)) if self.kind == Kind::Video => engine.picture(),
            _ => None,
        };
        if let Some((id, [w, h])) = picture {
            let scale = (screen.width() / w as f32).min(screen.height() / h as f32);
            let shown = Rect::from_center_size(screen.center(), vec2(w as f32 * scale, h as f32 * scale));
            ui.painter().image(id, shown, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            if self.engine().is_some_and(Engine::waits) && !self.held() {
                ui.painter().circle_filled(shown.center(), 34.0, Color32::from_black_alpha(140));
                ui::spinner_at(ui, shown.center(), 36.0);
            }
            return shown;
        }
        // A file of a video kind may hold sound alone.
        let sound_alone = self.loaded && self.engine().is_some_and(|e| !e.has_video());
        if self.kind == Kind::Video && !sound_alone {
            if self.message.is_none() && !self.held() {
                ui::spinner_at(ui, screen.center(), 36.0);
            }
            return screen;
        }
        // Music: the cover and names in the middle, on its own colours.
        self.ground(ui, screen, path, 0.75);
        let side = (screen.height() * 0.46).clamp(160.0, 520.0);
        let room = Rect::from_center_size(screen.center() - vec2(0.0, 40.0), vec2(side, side + 130.0));
        self.now_playing_card(ui, room, path);
        screen
    }

    /// Subtitles that are pictures, where the disc has them, but above the controls.
    fn draw_plate(&mut self, ui: &Ui, shown: Rect, plate: &Plate) {
        if self.plate.as_ref().is_none_or(|(id, _)| *id != plate.id) {
            let load = |(_, image): &([u32; 2], egui::ColorImage)| ui.ctx().load_texture("subtitle", image.clone(), Default::default());
            self.plate = Some((plate.id, plate.parts.iter().map(load).collect()));
        }
        let Some((_, textures)) = &self.plate else { return };
        // Made for a screen that may be taller than the film, with the film in its middle.
        let across = shown.width() / plate.whole[0] as f32;
        let down = if plate.fits { shown.height() / plate.whole[1] as f32 } else { across };
        let top = shown.center().y - plate.whole[1] as f32 * down / 2.0;
        let places: Vec<Rect> = plate
            .parts
            .iter()
            .map(|([x, y], image)| {
                let [w, h] = image.resolution().map(|n| n as f32);
                Rect::from_min_size(pos2(shown.left() + *x as f32 * across, top + *y as f32 * down), vec2(w * across, h * down))
            })
            .collect();
        let lowest = places.iter().map(|r| r.bottom()).fold(f32::NEG_INFINITY, f32::max);
        let limit = (self.lift - 14.0).min(ui.max_rect().bottom() - 8.0);
        let up = if lowest > shown.center().y { (lowest - limit).max(0.0) } else { 0.0 };
        for (place, texture) in places.iter().zip(textures) {
            let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            ui.painter().image(texture.id(), place.translate(vec2(0.0, -up)), whole, Color32::WHITE);
        }
    }

    fn draw_subtitles(&mut self, ui: &Ui, shown: Rect) {
        let Some(engine) = self.engine() else { return };
        let time = engine.time() - self.delay;
        if self.subtitles.is_none() && let Some(plate) = engine.plate(time) {
            return self.draw_plate(ui, shown, &plate);
        }
        let words = self.subtitles.as_ref().map_or_else(|| engine.words(time), |s| s.at(time));
        let Some(text) = words.as_deref() else { return };
        let size = (shown.height() * 0.045).clamp(15.0, 44.0);
        let width = shown.width() * 0.9;
        let rtl = crate::i18n::is_rtl(text);
        let font = egui::FontId::new(size, ui::semibold());
        let galley = |color: Color32| {
            if rtl {
                crate::i18n::layout_way(ui.painter(), text, font.clone(), color, width, true)
            } else {
                let mut job = egui::text::LayoutJob::simple(text.to_owned(), font.clone(), color, width);
                job.halign = egui::Align::Center;
                ui.painter().layout_job(job)
            }
        };
        let front = galley(Color32::WHITE);
        let shadow = galley(Color32::from_black_alpha(230));
        let bottom = (shown.bottom() - shown.height() * 0.06).min(self.lift - 14.0);
        let anchor = |g: &egui::Galley| {
            let x = if rtl { shown.center().x + g.size().x / 2.0 } else { shown.center().x };
            pos2(x, bottom - g.size().y)
        };
        let at = anchor(&front);
        for (dx, dy) in [(-2.0, 0.0), (2.0, 0.0), (0.0, -2.0), (0.0, 2.0), (1.5, 1.5), (-1.5, 1.5), (1.5, -1.5), (-1.5, -1.5)] {
            ui.painter().galley(at + vec2(dx, dy), shadow.clone(), Color32::BLACK);
        }
        ui.painter().galley(at, front, Color32::WHITE);
    }

    /// The answer to a key, for a moment in the middle of the picture.
    fn draw_flash(&mut self, ui: &Ui, screen: Rect) {
        const LASTS: f32 = 0.7;
        let Some(flash) = &self.flash else { return };
        let age = flash.at.elapsed().as_secs_f32();
        if age > LASTS {
            self.flash = None;
            return;
        }
        ui.ctx().request_repaint();
        let strength = (1.0 - (age / LASTS).powi(3)).clamp(0.0, 1.0);
        let middle = screen.center();
        // Most of what is said fits in a circle. A name needs more room.
        let wide = (flash.text.chars().count() as f32 * 8.0 + 32.0).clamp(84.0, screen.width() - 40.0);
        ui.painter().rect_filled(Rect::from_center_size(middle, vec2(wide, 84.0)), 42.0, Color32::from_black_alpha((165.0 * strength) as u8));
        let ink = Color32::WHITE.gamma_multiply(strength);
        let up = if flash.text.is_empty() { 0.0 } else { 9.0 };
        ui::glyph(ui, middle - vec2(0.0, up), flash.symbol, 24.0, ink);
        if up > 0.0 {
            ui::centered(ui, middle + vec2(0.0, 17.0), &flash.text, 13.0, true, ink);
        }
    }

    /// What the player has to say, and the way to start over, just above the controls.
    fn toast(&mut self, ui: &mut Ui, bar: Rect) {
        if self.message.is_none() && self.resumed.is_none() {
            return;
        }
        let area = Rect::from_min_max(pos2(bar.left() + 8.0, bar.top() - 50.0), pos2(bar.right() - 8.0, bar.top() - 6.0));
        let near = if rtl() { Layout::right_to_left(Align::Center) } else { ltr() };
        within(ui, area, near, |ui| {
            let frame = egui::Frame::new()
                .fill(PANEL.gamma_multiply(0.95))
                .stroke(egui::Stroke::new(1.0, Color32::from_white_alpha(30)))
                .corner_radius(8)
                .inner_margin(egui::Margin::symmetric(12, 4));
            frame.show(ui, |ui| {
                ui.horizontal(|ui| {
                    if let Some((status, text)) = self.message.clone() {
                        let (spot, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                        ui::paint_mark(ui, spot.center(), ui::Mark::Status(status));
                        ui::text(ui, &text, 13.0, false, Color32::WHITE);
                        if ui::quiet(ui, Some(glyph::CLOSE), "", "Close").clicked() {
                            self.message = None;
                        }
                    } else {
                        self.resumed_note(ui);
                        if ui::quiet(ui, Some(glyph::CLOSE), "", "Close").clicked() {
                            self.resumed = None;
                        }
                    }
                });
            });
        });
    }

    /// The queue and the library, at the side of the picture.
    fn show_panel(&mut self, ui: &mut Ui, rect: Rect) {
        ui.painter().rect_filled(rect, 0.0, PANEL);
        let inner = rect.shrink2(vec2(12.0, 8.0));
        let head = Rect::from_min_size(inner.min, vec2(inner.width(), 40.0));
        line(ui, ui::part(head, 12.0, head.width() - 60.0).with_min_y(head.top() + 9.0), &Words::ours("Queue and library"), 15.0, true, Color32::WHITE);
        within(ui, head, ui::from_far(), |ui| {
            if icon_button(ui, glyph::CLOSE, "Close (L)", false).clicked() {
                self.drawer = false;
            }
        });
        within(ui, inner.with_min_y(head.bottom()), ui::column(), |ui| {
            ui.set_clip_rect(rect);
            ui::color_fields(ui);
            self.lists(ui, true, false);
        });
    }
}

pub(super) fn hint(ui: &mut Ui, text: &str) {
    ui.add_space(10.0);
    ui::paragraph(ui, text);
}

/// A folder or playlist, which has no picture and was not played.
fn plain(icon: Icon, title: String, note: Words) -> Item {
    Item {
        picture: None,
        icon,
        title,
        note,
        end: String::new(),
        progress: 0.0,
        watched: false,
        current: false,
        playing: false,
        missing: false,
        remove: "",
        extra: None,
        wide: false,
    }
}

/// A film to go on with, as wide as `rect`: its picture under its name, how much is left, and a
/// button. True when it was asked for.
#[allow(clippy::too_many_arguments)]
pub fn film_card(
    ui: &mut Ui,
    rect: Rect,
    response: &Response,
    picture: Option<&TextureHandle>,
    app: &str,
    title: &str,
    left: &str,
    progress: f32,
) -> bool {
    let lit = ui.ctx().animate_bool(response.id, response.hovered());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, title));
    let round = fluent::ROUND;
    ui.painter().rect_filled(rect, round, Color32::from_gray(0x18));
    if let Some(t) = picture {
        fluent::picture(ui, rect, t, round, Color32::WHITE);
    }
    fluent::shade(ui, rect, round, 1.0 - 0.12 * lit);
    ui.painter().rect_stroke(rect, round, egui::Stroke::new(1.0, fluent::edge(lit)), egui::StrokeKind::Inside);
    if response.has_focus() {
        ui::focus_ring(ui, rect);
    }
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let words = ui::part(rect, 24.0, (rect.width() * 0.62).max(220.0) - 24.0);
    let soft = Color32::from_gray(205);
    icons::paint(ui, Icon::AppVideo, Rect::from_min_size(ui::part(words, 0.0, 22.0).min + vec2(0.0, 20.0), Vec2::splat(22.0)));
    line(ui, ui::part(words, 32.0, words.width() - 32.0).with_min_y(rect.top() + 21.0), &Words::ours(app), 13.0, false, soft);
    let bottom = rect.bottom() - 24.0;
    let mut go = response.clicked();
    ui::in_dark(Color32::BLACK, || {
        let play = Rect::from_min_size(pos2(ui::part(words, 0.0, 44.0).left(), bottom - 44.0), Vec2::splat(44.0));
        go |= fluent::play_at(ui, play, response.id.with("play"), false, "Continue").clicked();
        let beside = ui::part(words, 60.0, words.width() - 60.0);
        line(ui, beside.with_min_y(bottom - 45.0), &Words::Name(title.to_owned()), 18.0, true, Color32::WHITE);
        line(ui, beside.with_min_y(bottom - 18.0), &Words::ours(left), 13.0, false, soft);
        if progress > 0.0 {
            let bar = Rect::from_min_size(rect.left_bottom() + vec2(10.0, -10.0), vec2(rect.width() - 20.0, 3.0));
            fluent::progress(ui, bar, progress, ui::c().accent, Color32::from_white_alpha(70));
        }
    });
    go
}
