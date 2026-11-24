//! The list "Online": a place for a link or a torrent, and what was saved from them so far.

use super::view::hint;
use super::*;
use crate::files::size_text;
use crate::fluent::{self, Item, Words, within};
use crate::i18n::tr;
use crate::media::links::{self, Link};
use crate::media::torrent::{self, Kept};
use crate::media::sites::{self, Page};
use crate::media::web;
use crate::ui;
use eframe::egui::{Align, Align2, Margin, Rect, Sense, TextEdit, Ui, Vec2, vec2};
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

/// The place of this list among those of the library.
pub const ONLINE: usize = 4;
/// How often the list looks what is new.
const LOOK: Duration = Duration::from_millis(700);

/// What a link of many things has.
enum Many {
    Torrent(Kept),
    Page(Arc<Page>),
}

/// A torrent or a page that is looked into.
struct Looking {
    stop: Arc<AtomicBool>,
    answer: Receiver<Result<Many, String>>,
    page: bool,
}

impl Drop for Looking {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

/// Something that was saved, or begun.
#[derive(Clone)]
struct Row {
    /// The hash of a torrent, or a web address.
    id: String,
    torrent: bool,
    title: String,
    /// What it has for this player.
    links: Vec<String>,
    have: u64,
    /// 0 when it is not known.
    size: u64,
    share: f32,
    done: bool,
    /// It comes now, because it is open or its rest was asked for.
    fetching: bool,
    paused: bool,
}

#[derive(Default)]
pub struct Online {
    pub field: LinkBox,
    /// Those whose rest was fetched when they were paused, though it was not played.
    rest: HashSet<String>,
    looking: Option<Looking>,
    rows: Vec<Row>,
    looked: Option<Instant>,
    /// The one that is to be deleted, once the user says yes.
    asked: Option<String>,
    deleting: Option<Receiver<Result<(), String>>>,
}

/// The field for a link, with its two buttons.
#[derive(Default)]
pub struct LinkBox {
    typed: String,
    /// The user wants to write a link: the field takes the keyboard.
    pub focus: bool,
    /// What was wrong with the last try.
    pub note: Option<&'static str>,
}

impl LinkBox {
    /// Gives the link that the user wants to play.
    pub fn show(&mut self, ui: &mut Ui, rect: Rect) -> Option<String> {
        let mut go = false;
        within(ui, rect, ui::from_far(), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            go = ui::primary(ui, "Play").clicked();
            if ui::secondary(ui, "Paste").clicked() {
                match win::copied_text().filter(|t| !t.trim().is_empty()) {
                    Some(text) => (self.typed, self.focus, self.note) = (one_line(&text), true, None),
                    None => self.note = Some("Copy the link first, then press Paste."),
                }
            }
            let field = TextEdit::singleline(&mut self.typed)
                .hint_text(tr("Paste a link here: YouTube, a film, a magnet link"))
                .align(Align2([ui::near(), Align::Center]))
                .margin(Margin::symmetric(10, 7))
                .desired_width(f32::INFINITY);
            let response = ui.add(field);
            if std::mem::take(&mut self.focus) {
                response.request_focus();
            }
            if response.changed() {
                self.note = None;
            }
            go |= response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        });
        if !go || self.typed.trim().is_empty() {
            return None;
        }
        if links::read(&self.typed).is_none() && crate::together::Secret::read(&self.typed).is_none() {
            self.note = Some(NO_LINK);
            return None;
        }
        self.note = None;
        Some(std::mem::take(&mut self.typed))
    }
}

/// What was copied with its link alone, when other lines came with it.
fn one_line(text: &str) -> String {
    text.lines().find(|l| links::read(l).is_some()).unwrap_or(text).trim().to_owned()
}

/// What the user pasted just now.
pub fn pasted(ctx: &egui::Context) -> Option<String> {
    ctx.input(|i| i.events.iter().find_map(|e| if let egui::Event::Paste(t) = e { Some(one_line(t)) } else { None }))
}

impl Online {
    pub fn is_looking(&self) -> bool {
        self.looking.is_some()
    }
}

