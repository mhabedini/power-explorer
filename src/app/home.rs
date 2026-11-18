//! The launcher: the laptop at the top, then a card for each app that shows what is going on in it,
//! and below them the films that were stopped half way.

use super::*;
use crate::downloads as fetching;
use crate::files::size_text;
use crate::fluent::{self, Item, Words, line, line_far, within};
use crate::pages::player::{clock, film_card, pasted};
use eframe::egui::{Color32, CursorIcon, Response, Stroke, StrokeKind};

const GAP: f32 = 12.0;
const HEIGHT: f32 = 212.0;
/// Of the cards that have less to show.
const LOW: f32 = 164.0;
const PAD: f32 = 20.0;

/// An app of the launcher.
struct Tile {
    nav: Nav,
    icon: Icon,
    name: &'static str,
    note: Words,
    /// Working now.
    live: bool,
}

impl App {
    pub(super) fn home(&mut self, ui: &mut Ui, commands: &mut Vec<Command>) {
        if self.music.playing() || self.video.playing() {
            ui.ctx().request_repaint_after(Duration::from_millis(if self.music.playing() { 60 } else { 500 }));
        }
        fluent::page(ui, "launcher", 1160.0, |ui| {
            ui.spacing_mut().item_spacing.y = GAP;
            self.this_laptop(ui, commands);
            self.search_field(ui, commands);
            let width = ui.available_width();
            // Four columns. The laptop check, the music and the films take two each.
            let column = (width - 3.0 * GAP) / 4.0;
            let wide = 2.0 * column + GAP;
            let (first, _) = ui.allocate_exact_size(vec2(width, HEIGHT), Sense::hover());
            self.check_card(ui, ui::part(first, 0.0, wide), commands);
            self.big_card(ui, ui::part(first, wide + GAP, column), commands);
            self.copies_card(ui, ui::part(first, wide + column + 2.0 * GAP, column), commands);
            let (second, _) = ui.allocate_exact_size(vec2(width, HEIGHT), Sense::hover());
            self.music_card(ui, ui::part(second, 0.0, wide), commands);
            self.video_card(ui, ui::part(second, wide + GAP, wide), commands);
            let (third, _) = ui.allocate_exact_size(vec2(width, LOW), Sense::hover());
            // The field for a link needs the most room.
            let one = (width - 3.0 * GAP) * 0.215;
            self.downloads_card(ui, ui::part(third, 0.0, one), commands);
            self.archives_card(ui, ui::part(third, one + GAP, one), commands);
            self.viewer_card(ui, ui::part(third, 2.0 * (one + GAP), one), commands);
            self.link_card(ui, ui::part(third, 3.0 * (one + GAP), width - 3.0 * (one + GAP)));
            self.more_films(ui, commands);
        });
    }