/// "34% downloaded" with how fast it goes, for a link that is open. Empty for a file.
pub fn arrival(path: &str) -> String {
    if !links::is_link(path) {
        return String::new();
    }
    let Some(c) = links::coming(path) else { return String::new() };
    let percent = (c.share * 100.0).floor();
    match (c.share >= 1.0, c.torrent) {
        (true, _) => "Saved on this computer".into(),
        _ if c.paused => format!("{percent}% downloaded, paused"),
        (_, true) if c.people == 0 => format!("{percent}% downloaded, looking for people who have it"),
        (_, true) => format!("{percent}% downloaded, {} a second from {} people", size_text(c.speed), c.people),
        _ if c.speed > 0 => format!("{percent}% downloaded, {} a second", size_text(c.speed)),
        _ => format!("{percent}% downloaded"),
    }
}

impl Player {
    /// For the picture tour: asks whether to delete the first one.
    pub(super) fn show_asking(&mut self) {
        self.look_at_saved();
        self.online.asked = self.online.rows.first().map(|r| r.id.clone());
    }

    /// Opens the list with its field ready to write in.
    pub(super) fn ask_for_link(&mut self) {
        (self.view, self.on_queue, self.folder) = (ONLINE, false, None);
        self.online.field.focus = true;
        self.drawer |= self.kind == Kind::Video && self.at.is_some();
        self.remember_session();
    }

    /// Plays a link that the user typed, pasted or dropped. False when it is none.
    pub fn open_link(&mut self, ctx: &egui::Context, text: &str) -> bool {
        self.message = None;
        // The music player hands it on, as only the video player has rooms.
        if self.kind == Kind::Music && crate::together::Secret::read(text).is_some() {
            self.pass_on = Some(text.to_owned());
            return true;
        }
        if self.invited(text) {
            return true;
        }
        match links::read(text) {
            None => return false,
            Some(_) if !tray::may(&Ask::Play(vec![text.trim().to_owned()])) => self.message = Some((Status::Pass, IN_FIRST.into())),
            Some(Link::Web(url)) if sites::is_many(&url) => self.look_into(ctx, true, move |stop| sites::look(&url, stop).map(Many::Page)),
            Some(Link::Web(url)) => {
                let url = sites::to_play(&url, self.kind == Kind::Music);
                // Whoever asks for it anew wants it to come.
                links::go_on(&url);
                self.enter(ctx);
                self.play_list(ctx, vec![url], 0);
            }
            Some(Link::Torrent(what)) => self.look_into(ctx, false, move |stop| torrent::shelf().find(&what, stop).map(Many::Torrent)),
        }
        true
    }

    fn look_into(&mut self, ctx: &egui::Context, page: bool, look: impl FnOnce(&AtomicBool) -> Result<Many, String> + Send + 'static) {
        self.enter(ctx);
        let stop = Arc::new(AtomicBool::new(false));
        let (tell, answer) = channel();
        let (halt, wake) = (stop.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tell.send(look(&halt));
            wake.request_repaint();
        });
        self.online.looking = Some(Looking { stop, answer, page });
        // Where one sees that it looks.
        (self.view, self.on_queue, self.folder) = (ONLINE, false, None);
        self.drawer = self.kind == Kind::Video && self.at.is_some();
    }

    /// Ctrl+V anywhere in a player plays the link that was copied.
    pub(super) fn paste(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        if let Some(text) = pasted(ctx)
            && !self.open_link(ctx, &text)
        {
            self.message = Some((Status::Warn, NO_LINK.into()));
        }
    }

    /// Takes in what was found in a torrent, and what was deleted.
    pub(super) fn tick_online(&mut self, ctx: &egui::Context) {
        if let Some(looking) = &self.online.looking {
            match looking.answer.try_recv() {
                Err(TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(200)),
                Err(TryRecvError::Disconnected) => self.online.looking = None,
                Ok(found) => {
                    (self.online.looking, self.online.looked) = (None, None);
                    match found {
                        Ok(Many::Page(page)) => self.play_page(ctx, &page),
                        Ok(Many::Torrent(kept)) => {
                            links::go_on(&kept.hash);
                            self.play_torrent(ctx, &kept);
                        }
                        Err(why) if why.is_empty() => {}
                        Err(why) => self.message = Some((Status::Fail, why)),
                    }
                }
            }
        }
        if let Some(deleting) = &self.online.deleting {
            match deleting.try_recv() {
                Err(TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(200)),
                other => {
                    (self.online.deleting, self.online.looked) = (None, None);
                    if let Ok(Err(why)) = other {
                        self.message = Some((Status::Fail, why));
                    }
                }
            }
        }
        // How far the open one has come. Asking also writes down what is complete.
        let Some(path) = self.current().filter(|p| links::is_link(p)).map(str::to_owned) else {
            self.arrival = (None, String::new(), None);
            return;
        };
        if self.arrival.0.is_none_or(|at| at.elapsed() >= LOOK) {
            let paused = links::coming(&path).filter(|c| c.share < 1.0).map(|c| c.paused);
            self.arrival = (Some(Instant::now()), arrival(&path), paused);
            // Subtitles of a torrent may come later than the film begins.
            if self.loaded && self.subtitles.is_none() && self.wish == Wish::Any && !self.titles.iter().any(|t| t.on) {
                self.subtitles = links::subtitles(&path).iter().find_map(|s| Subtitles::load(s));
            }
        }
        ctx.request_repaint_after(LOOK);
    }

    fn play_torrent(&mut self, ctx: &egui::Context, kept: &Kept) {
        let list = kept.to_play(|p| self.kind.plays(p));
        if list.is_empty() {
            let other = if self.kind == Kind::Music { Kind::Video } else { Kind::Music };
            if kept.to_play(|p| other.plays(p)).is_empty() {
                self.message = Some((Status::Warn, "There are no films or songs in this torrent.".into()));
            } else {
                self.pass_on = Some(format!("magnet:?xt=urn:btih:{}", kept.hash));
            }
            return;
        }
        self.play_from_last(ctx, list);
    }

    /// The films of a playlist or of a post.
    fn play_page(&mut self, ctx: &egui::Context, page: &Page) {
        let films = page.parts.iter().filter(|p| p.film);
        let list: Vec<String> = films.map(|p| sites::to_play(&p.link, self.kind == Kind::Music)).collect();
        if list.is_empty() {
            self.message = Some((Status::Warn, "There is no film in this post.".into()));
            return;
        }
        list.iter().for_each(|l| links::go_on(l));
        for part in &page.parts {
            // Their names are known before they are opened.
            let link = sites::to_play(&part.link, self.kind == Kind::Music);
            self.tags.entry(link).or_insert_with(|| Tags { title: Some(library::title(&part.name)), ..Default::default() });
        }
        self.play_from_last(ctx, list);
    }

    /// Where the user was in it, or its first.
    fn play_from_last(&mut self, ctx: &egui::Context, list: Vec<String>) {
        let seen = |l: &String| self.memory.by_path(l);
        let last = (0..list.len()).filter(|&i| seen(&list[i]).is_some()).max_by_key(|&i| seen(&list[i]).map(|s| s.last));
        let first = last.map_or(0, |i| if seen(&list[i]).is_some_and(|s| s.finished) { (i + 1) % list.len() } else { i });
        self.play_list(ctx, list, first);
    }

    fn look_at_saved(&mut self) {
        if tray::is_guest() {
            return self.online.rows.clear();
        }
        if self.online.looked.is_some_and(|l| l.elapsed() < LOOK) {
            return;
        }
        self.online.looked = Some(Instant::now());
        let mut rows = Vec::new();
        let open = self.current().filter(|c| links::is_link(c)).map(links::id_of);
        let comes = |id: &str| !links::is_paused(id) && (links::is_fetching(id) || links::is_open(id) || open.as_deref() == Some(id));
        for kept in torrent::shelf().torrents() {
            let list = kept.to_play(|p| self.kind.plays(p));
            if list.is_empty() {
                continue;
            }
            // Asking writes down what is complete, also while the other player has it open.
            for link in &list {
                torrent::shelf().progress(link);
            }
            let (have, size) = kept.come(&list);
            rows.push(Row {
                done: have >= size,
                share: have as f32 / size.max(1) as f32,
                fetching: comes(&kept.hash),
                paused: links::is_paused(&kept.hash),
                id: kept.hash,
                torrent: true,
                title: kept.name,
                links: list,
                have,
                size,
            });
        }
        for saved in web::store().saved().into_iter().filter(|s| self.kind.plays(&s.name)) {
            let have = web::store().progress(&saved.url).map_or(saved.have(), |p| p.have);
            rows.push(Row {
                done: saved.done,
                share: if saved.stream && saved.parts.is_empty() { saved.stream_share() } else { have as f32 / saved.size.max(1) as f32 },
                fetching: comes(&saved.url),
                paused: links::is_paused(&saved.url),
                title: library::title(&saved.name),
                links: vec![saved.url.clone()],
                id: saved.url,
                torrent: false,
                have,
                size: saved.size,
            });
        }
        self.online.rows = rows;
    }

    pub(super) fn has_saved(&self) -> bool {
        !torrent::shelf().is_empty() || !web::store().is_empty()
    }

    pub(super) fn show_online(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        self.look_at_saved();
        ctx.request_repaint_after(LOOK);
        let p = ui::c();
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.add_space(4.0);
        // With nothing open, the field is at the top of the page.
        if self.at.is_some() {
            let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
            self.show_field(ui, row);
        }
        ui.horizontal(|ui| {
            if ui::quiet(ui, Some(glyph::ADD), "Open a torrent file", "").clicked() {
                let filter = [("Torrents", "*.torrent".to_owned())];
                if let Some(file) = win::open_files("Open a torrent file", &filter, false).pop() {
                    self.open_link(ctx, &file);
                }
            }
            if ui::quiet(ui, Some(glyph::FOLDER), "Change the folder", "Where new films and songs are saved").clicked()
                && let Some(folder) = win::pick_folder("Change the folder")
            {
                if !tray::is_guest() {
                    torrent::shelf().set_folder(folder.into());
                }
            }
        });
        if self.at.is_some() {
            self.show_looking(ui);
        }
        if tray::is_guest() {
            hint(ui, "The first window has the links and torrents, so that nothing is downloaded twice.");
            if ui::secondary(ui, "Show them").clicked() {
                tray::may(&Ask::ShowDownloads);
            }
            return;
        }
        if self.online.rows.is_empty() {
            hint(ui, "Links of films and songs, of YouTube videos and of torrents play while they download, and are kept here afterwards.");
            return;
        }
        ui.add_space(2.0);
        let folder = torrent::shelf().folder().to_string_lossy().into_owned();
        let total: u64 = self.online.rows.iter().map(|r| r.have).sum();
        ui::text(ui, &format!("{} saved. New ones go to {folder}", size_text(total)), 12.5, false, p.muted);
        ui.spacing_mut().item_spacing.y = 2.0;
        for (i, row) in self.online.rows.clone().into_iter().enumerate() {
            if self.online.asked.as_ref() == Some(&row.id) {
                self.show_question(ui, &row);
                continue;
            }
            let item = self.saved_item(&row);
            let asked = ui.push_id(("saved", i), |ui| fluent::row(ui, &item)).inner;
            if asked.remove {
                self.online.asked = Some(row.id);
            } else if asked.extra {
                self.online.looked = None;
                if row.done {
                    if let Some(file) = row.links.iter().find_map(|l| links::local(l)) {
                        let _ = crate::explorer::reveal(&file.to_string_lossy());
                    }
                } else if row.fetching {
                    self.pause_download(&row.id);
                } else {
                    self.resume_download(ctx, &row.id, row.links);
                }
            } else if asked.open {
                match torrent::shelf().torrents().into_iter().find(|k| row.torrent && k.hash == row.id) {
                    Some(kept) => self.play_torrent(ctx, &kept),
                    None => self.go_on_with(ctx, &row.links[0]),
                }
            }
        }
    }

    /// The field with its buttons, where a link is typed or pasted.
    pub(super) fn show_field(&mut self, ui: &mut Ui, rect: Rect) {
        let ctx = ui.ctx().clone();
        if let Some(link) = self.online.field.show(ui, rect) {
            self.open_link(&ctx, &link);
        }
        if let Some(note) = self.online.field.note.take() {
            self.message = Some((Status::Warn, note.into()));
        }
    }

    pub(super) fn show_looking(&mut self, ui: &mut Ui) {
        if !self.online.is_looking() {
            return;
        }
        let mut cancel = false;
        ui.horizontal(|ui| {
            let (spot, _) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::hover());
            ui::spinner_at(ui, spot.center(), 18.0);
            let page = self.online.looking.as_ref().is_some_and(|l| l.page);
            ui::text(ui, if page { "Looking at the link…" } else { "Looking for the torrent…" }, 13.5, false, ui::c().ink);
            cancel = ui::quiet(ui, None, "Cancel", "").clicked();
        });
        if cancel {
            self.online.looking = None;
        }
    }

    fn pause_download(&mut self, id: &str) {
        if links::is_fetching(id) {
            self.online.rest.insert(id.to_owned());
        }
        links::pause(id);
        (self.online.looked, self.arrival.0) = (None, None);
    }

    /// `links` is what the list has of it.
    fn resume_download(&mut self, ctx: &egui::Context, id: &str, links: Vec<String>) {
        let rest = self.online.rest.remove(id);
        // The one that is open comes by itself.
        if rest || !self.current().is_some_and(|c| links::id_of(c) == id) {
            links::fetch_rest(id, links, ctx.clone());
        } else {
            links::go_on(id);
        }
        (self.online.looked, self.arrival.0) = (None, None);
    }

    /// Pauses the download of what is open, or goes on with it.
    pub(super) fn toggle_download(&mut self, ctx: &egui::Context) {
        let (Some(path), Some(paused)) = (self.current().map(str::to_owned), self.arrival.2) else { return };
        let id = links::id_of(&path);
        if paused {
            self.resume_download(ctx, &id, links::with_others(&path, |p| self.kind.plays(p)));
        } else {
            self.pause_download(&id);
        }
    }

    /// The film stands still because the user paused its download.
    pub(super) fn held(&self) -> bool {
        self.arrival.2 == Some(true) && self.message.is_none() && (!self.loaded || self.engine().is_some_and(Engine::waits))
    }

    fn saved_item(&mut self, row: &Row) -> Item {
        let current = self.current().filter(|c| row.links.iter().any(|l| l == c));
        let (current, picture) = (current.is_some(), row.links.iter().find(|l| links::local(l).is_some() || sites::is_site(l)).cloned());
        let percent = (row.share * 100.0).floor();
        let note = match row.done {
            true => format!("{}, on this computer", size_text(row.have)),
            _ if row.paused && row.size == 0 => format!("{percent}% downloaded, paused"),
            _ if row.paused => format!("{} of {} downloaded, paused", size_text(row.have), size_text(row.size)),
            _ if row.size == 0 => format!("{percent}% downloaded"),
            _ => format!("{} of {} downloaded", size_text(row.have), size_text(row.size)),
        };
        Item {
            picture: picture.and_then(|l| self.picture_of(&l)),
            icon: self.kind.icon(),
            title: row.title.clone(),
            note: Words::Ours(note),
            end: String::new(),
            progress: 0.0,
            watched: false,
            current,
            playing: current && self.playing(),
            missing: false,
            remove: "Delete from this computer",
            extra: Some(match (row.done, row.fetching, row.torrent) {
                (true, ..) => (glyph::FOLDER, "Show in folder"),
                (_, true, _) => (glyph::PAUSE, "Pause download"),
                _ if row.paused => (glyph::DOWNLOAD, "Resume download"),
                (_, _, false) => (glyph::DOWNLOAD, "Download the rest without playing it"),
                (_, _, true) => (glyph::DOWNLOAD, "Download the rest without playing it. Meanwhile a little is sent to others too."),
            }),
            wide: self.kind == Kind::Video,
        }
    }

    /// Stands where the row was, until the user has said yes or no.
    fn show_question(&mut self, ui: &mut Ui, row: &Row) {
        let p = ui::c();
        egui::Frame::new().fill(p.ink.gamma_multiply(0.055)).corner_radius(6).inner_margin(Margin::symmetric(12, 10)).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui::text(ui, &format!("Delete {} for good? This frees {}.", row.title, size_text(row.have)), 13.5, false, p.ink);
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if ui::primary(ui, "Delete it").clicked() {
                    self.delete_saved(ui.ctx(), row);
                }
                if ui::secondary(ui, "Keep it").clicked() {
                    self.online.asked = None;
                }
            });
        });
    }

    fn delete_saved(&mut self, ctx: &egui::Context, row: &Row) {
        self.online.asked = None;
        links::pause(&row.id);
        self.online.rest.remove(&row.id);
        if self.current().is_some_and(|c| row.links.iter().any(|l| l == c)) {
            self.clear();
        }
        let (tell, done) = channel();
        let (row, wake) = (row.clone(), ctx.clone());
        std::thread::spawn(move || {
            let gone = if row.torrent { torrent::shelf().delete(&row.id) } else { web::store().delete(&row.id) };
            // Should the same link be opened again.
            links::go_on(&row.id);
            let _ = tell.send(gone);
            wake.request_repaint();
        });
        self.online.deleting = Some(done);
    }
}

/// Shown in a window that is not the first.
pub(super) const IN_FIRST: &str = "This plays in the first window, which has the links and torrents.";
const NO_LINK: &str = "This is not a link that can be played. It should begin with https:// or magnet:";