    /// Looks like the field of the search bar, and opens it, or the page where it is turned on.
    fn search_field(&mut self, ui: &mut Ui, commands: &mut Vec<Command>) {
        let p = ui::c();
        self.search.refresh(ui.ctx(), Duration::from_secs(10));
        self.island.refresh(ui.ctx(), Duration::from_secs(10));
        self.wallpaper.refresh(ui.ctx(), Duration::from_secs(10));
        let on = self.search.is_on();
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::hover());
        let column = (row.width() - 3.0 * GAP) / 4.0;
        let on_now = (self.island.is_on(), self.wallpaper.is_on());
        small_card(ui, ui::part(row, row.width() - 2.0 * column - GAP, column), Nav::Island, on_now.0, commands);
        small_card(ui, ui::part(row, row.width() - column, column), Nav::Wallpaper, on_now.1, commands);
        let rect = ui::part(row, 0.0, row.width() - 2.0 * (column + GAP));
        let response = ui.interact(rect, ui.scope_id().with("search field"), Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, i18n::tr("Search files and apps, or type a sum")));
        fluent::card(ui, rect, &response);
        icons::paint(ui, Icon::AppSearch, Rect::from_center_size(ui::part(rect, PAD - 4.0, 28.0).center(), Vec2::splat(28.0)));
        let text = ui::part(rect, PAD + 36.0, rect.width() - 2.0 * PAD - 36.0);
        let end = text.with_min_y(rect.top() + 17.0);
        let end = if on {
            line_far(ui, end, &Words::Name(self.search.keys().name().to_owned()), 13.0, false, p.muted)
        } else {
            line_far(ui, end, &Words::ours("New: turn it on"), 13.0, true, p.accent)
        };
        let room = ui::part(text, 0.0, text.width() - end.width() - 10.0);
        line(ui, room.with_min_y(rect.top() + 16.0), &Words::ours("Search files and apps, or type a sum"), 15.0, false, p.muted);
        if response.has_focus() {
            ui::focus_ring(ui, rect);
        }
        if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            self.search_all(&ui.ctx().clone());
        }
    }

    /// Where a link or a torrent is played from, for either player.
    fn link_card(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui::c();
        let ctx = ui.ctx().clone();
        let response = ui.interact(rect, ui.scope_id().with("link card"), Sense::hover());
        fluent::card(ui, rect, &response);
        let top = Rect::from_min_size(rect.min + vec2(0.0, PAD), vec2(rect.width(), 44.0));
        let badge = Rect::from_center_size(ui::part(top, PAD, 44.0).center(), Vec2::splat(44.0));
        ui.painter().rect_filled(badge, 10.0, p.accent);
        ui::glyph(ui, badge.center(), '\u{E71B}', 20.0, p.on_accent);
        let text = ui::part(rect, PAD + 58.0, rect.width() - 2.0 * PAD - 58.0);
        line(ui, text.with_min_y(rect.top() + 20.0), &Words::ours("Play a link or torrent"), 16.0, true, p.ink);
        let (note, color) = match self.link.note {
            Some(note) => (note, p.warn),
            None => ("It plays while it downloads", p.muted),
        };
        line(ui, text.with_min_y(rect.top() + 43.0), &Words::ours(note), 13.0, false, color);
        let field = Rect::from_min_max(pos2(rect.left() + PAD, rect.bottom() - PAD - 36.0), rect.max - Vec2::splat(PAD));
        let mut link = self.link.show(ui, field);
        // Ctrl+V on the launcher plays the link that was copied.
        if link.is_none() && !ctx.egui_wants_keyboard_input() {
            link = pasted(&ctx).filter(|t| links::read(t).is_some());
        }
        if let Some(link) = link {
            self.play_link(&ctx, player_for(std::slice::from_ref(&link)), &link);
        }
    }

    /// What is downloading now, or what the app is for.
    fn downloads_card(&mut self, ui: &mut Ui, rect: Rect, commands: &mut Vec<Command>) {
        let p = ui::c();
        let view = fetching::manager().view();
        let running: Vec<_> = view.rows.iter().filter(|r| r.state.runs() && !r.from_player).collect();
        let waiting = view.rows.iter().filter(|r| r.state == fetching::State::Waiting).count();
        let note = match () {
            _ if view.down > 0 => format!("{}/s", size_text(view.down)),
            _ if waiting > 0 => format!("{waiting} waiting"),
            _ => "Files and torrents, at full speed".into(),
        };
        let app = Tile { nav: Nav::Downloads, icon: Icon::AppDownloads, name: "Downloads", note: Words::Ours(note), live: !running.is_empty() };
        if open_card(ui, rect, &app).clicked() {
            commands.push(Command::Go(app.nav));
        }
        let inner = rect.shrink(PAD);
        for (i, row) in running.iter().take(2).enumerate() {
            let top = rect.top() + 82.0 + i as f32 * 34.0;
            let at = Rect::from_min_size(pos2(inner.left(), top), vec2(inner.width(), 20.0));
            line(ui, ui::part(at, 0.0, at.width() - 60.0), &Words::Name(row.name.clone()), 13.0, false, p.ink);
            line_far(ui, at, &Words::Ours(format!("{}%", (row.share * 100.0).floor())), 12.5, false, p.muted);
            let bar = Rect::from_min_size(pos2(inner.left(), top + 21.0), vec2(inner.width(), 4.0));
            ui.painter().rect_filled(bar, 2.0, p.ink.gamma_multiply(0.12));
            ui.painter().rect_filled(ui::filled(bar, (bar.width() * row.share).max(4.0)), 2.0, p.accent);
        }
        if running.is_empty() {
            let row = Rect::from_min_max(pos2(inner.left(), inner.bottom() - 36.0), inner.max);
            within(ui, row, if i18n::farsi() { egui::Layout::right_to_left(egui::Align::Center) } else { egui::Layout::left_to_right(egui::Align::Center) }, |ui| {
                if ui::secondary(ui, "Add a download").clicked() {
                    if tray::may(&tray::Ask::ShowDownloads) {
                        self.downloads.lock().offer(ui.ctx(), tray::Handed::default());
                    } else {
                        commands.push(Command::Go(Nav::Downloads));
                    }
                }
            });
        }
    }

    /// The archives that are worked on now, or what the app is for.
    fn archives_card(&mut self, ui: &mut Ui, rect: Rect, commands: &mut Vec<Command>) {
        let p = ui::c();
        let rows = crate::archives::queue::desk().rows();
        let running: Vec<_> = rows.iter().filter(|r| !r.state.is_over()).collect();
        let note = running.first().map_or("Opens and packs RAR, 7z, ZIP and more", |r| r.what.name());
        let app = Tile { nav: Nav::Archives, icon: Icon::AppArchives, name: "Archives", note: Words::ours(note), live: !running.is_empty() };
        if open_card(ui, rect, &app).clicked() {
            commands.push(Command::Go(app.nav));
        }
        let inner = rect.shrink(PAD);
        for (i, row) in running.iter().take(2).enumerate() {
            let top = rect.top() + 82.0 + i as f32 * 34.0;
            let at = Rect::from_min_size(pos2(inner.left(), top), vec2(inner.width(), 20.0));
            line(ui, ui::part(at, 0.0, at.width() - 60.0), &Words::Name(i18n::whole(&row.name)), 13.0, false, p.ink);
            line_far(ui, at, &Words::Ours(format!("{}%", (row.share() * 100.0).floor())), 12.5, false, p.muted);
            crate::pages::downloads::bar_of(ui, Rect::from_min_size(pos2(inner.left(), top + 21.0), vec2(inner.width(), 4.0)), row.share(), p.accent);
        }
        if running.is_empty() {
            let row = Rect::from_min_max(pos2(inner.left(), inner.bottom() - 36.0), inner.max);
            within(ui, row, crate::pages::downloads::near_row(), |ui| {
                if ui::secondary(ui, "Open an archive").clicked() {
                    self.archives.choose_to_open(ui.ctx());
                    commands.push(Command::Go(Nav::Archives));
                }
            });
        }
    }

    fn viewer_card(&mut self, ui: &mut Ui, rect: Rect, commands: &mut Vec<Command>) {
        let app = Tile { nav: Nav::Viewer, icon: Icon::AppViewer, name: "Viewer", note: Words::ours("Photos, PDFs, Office files and books"), live: false };
        if open_card(ui, rect, &app).clicked() {
            commands.push(Command::Go(app.nav));
        }
        let inner = rect.shrink(PAD);
        let row = Rect::from_min_max(pos2(inner.left(), inner.bottom() - 36.0), inner.max);
        within(ui, row, crate::pages::downloads::near_row(), |ui| {
            if ui::secondary(ui, "Open a file").clicked() {
                self.viewer.choose_to_open(ui.ctx());
                commands.push(Command::Go(Nav::Viewer));
            }
        });
    }

    /// The laptop's name and parts, as at the top of Windows' own Settings, and the way there.
    fn this_laptop(&mut self, ui: &mut Ui, commands: &mut Vec<Command>) {
        let p = ui::c();
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 64.0), Sense::hover());
        icons::paint(ui, Icon::Laptop, Rect::from_center_size(ui::part(rect, 0.0, 78.0).center(), vec2(78.0, 50.0)));
        let (name, parts) = match self.specs() {
            Some(s) => {
                let gpus = s.gpus.iter().map(|g| g.name.as_str()).collect::<Vec<_>>().join(" + ");
                let memory = crate::probe::specs::ram_size(s.fitted_ram());
                (Words::Name(s.title()), Words::Ours(format!("{}, {} memory, {}", s.cpu, memory, gpus)))
            }
            None => (Words::ours("Reading this laptop"), Words::ours("The first checks have started by themselves.")),
        };
        let text = ui::part(rect, 94.0, rect.width() - 94.0 - 290.0);
        line(ui, text.with_min_y(rect.top() + 7.0), &name, 22.0, true, p.ink);
        line(ui, text.with_min_y(rect.top() + 38.0), &parts, 13.0, false, p.muted);
        within(ui, rect, ui::from_far(), |ui| {
            if ui::quiet(ui, Some('\u{E713}'), "Settings", "").clicked() {
                commands.push(Command::Go(Nav::Settings));
            }
            if ui::quiet(ui, Some('\u{E8A7}'), "New window", "For something else at the same time (Ctrl+Shift+N)").clicked() {
                self.new_window();
            }
        });
    }

    fn check_card(&mut self, ui: &mut Ui, rect: Rect, commands: &mut Vec<Command>) {
        let p = ui::c();
        let (done, total) = (self.results.done(), Results::total());
        let pending = self.pending();
        let live = !pending.is_empty();
        let app = Tile {
            nav: Nav::Overview,
            icon: Icon::AppCheck,
            name: "Laptop check",
            note: Words::ours(if live { "Checking…" } else { "Before you buy a used laptop" }),
            live,
        };
        let response = open_card(ui, rect, &app);
        let inner = rect.shrink(PAD);

        // One mark for each check, in the colour of what it found.
        let caption = inner.with_min_y(rect.top() + 88.0);
        line(ui, caption, &Words::Ours(format!("{done} of {total} checked")), 13.0, false, p.ink);
        let count = |s| self.results.with_status(s).count();
        let (bad, warn) = (count(Status::Fail), count(Status::Warn));
        let found = match (bad, warn) {
            (0, 0) if done > 0 => "Fine so far".to_owned(),
            (0, 0) => String::new(),
            (0, n) => format!("{n} worth discussing"),
            (n, _) => format!("{n} with problems"),
        };
        let color = if bad > 0 { p.fail } else if warn > 0 { p.warn } else { p.pass };
        line_far(ui, caption, &Words::Ours(found), 13.0, true, color);
        let gap = 4.0;
        let each = (inner.width() - gap * (total - 1) as f32) / total as f32;
        let track = Rect::from_min_size(pos2(inner.left(), rect.top() + 114.0), vec2(inner.width(), 6.0));
        for (i, id) in TestId::all().enumerate() {
            let color = match self.results.status(id) {
                Some(status) => ui::status_color(status),
                None if pending.contains(&id) => p.accent,
                None => p.ink.gamma_multiply(0.14),
            };
            // From left to right in every language, as all progress.
            let mark = ui::filled(track, each).translate(vec2(i as f32 * (each + gap), 0.0));
            ui.painter().rect_filled(mark, 3.0, color);
            let over = ui.interact(mark.expand2(vec2(gap / 2.0, 8.0)), response.id.with(id.name()), Sense::hover());
            ui::tip(over, id.name());
        }

        let row = Rect::from_min_max(pos2(inner.left(), inner.bottom() - 32.0), inner.max);
        let mut started = false;
        within(ui, row, if i18n::farsi() { egui::Layout::right_to_left(egui::Align::Center) } else { egui::Layout::left_to_right(egui::Align::Center) }, |ui| {
            if done == total {
                if ui::primary(ui, "See the report").clicked() {
                    commands.push(Command::Go(Nav::Report));
                    started = true;
                }
            } else if ui::primary(ui, if self.guide.is_some() { "Continue the guided check" } else { "Start the guided check" }).clicked() {
                commands.push(Command::StartGuide);
                started = true;
            }
        });
        if response.clicked() && !started {
            commands.push(Command::Go(self.app_start(app.nav)));
        }
    }

    /// The biggest files, and how full each drive is.
    fn big_card(&mut self, ui: &mut Ui, rect: Rect, commands: &mut Vec<Command>) {
        let p = ui::c();
        let app = Tile {
            nav: Nav::BigFiles,
            icon: Icon::AppBig,
            name: "Big files",
            note: Words::Ours(self.big.status().unwrap_or_else(|| "What fills a drive".into())),
            live: self.big.running(),
        };
        if open_card(ui, rect, &app).clicked() {
            commands.push(Command::Go(app.nav));
        }
        let inner = rect.shrink(PAD);
        for (i, v) in self.drives.get().iter().take(3).enumerate() {
            let top = rect.top() + 84.0 + i as f32 * 37.0;
            let row = Rect::from_min_size(pos2(inner.left(), top), vec2(inner.width(), 20.0));
            line(ui, ui::part(row, 0.0, 40.0), &Words::Name(i18n::whole(&format!("{}:", v.letter))), 13.0, true, p.ink);
            line_far(ui, row, &Words::Ours(format!("{} free", size_text(v.free))), 12.5, false, p.muted);
            // Red when nearly full, as Explorer shows it.
            let full = 1.0 - v.free as f32 / v.total.max(1) as f32;
            let color = if full > 0.9 { p.fail } else { p.accent };
            let bar = Rect::from_min_size(pos2(inner.left(), top + 22.0), vec2(inner.width(), 5.0));
            ui.painter().rect_filled(bar, 2.5, p.ink.gamma_multiply(0.12));
            ui.painter().rect_filled(ui::filled(bar, bar.width() * full), 2.5, color);
        }
    }

    /// The repeated files, and what the last search found, or a picture of the idea.
    fn copies_card(&mut self, ui: &mut Ui, rect: Rect, commands: &mut Vec<Command>) {
        let p = ui::c();
        let app = Tile {
            nav: Nav::Repeated,
            icon: Icon::AppCopies,
            name: "Repeated files",
            note: Words::Ours(self.copies.status().unwrap_or_else(|| "Extra copies".into())),
            live: self.copies.running(),
        };
        if open_card(ui, rect, &app).clicked() {
            commands.push(Command::Go(app.nav));
        }
        let inner = rect.shrink(PAD);
        if let Some((bytes, sets)) = self.copies.extra() {
            line(ui, inner.with_min_y(rect.top() + 100.0), &Words::Ours(size_text(bytes)), 28.0, true, p.ink);
            line(ui, inner.with_min_y(rect.top() + 140.0), &Words::Ours(format!("in extra copies of {sets} files")), 13.0, false, p.muted);
            return;
        }
        // The same page three times over.
        let tint = Color32::from_rgb(0x12, 0x9A, 0x92);
        let middle = pos2(inner.center().x, rect.top() + 138.0);
        for (i, shift) in [-34.0, 0.0, 34.0].into_iter().enumerate() {
            let sheet = Rect::from_center_size(middle + vec2(shift, 0.0), vec2(66.0, 84.0));
            fluent::shadow(ui, sheet.shrink(6.0), 6.0);
            ui.painter().rect(sheet, 6.0, ui::mix(p.card, tint, 0.10 + 0.05 * i as f32), Stroke::new(1.0, ui::mix(p.card, tint, 0.55)), StrokeKind::Inside);
            for (n, width) in [0.8, 1.0, 0.6, 0.9].into_iter().enumerate() {
                let at = pos2(sheet.left() + 12.0, sheet.top() + 18.0 + n as f32 * 14.0);
                ui.painter().rect_filled(Rect::from_min_size(at, vec2(42.0 * width, 4.0)), 2.0, ui::mix(p.card, tint, 0.55));
            }
        }
    }

    /// The song that is loaded, on the colours of its cover, with its buttons.
    fn music_card(&mut self, ui: &mut Ui, rect: Rect, commands: &mut Vec<Command>) {
        let p = ui::c();
        let ctx = ui.ctx().clone();
        let app = Tile {
            nav: Nav::Music,
            icon: Icon::AppMusic,
            name: "Music player",
            note: Words::ours("Songs, albums and playlists"),
            live: false,
        };
        let Some(path) = self.music.current_path() else {
            let response = open_card(ui, rect, &app);
            // A record, half out of its cover.
            // In a narrow card it is smaller, below the words.
            let narrow = rect.width() < 520.0;
            let (side, y) = if narrow { (104.0, rect.bottom() - PAD - 52.0) } else { (128.0, rect.center().y) };
            let size = side / 128.0;
            let x = ui::part(rect, rect.width() - PAD - 180.0 * size, side).center().x;
            let sleeve = Rect::from_center_size(pos2(x, y), Vec2::splat(side));
            let way = if i18n::farsi() { -1.0 } else { 1.0 };
            let disc = sleeve.center() + vec2(52.0 * size * way, 0.0);
            let tint = Color32::from_rgb(0xD6, 0x33, 0x8A);
            fluent::shadow(ui, Rect::from_center_size(disc, Vec2::splat(104.0 * size)), 52.0 * size);
            ui.painter().circle_filled(disc, 58.0 * size, Color32::from_gray(0x22));
            for r in [50.0, 42.0, 34.0] {
                ui.painter().circle_stroke(disc, r * size, Stroke::new(1.0, Color32::from_gray(0x3A)));
            }
            ui.painter().circle_filled(disc, 19.0 * size, tint);
            ui.painter().circle_filled(disc, 3.0, p.card);
            fluent::shadow(ui, sleeve.shrink(6.0), fluent::ROUND);
            ui.painter().rect(sleeve, fluent::ROUND, ui::mix(p.card, tint, 0.16), Stroke::new(1.0, ui::mix(p.card, tint, 0.4)), StrokeKind::Inside);
            icons::paint(ui, app.icon, Rect::from_center_size(sleeve.center(), Vec2::splat(60.0 * size)));
            return self.open_something(ui, rect, &response, Nav::Music, commands);
        };
        let response = ui.interact(rect, ui.scope_id().with(app.name), Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, i18n::tr(app.name)));
        fluent::card(ui, rect, &response);
        if let Some(wash) = self.music.wash_of(&path) {
            let whole = Rect::from_min_max(pos2(0.08, 0.08), pos2(0.92, 0.92));
            let tint = Color32::WHITE.gamma_multiply(if p.dark { 0.36 } else { 0.18 });
            let shape = egui::epaint::RectShape::filled(rect.shrink(1.0), fluent::ROUND - 1.0, tint);
            ui.painter().add(shape.with_texture(wash.id(), whole));
        }
        let side = rect.height() - 2.0 * PAD;
        let art = ui::part(rect.shrink2(vec2(0.0, PAD)), PAD, side);
        fluent::shadow(ui, art.shrink(4.0), fluent::ROUND);
        match self.music.large_picture(&ctx, &path) {
            Some(t) => fluent::picture(ui, art, &t, fluent::ROUND, Color32::WHITE),
            None => fluent::no_picture(ui, art, app.icon, fluent::ROUND),
        }
        let text = ui::part(rect, PAD + side + 20.0, rect.width() - side - 2.0 * PAD - 20.0);
        let playing = self.music.playing();
        fluent::beat(ui, Rect::from_min_size(ui::part(text, 0.0, 14.0).min + vec2(0.0, 23.0), vec2(14.0, 12.0)), playing, p.accent);
        line(ui, ui::part(text, 22.0, text.width() - 22.0).with_min_y(rect.top() + 21.0), &Words::ours(app.name), 13.0, false, p.muted);
        line(ui, text.with_min_y(rect.top() + 50.0), &Words::Name(self.music.title_of(&path)), 20.0, true, p.ink);
        line(ui, text.with_min_y(rect.top() + 80.0), &Words::Name(self.music.artist().unwrap_or_default()), 14.0, false, p.muted);
        let (time, length) = self.music.position().unwrap_or((0.0, 0.0));
        let bar = Rect::from_min_size(pos2(text.left(), rect.top() + 118.0), vec2(text.width(), 4.0));
        let part = if length > 0.0 { (time / length) as f32 } else { 0.0 };
        fluent::progress(ui, bar, part, p.accent, p.ink.gamma_multiply(0.15));
        // The buttons stand from left to right in every language.
        let row = Rect::from_center_size(pos2(text.center().x, rect.bottom() - PAD - 22.0), vec2(44.0 + 2.0 * 46.0, 44.0));
        let at = |x: f32, side: f32| Rect::from_center_size(pos2(row.left() + x, row.center().y), Vec2::splat(side));
        let id = response.id;
        let back = fluent::icon_at(ui, at(18.0, 36.0), id.with("back"), '\u{E892}', "Previous").clicked();
        let play = fluent::play_at(ui, at(68.0, 44.0), id.with("play"), playing, if playing { "Pause" } else { "Play" }).clicked();
        let next = fluent::icon_at(ui, at(118.0, 36.0), id.with("next"), '\u{E893}', "Next").clicked();
        match () {
            _ if back => self.music.back(&ctx),
            _ if play => self.music.play_pause(),
            _ if next => self.music.skip(&ctx),
            _ if response.clicked() => commands.push(Command::Go(Nav::Music)),
            _ => {}
        }
    }

    /// The film to go on with, as a still from it.
    fn video_card(&mut self, ui: &mut Ui, rect: Rect, commands: &mut Vec<Command>) {
        let ctx = ui.ctx().clone();
        let app = Tile {
            nav: Nav::Video,
            icon: Icon::AppVideo,
            name: "Video player",
            note: Words::ours("Films and series"),
            live: false,
        };
        // The one that is open, or else the last that was stopped half way.
        let open = self.video.current_path();
        let (path, title, left, part) = if let Some(path) = &open {
            let (time, length) = self.video.position().unwrap_or((0.0, 0.0));
            let left = if length > 0.0 { format!("{} left", clock(length - time)) } else { String::new() };
            (path.clone(), self.video.title_of(path), left, if length > 0.0 { (time / length) as f32 } else { 0.0 })
        } else if let Some(s) = self.video.to_go_on_with(1).pop() {
            let title = if s.title.is_empty() { library::title(&s.path) } else { s.title.clone() };
            let left = format!("{} left", clock(s.duration - s.position));
            (s.path.clone(), title, left, s.progress())
        } else {
            let p = ui::c();
            let response = open_card(ui, rect, &app);
            // Three frames of a film, one behind the other.
            let tint = Color32::from_rgb(0x6B, 0x45, 0xD6);
            let way = if i18n::farsi() { -1.0 } else { 1.0 };
            let size = if rect.width() < 520.0 { 0.84 } else { 1.0 };
            let y = if size < 1.0 { rect.bottom() - PAD - 42.0 } else { rect.center().y };
            let middle = pos2(ui::part(rect, rect.width() - PAD - 196.0 * size, 168.0 * size).center().x, y);
            for (i, (shift, scale)) in [(44.0, 0.72), (22.0, 0.86), (0.0, 1.0)].into_iter().enumerate() {
                let frame = Rect::from_center_size(middle + vec2(shift * size * way, 0.0), vec2(168.0, 100.0) * scale * size);
                fluent::shadow(ui, frame.shrink(6.0), fluent::ROUND);
                ui.painter().rect(frame, fluent::ROUND, ui::mix(p.card, tint, 0.10 + 0.07 * i as f32), Stroke::new(1.0, ui::mix(p.card, tint, 0.45)), StrokeKind::Inside);
            }
            ui.painter().circle_filled(middle, 24.0, tint);
            ui::glyph(ui, middle + vec2(1.0, 0.0), '\u{F5B0}', 18.0, Color32::WHITE);
            return self.open_something(ui, rect, &response, Nav::Video, commands);
        };
        let response = ui.interact(rect, ui.scope_id().with(app.name), Sense::click());
        let picture = self.video.large_picture(&ctx, &path);
        if film_card(ui, rect, &response, picture.as_ref(), app.name, &title, &left, part) {
            if open.is_none() {
                self.video.go_on_with(&ctx, &path);
            } else if !self.video.playing() {
                self.video.play_pause();
            }
            commands.push(Command::Go(Nav::Video));
        }
    }

    /// The buttons of a player that has nothing to go on with.
    fn open_something(&mut self, ui: &mut Ui, rect: Rect, response: &Response, nav: Nav, commands: &mut Vec<Command>) {
        let ctx = ui.ctx().clone();
        let inner = rect.shrink(PAD);
        let row = Rect::from_min_max(pos2(inner.left(), inner.bottom() - 32.0), inner.max);
        let near = if i18n::farsi() { egui::Layout::right_to_left(egui::Align::Center) } else { egui::Layout::left_to_right(egui::Align::Center) };
        let picked = within(ui, row, near, |ui| ui::secondary(ui, "Open files").clicked());
        if picked {
            if let Some(player) = self.player_at(nav)
                && player.ask_for_files(&ctx)
            {
                commands.push(Command::Go(nav));
            }
        } else if response.clicked() {
            commands.push(Command::Go(nav));
        }
    }

    /// The other films that were stopped half way.
    fn more_films(&mut self, ui: &mut Ui, commands: &mut Vec<Command>) {
        let ctx = ui.ctx().clone();
        let open = self.video.current_path();
        // Without an open film, the first one is on the card above.
        let films: Vec<_> = self
            .video
            .to_go_on_with(6)
            .into_iter()
            .skip(open.is_none() as usize)
            .filter(|s| Some(&s.path) != open.as_ref())
            .take(4)
            .collect();
        if films.is_empty() {
            return;
        }
        ui.add_space(6.0);
        ui::text(ui, "Continue watching", 16.0, true, ui::c().ink);
        let width = ui.available_width();
        let each = (width - 3.0 * GAP) / 4.0;
        let (row, _) = ui.allocate_exact_size(vec2(width, fluent::poster_height(each)), Sense::hover());
        for (i, s) in films.into_iter().enumerate() {
            let film = Item {
                picture: self.video.thumbnail(&ctx, &s.path),
                icon: Icon::AppVideo,
                title: if s.title.is_empty() { library::title(&s.path) } else { s.title.clone() },
                note: Words::Ours(format!("{} left", clock(s.duration - s.position))),
                end: String::new(),
                progress: s.progress(),
                watched: false,
                current: false,
                playing: false,
                missing: false,
                remove: "",
                extra: None,
                wide: true,
            };
            if fluent::poster(ui, ui::part(row, i as f32 * (each + GAP), each), &film).open {
                self.video.go_on_with(&ctx, &s.path);
                commands.push(Command::Go(Nav::Video));
            }
        }
    }
}

/// The card of an app, with its icon, name and note at the top.
fn open_card(ui: &mut Ui, rect: Rect, app: &Tile) -> Response {
    let p = ui::c();
    let response = ui.interact(rect, ui.scope_id().with(app.name), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, i18n::tr(app.name)));
    fluent::card(ui, rect, &response);
    icons::paint(ui, app.icon, Rect::from_min_size(ui::part(rect, PAD, 44.0).min + vec2(0.0, PAD), Vec2::splat(44.0)));
    let text = ui::part(rect, PAD + 56.0, rect.width() - 2.0 * PAD - 56.0);
    line(ui, text.with_min_y(rect.top() + PAD + 2.0), &Words::ours(app.name), 16.0, true, p.ink);
    let note = text.with_min_y(rect.top() + PAD + 25.0);
    if app.live {
        ui::spinner_at(ui, Rect::from_min_size(ui::part(note, 0.0, 12.0).min + vec2(0.0, 3.0), Vec2::splat(12.0)).center(), 12.0);
        line(ui, ui::part(note, 18.0, note.width() - 18.0), &app.note, 12.5, false, p.muted);
    } else {
        line(ui, note, &app.note, 12.5, false, p.muted);
    }
    if response.has_focus() {
        ui::focus_ring(ui, rect);
    }
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    response
}

/// An app that is only on or off: the Island or new wallpapers.
fn small_card(ui: &mut Ui, rect: Rect, nav: Nav, on: bool, commands: &mut Vec<Command>) {
    let p = ui::c();
    let response = ui.interact(rect, ui.scope_id().with(("small card", nav.name())), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, i18n::tr(nav.name())));
    fluent::card(ui, rect, &response);
    icons::paint(ui, nav.icon(), Rect::from_center_size(ui::part(rect, PAD - 4.0, 28.0).center(), Vec2::splat(28.0)));
    let text = ui::part(rect, PAD + 34.0, rect.width() - PAD - 34.0 - 14.0);
    let (word, color) = if on { ("On", p.muted) } else { ("New", p.accent) };
    let end = line_far(ui, text.with_min_y(rect.top() + 17.0), &Words::ours(word), 13.0, !on, color);
    line(ui, ui::part(text, 0.0, text.width() - end.width() - 8.0).with_min_y(rect.top() + 16.0), &Words::ours(nav.name()), 15.0, true, p.ink);
    if response.has_focus() {
        ui::focus_ring(ui, rect);
    }
    if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
        commands.push(Command::Go(nav));
    }
}
