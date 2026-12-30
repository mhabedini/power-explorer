//! The window for new downloads. It looks what stands at a link before anything is saved.

use super::site::{Liking, Shown};
use super::tree::Tree;
use super::{name_of, near_row};
use crate::downloads::{self as fetching, Kind, New, Order, Sum};
use crate::files::size_text;
use crate::fluent::{self, Words, line, line_far};
use crate::i18n::{self, tr};
use crate::media::links::{self, Link};
use crate::media::sites::{self, Page};
use crate::media::torrent::{self, Kept};
use crate::media::web::{Access, Found, Store};
use crate::model::Status;
use crate::tray::Handed;
use crate::{ui, win};
use eframe::egui::{self, Key, Margin, Modifiers, ScrollArea, Sense, TextEdit, Ui, Vec2, vec2};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

/// The user has stopped typing after this.
const SETTLED: Duration = Duration::from_millis(450);
/// Links that are looked at together.
const TOGETHER: usize = 6;
const MOST: usize = 500;

type Answer = Result<Seen, String>;

enum Seen {
    File(Found),
    Torrent(Box<Kept>, Vec<u8>),
    Page(Arc<Page>),
}

enum Look {
    Waiting,
    Looking(Arc<AtomicBool>, Receiver<Answer>),
    Found,
    Failed(String),
}

struct Entry {
    link: String,
    torrent: bool,
    on: bool,
    look: Look,
    name: String,
    found: Found,
    kept: Option<Kept>,
    /// Of YouTube or Instagram.
    site: Option<Shown>,
    bytes: Option<Arc<Vec<u8>>>,
    ticks: Vec<bool>,
    /// It is in the list already.
    known: bool,
}

impl Drop for Entry {
    fn drop(&mut self) {
        if let Look::Looking(stop, _) = &self.look {
            stop.store(true, Relaxed);
        }
    }
}

impl Entry {
    fn new(link: Link) -> Self {
        let (link, torrent) = match link {
            Link::Web(l) => (l, false),
            Link::Torrent(l) => (l, true),
        };
        let known = fetching::manager().row(&links::id_of(&link)).is_some();
        Self {
            name: name_of(&link),
            on: true,
            look: Look::Waiting,
            found: Found::default(),
            kept: None,
            site: None,
            bytes: None,
            ticks: Vec::new(),
            link,
            torrent,
            known,
        }
    }

    fn size(&self, liking: &Liking) -> Option<u64> {
        match &self.kept {
            _ if let Some(site) = &self.site => site.size(liking),
            Some(kept) => Some(kept.parts.iter().zip(&self.ticks).filter(|(_, on)| **on).map(|(p, _)| p.size).sum()),
            None => self.found.size,
        }
    }

    fn kind(&self, liking: &Liking) -> Kind {
        match &self.kept {
            _ if let Some(site) = &self.site => site.kind(liking),
            Some(kept) => kept.parts.iter().max_by_key(|p| p.size).map_or(Kind::Other, |p| Kind::of(&p.path.to_string_lossy())),
            None => Kind::of(&self.name),
        }
    }

    /// What a player opens while it is downloaded.
    fn to_play(&self, liking: &Liking) -> Option<String> {
        match &self.site {
            _ if !matches!(self.look, Look::Found) || self.torrent => None,
            Some(site) => site.plays().then(|| site.link(liking)),
            None => (!self.found.page && matches!(self.kind(liking), Kind::Video | Kind::Music)).then(|| self.link.clone()),
        }
    }

    fn is_live(&self) -> bool {
        self.site.as_ref().is_some_and(Shown::is_live)
    }

    /// A torrent that can wait in the list until someone is there who has it.
    fn can_wait(&self) -> bool {
        links::is_torrent(&self.link) && !matches!(self.look, Look::Found)
    }

    /// Can be added now. One that could not be reached may be there later.
    fn is_ready(&self) -> bool {
        self.on
            && match &self.look {
                Look::Found if let Some(site) = &self.site => site.is_ready(),
                Look::Found => self.kept.is_none() || self.ticks.contains(&true),
                _ if self.can_wait() => true,
                Look::Failed(_) => !self.torrent && !sites::is_site(&self.link),
                _ => false,
            }
    }
}

/// A name that Windows takes for a folder.
pub fn access_of(what: &Handed) -> Access {
    Access { referer: what.referer.clone(), cookies: what.cookies.clone(), agent: what.agent.clone(), ..Default::default() }
}

const WAITS: &str = "You can add it anyway. It waits in the list, and all of its files come as soon as someone is there who has it.";

pub struct Add {
    typed: String,
    changed: Option<Instant>,
    /// The links that the items were made of.
    read: Vec<String>,
    items: Vec<Entry>,
    /// What a browser gave with a link.
    handed: HashMap<String, Handed>,
    folder: Option<PathBuf>,
    more: bool,
    connections: usize,
    limit: u64,
    user: String,
    password: String,
    sum: String,
    focus: bool,
    tree: Tree,
    free: (PathBuf, Option<u64>),
    liking: Liking,
    /// They stand together in the list, under this name.
    together: Option<bool>,
    group: Option<String>,
    /// They come into a new folder, under the name of the group or this one.
    pub(super) own_folder: bool,
    folder_name: Option<String>,
    /// To be played, once the window is closed.
    pub play: Option<String>,
    /// Files or a folder that are being chosen in a window of Windows.
    picking: Option<Receiver<Picked>>,
}

enum Picked {
    Torrents(Vec<String>),
    Folder(Option<String>),
}

impl Add {
    pub fn new() -> Self {
        Self {
            typed: String::new(),
            changed: None,
            read: Vec::new(),
            items: Vec::new(),
            handed: HashMap::new(),
            folder: None,
            more: false,
            connections: 0,
            limit: 0,
            user: String::new(),
            password: String::new(),
            sum: String::new(),
            together: None,
            group: None,
            own_folder: false,
            folder_name: None,
            focus: true,
            tree: Tree::default(),
            free: Default::default(),
            liking: Liking::new(),
            play: None,
            picking: None,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.typed.trim().is_empty()
    }

    pub fn has(&self, link: &str) -> bool {
        let link = link.trim();
        self.typed.lines().any(|l| l.trim() == link)
    }

    /// What the window is called: the one thing in it, when its name is known.
    pub fn name(&self) -> Option<String> {
        match &self.items[..] {
            [item] if !item.name.trim().is_empty() => Some(item.name.clone()),
            _ => None,
        }
    }

    /// Lets the user choose in a window of Windows, while everything else goes on.
    fn pick(&mut self, ctx: &egui::Context, choose: impl FnOnce() -> Picked + Send + 'static) {
        let (tell, answer) = channel();
        let (wake, here, language) = (ctx.clone(), ctx.viewport_id(), i18n::chosen());
        std::thread::spawn(move || {
            i18n::set(language);
            let _ = tell.send(win::with_shell(choose));
            wake.request_repaint_of(here);
        });
        self.picking = Some(answer);
    }

    fn take_picked(&mut self, ctx: &egui::Context) {
        let Some(answer) = &self.picking else { return };
        match answer.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => self.picking = None,
            Ok(picked) => {
                self.picking = None;
                match picked {
                    Picked::Torrents(all) => all.into_iter().for_each(|link| self.take(ctx, Handed { link, ..Default::default() })),
                    Picked::Folder(Some(new)) => self.folder = Some(new.into()),
                    Picked::Folder(None) => {}
                }
            }
        }
    }

    /// Puts something more in the field. With nothing, the copied text when it is a link.
    pub fn take(&mut self, ctx: &egui::Context, what: Handed) {
        let mut link = what.link.trim().to_owned();
        if link.is_empty() && self.typed.trim().is_empty() && !cfg!(test) && !crate::places::is_apart() {
            link = win::copied_text().filter(|t| t.len() < 100_000 && links::read(t).is_some()).unwrap_or_default();
        }
        if link.is_empty() {
            return;
        }
        if !self.typed.trim().is_empty() && !self.typed.ends_with('\n') {
            self.typed.push('\n');
        }
        self.typed.push_str(&link);
        if !what.name.is_empty() || !what.cookies.is_empty() || !what.referer.is_empty() {
            self.handed.insert(link, what);
        }
        self.read_links();
        ctx.request_repaint();
    }

    fn read_links(&mut self) {
        self.changed = None;
        let mut found: Vec<Link> = Vec::new();
        for link in self.typed.lines().filter_map(links::read) {
            if !found.contains(&link) && found.len() < MOST {
                found.push(link);
            }
        }
        let text = |l: &Link| match l {
            Link::Web(t) | Link::Torrent(t) => t.clone(),
        };
        self.read = found.iter().map(text).collect();
        self.items.retain(|i| self.read.contains(&i.link));
        for link in found {
            if self.items.iter().all(|i| i.link != text(&link)) {
                let mut entry = Entry::new(link);
                if let Some(name) = self.handed.get(&entry.link).map(|h| h.name.clone()).filter(|n| !n.is_empty()) {
                    entry.name = name;
                }
                self.items.push(entry);
            }
        }
        let order = |i: &Entry| self.read.iter().position(|l| *l == i.link);
        self.items.sort_by_key(order);
    }

    fn access(&self, link: &str) -> Access {
        let access = self.handed.get(link).map(access_of).unwrap_or_default();
        Access { user: self.user.trim().to_owned(), password: self.password.clone(), ..access }
    }

    /// Starts looking at the links that wait, and takes in what was found.
    fn look(&mut self, ctx: &egui::Context) {
        let mut busy = 0;
        let many = self.items.len() > 1;
        for i in 0..self.items.len() {
            let answer = match &self.items[i].look {
                Look::Looking(_, answer) => match answer.try_recv() {
                    Err(TryRecvError::Empty) => {
                        busy += 1;
                        continue;
                    }
                    Err(TryRecvError::Disconnected) => Err("The link could not be looked at.".into()),
                    Ok(answer) => answer,
                },
                _ => continue,
            };
            let named = self.handed.get(&self.items[i].link).is_some_and(|h| !h.name.is_empty());
            let item = &mut self.items[i];
            match answer {
                Err(why) => {
                    // Alone it may need a password first. Among others it is left out.
                    item.on &= !many || links::is_torrent(&item.link);
                    item.look = Look::Failed(why);
                }
                Ok(Seen::File(found)) => {
                    if !named {
                        item.name = found.name.clone();
                    }
                    // A page is seldom what someone wants to keep.
                    item.on &= !found.page;
                    item.found = found;
                    item.look = Look::Found;
                }
                Ok(Seen::Page(page)) => {
                    item.name = page.title.clone();
                    if let [part] = &page.parts[..] {
                        item.name = crate::media::library::title(&part.name);
                    }
                    item.on &= !(many && page.live.is_some());
                    item.site = Some(Shown::new(ctx, page));
                    item.look = Look::Found;
                }
                Ok(Seen::Torrent(kept, bytes)) => {
                    item.known = fetching::manager().row(&kept.hash).is_some_and(|r| !r.from_player);
                    item.name = kept.name.clone();
                    item.ticks = vec![true; kept.parts.len()];
                    (item.kept, item.bytes, item.torrent) = (Some(*kept), Some(Arc::new(bytes)), true);
                    item.look = Look::Found;
                }
            }
        }
        for i in 0..self.items.len() {
            if busy >= TOGETHER || !matches!(self.items[i].look, Look::Waiting) {
                continue;
            }
            busy += 1;
            let (link, torrent) = (self.items[i].link.clone(), self.items[i].torrent);
            let access = self.access(&link);
            let stop = Arc::new(AtomicBool::new(false));
            let (tell, answer) = channel();
            let (halt, wake, here) = (stop.clone(), ctx.clone(), ctx.viewport_id());
            std::thread::spawn(move || {
                let of_torrent = || torrent::shelf().look(&link, &halt).map(|(kept, bytes)| Seen::Torrent(Box::new(kept), bytes));
                let seen = if torrent {
                    of_torrent()
                } else if sites::is_site(&link) {
                    sites::look(&link, &halt).map(Seen::Page)
                } else {
                    match Store::probe(&link, &access, &halt) {
                        // A torrent file under a name that does not say so.
                        Ok(found) if links::is_torrent_file(&found.name) => of_torrent().or(Ok(Seen::File(found))),
                        other => other.map(Seen::File),
                    }
                };
                let _ = tell.send(seen);
                wake.request_repaint_of(here);
            });
            self.items[i].look = Look::Looking(stop, answer);
        }
    }

    fn folder_of(&self, item: &Entry) -> PathBuf {
        let folder = self.folder.clone().unwrap_or_else(|| fetching::manager().settings().folder_for(item.kind(&self.liking)));
        if self.own_folder && self.may_have_folder() { folder.join(self.name_of_folder()) } else { folder }
    }

    /// A torrent of its own makes its folder anyway.
    fn may_have_folder(&self) -> bool {
        !matches!(&self.items[..], [item] if item.torrent)
    }

    fn name_of_folder(&self) -> String {
        let group = self.group_of();
        if !group.is_empty() {
            return fetching::folder_name(&group);
        }
        if let Some(given) = self.folder_name.as_ref().filter(|n| !n.trim().is_empty()) {
            return fetching::folder_name(given);
        }
        match (self.own_name(), &self.items[..]) {
            (Some(name), _) => fetching::folder_name(&name),
            // The title of a video has no end like a file.
            (None, [item]) if item.site.is_some() => fetching::folder_name(&item.name),
            (None, [item]) => fetching::folder_name_of(&item.name),
            _ => tr("New folder"),
        }
    }

    /// How many downloads this becomes.
    fn count(&self) -> usize {
        self.items.iter().filter(|i| i.is_ready()).map(|i| i.site.as_ref().map_or(1, |s| s.wanted(&i.name, &self.liking).len())).sum()
    }

    /// A playlist or a post is one thing already, and has a name.
    fn own_name(&self) -> Option<String> {
        let mut many = self.items.iter().filter(|i| i.is_ready() && i.site.as_ref().is_some_and(|s| s.wanted(&i.name, &self.liking).len() > 1));
        many.next().filter(|_| many.next().is_none()).map(|i| fetching::group_name(&i.name))
    }

    /// The name of the group that they come into, or empty.
    fn group_of(&self) -> String {
        if self.count() < 2 || !self.together.unwrap_or(self.own_name().is_some()) {
            return String::new();
        }
        let given = self.group.clone().map(|g| fetching::group_name(&g)).filter(|g| !g.is_empty());
        given.or(self.own_name()).filter(|g| !g.is_empty()).unwrap_or_else(|| tr("New group"))
    }

    /// Whether several downloads are to stand together.
    fn grouping(&mut self, ui: &mut Ui) {
        if self.count() < 2 {
            return;
        }
        let p = ui::c();
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let mut on = self.together.unwrap_or(self.own_name().is_some());
            if fluent::switch(ui, &mut on, "Keep them together as a group") {
                self.together = Some(on);
            }
            ui::text(ui, "Keep them together as a group", 14.0, false, p.ink);
        });
        if self.group_of().is_empty() {
            return;
        }
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(vec2(56.0, 32.0), near_row(), |ui| ui::text(ui, "Name", 14.0, false, p.muted));
            let mut name = self.group.clone().unwrap_or_else(|| self.group_of());
            let field = TextEdit::singleline(&mut name).align(egui::Align2([ui::near(), egui::Align::Center])).margin(Margin::symmetric(10, 6)).desired_width(ui.available_width() - 20.0);
            if ui.add(field).changed() {
                self.group = Some(name);
            }
        });
    }

    /// Hands what is ready to the manager. What is still looked at stays.
    pub fn begin(mut self, start: bool) -> Option<Self> {
        let many = self.items.len() > 1;
        let group = self.group_of();
        if self.items.iter().any(|i| i.site.is_some() && i.is_ready()) {
            self.liking.save();
        }
        for item in self.items.iter().filter(|i| i.is_ready()) {
            if let Some(site) = &item.site {
                for (link, name, size) in site.wanted(&item.name, &self.liking) {
                    let folder = self.folder_of(item);
                    let titles = self.liking.titles.clone();
                    let new = New { link, name, size, folder, titles, connections: self.connections, limit: self.limit, start, group: group.clone(), ..Default::default() };
                    fetching::manager().order(Order::Add(Box::new(new)));
                }
                continue;
            }
            let new = New {
                link: item.link.clone(),
                torrent: item.bytes.clone(),
                wanted: item.kept.is_some().then(|| (0..item.ticks.len()).filter(|&i| item.ticks[i]).collect()),
                name: if item.kept.is_some() { String::new() } else { item.name.clone() },
                folder: self.folder_of(item),
                size: item.size(&self.liking),
                access: self.access(&item.link),
                connections: self.connections,
                limit: self.limit,
                check: Sum::read(&self.sum).filter(|_| !many && !item.torrent),
                start,
                titles: String::new(),
                group: group.clone(),
                address: None,
            };
            fetching::manager().order(Order::Add(Box::new(new)));
        }
        let left: Vec<String> = self.items.iter().filter(|i| i.on && !i.is_ready() && matches!(i.look, Look::Waiting | Look::Looking(..))).map(|i| i.link.clone()).collect();
        if left.is_empty() {
            return None;
        }
        self.typed = left.join("\n");
        self.items.retain(|i| left.contains(&i.link));
        self.read = left;
        Some(self)
    }

    /// True when it is to be closed.
    pub fn show(&mut self, ui: &mut Ui) -> bool {
        let ctx = &ui.ctx().clone();
        self.take_picked(ctx);
        if self.changed.is_some_and(|t| t.elapsed() >= SETTLED) {
            self.read_links();
        } else if self.changed.is_some() {
            ctx.request_repaint_after(SETTLED);
        }
        self.look(ctx);
        let (mut close, mut begin, mut play) = (false, None, None);
        let paste = ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter));
        {
            ui::text(ui, "Add downloads", 20.0, true, ui::c().ink);
            ui::small(ui, "One link in each line: files, videos of YouTube and Instagram, magnet links or the paths of torrent files.");
            self.field(ui);
            // The buttons stay at the bottom of the window.
            let room = ui.available_height() - 48.0;
            ScrollArea::vertical().id_salt("adding").max_height(room.max(100.0)).auto_shrink(false).show(ui, |ui| {
                ui.with_layout(ui::column(), |ui| {
                    // Clear of the scroll bar.
                    ui.set_width(ui.available_width() - 12.0);
                    match self.items.len() {
                        0 if self.typed.trim().is_empty() => {}
                        0 if self.changed.is_none() => {
                            ui::notice(ui, Status::Warn, "There is no link in this. It should begin with https:// or magnet:");
                        }
                        0 => {}
                        1 => self.one(ui),
                        _ => self.many(ui),
                    }
                    if !self.items.is_empty() {
                        self.grouping(ui);
                        self.place(ui);
                        self.extras(ui);
                    }
                });
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let ready = self.items.iter().filter(|i| i.is_ready()).count();
                ui.add_enabled_ui(ready > 0, |ui| {
                    let text = if ready > 1 { format!("Download {ready} files") } else { "Download".to_owned() };
                    if ui::primary(ui, &text).clicked() || paste && ready > 0 {
                        begin = Some(true);
                    }
                    if ui::tip(ui::secondary(ui, "Add, start later"), "It is in the list and waits until you start it.").clicked() {
                        begin = Some(false);
                    }
                });
                if let [item] = &self.items[..]
                    && let Some(link) = item.to_play(&self.liking)
                {
                    let (text, hint) = if item.is_live() { ("Watch", "") } else { ("Play while downloading", "It opens in the player, and the file is yours in the end.") };
                    let button = ui::secondary(ui, text);
                    if if hint.is_empty() { button } else { ui::tip(button, hint) }.clicked() {
                        begin = item.is_ready().then_some(true);
                        play = Some(link);
                    }
                }
                close = ui::secondary(ui, "Cancel").clicked();
            });
        }
        if let Some(start) = begin {
            match std::mem::replace(self, Self::new()).begin(start) {
                Some(rest) => *self = rest,
                None => close = true,
            }
        }
        self.play = play;
        close || self.play.is_some()
    }

    fn field(&mut self, ui: &mut Ui) {
        let field = TextEdit::multiline(&mut self.typed)
            .hint_text(tr("Paste links here"))
            .desired_rows(3)
            .margin(Margin::symmetric(10, 8))
            .desired_width(f32::INFINITY);
        ScrollArea::vertical().id_salt("links").max_height(84.0).show(ui, |ui| {
            let response = ui.add(field);
            if std::mem::take(&mut self.focus) {
                response.request_focus();
            }
            if response.changed() {
                self.changed = Some(Instant::now());
            }
        });
        let ctx = ui.ctx().clone();
        ui.horizontal(|ui| {
            if ui::secondary(ui, "Paste").clicked()
                && let Some(link) = win::copied_text().filter(|t| !t.trim().is_empty())
            {
                self.take(&ctx, Handed { link, ..Default::default() });
            }
            ui.add_enabled_ui(self.picking.is_none(), |ui| {
                if ui::secondary(ui, "Open a torrent file").clicked() {
                    self.pick(&ctx, || Picked::Torrents(win::open_files("Open a torrent file", &[("Torrents", "*.torrent".to_owned())], true)));
                }
            });
        });
    }

    fn one(&mut self, ui: &mut Ui) {
        let p = ui::c();
        let mut again = false;
        let item = &mut self.items[0];
        ui.add_space(4.0);
        if let Some(site) = &item.site {
            item.known = !site.is_many() && fetching::manager().row(&site.link(&self.liking)).is_some_and(|r| !r.from_player);
        }
        if item.can_wait() {
            item.known = fetching::manager().row(&links::id_of(&item.link)).is_some_and(|r| !r.from_player);
        }
        if item.known {
            ui::notice(ui, Status::Warn, "This is in the list already. It goes on where it was, and nothing is fetched twice.");
        }
        match &item.look {
            Look::Waiting | Look::Looking(..) => {
                ui::working(ui, if links::is_torrent(&item.link) { "Looking for people who have it…" } else { "Looking at the link…" });
                if item.can_wait() {
                    ui::small(ui, WAITS);
                }
                return;
            }
            Look::Failed(_) if item.can_wait() => {
                ui::notice(ui, Status::Warn, "Nobody who has this torrent is there at the moment.");
                ui::small(ui, WAITS);
                again = ui::secondary(ui, "Look again").clicked();
            }
            Look::Failed(why) => {
                ui::notice(ui, Status::Fail, why);
                again = ui::secondary(ui, "Look again").clicked();
            }
            Look::Found => {}
        }
        if again {
            item.look = Look::Waiting;
            self.more = true;
            return;
        }
        if let Some(site) = &mut item.site {
            site.show(ui, &mut item.name, &mut self.liking);
            return;
        }
        if item.found.page {
            ui::notice(ui, Status::Warn, "This link leads to a web page, not to a file. Copy the link of the file itself.");
            ui::tick(ui, &mut item.on, "Save the page anyway");
        }
        ui.horizontal(|ui| {
            let (spot, _) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::hover());
            ui::glyph(ui, spot.center(), item.kind(&self.liking).glyph(), 22.0, p.accent);
            let size = item.size(&self.liking).map_or_else(|| "The size is not known".to_owned(), size_text);
            let room = (ui.available_width() - 150.0).max(100.0);
            if item.kept.is_some() {
                let (rect, _) = ui.allocate_exact_size(vec2(room, 32.0), Sense::hover());
                line(ui, rect.with_min_y(rect.top() + 6.0), &Words::Name(item.name.clone()), 15.0, true, p.ink);
            } else {
                let field = TextEdit::singleline(&mut item.name).margin(Margin::symmetric(10, 7)).desired_width(room - 20.0);
                ui.add(field).widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, tr("Name of the file")));
            }
            ui::text(ui, &size, 14.0, false, p.muted);
        });
        if item.found.size.is_some() && !item.found.parts && !item.found.stream {
            ui::small(ui, "This site gives a file only as a whole. After a pause it begins again from the start.");
        }
        if item.found.stream {
            ui::small(ui, "This is a stream of many pieces. They are joined into one file.");
        }
        if let Some(kept) = &item.kept
            && kept.parts.len() > 1
        {
            let on = item.ticks.iter().filter(|t| **t).count();
            if let Some(all) = ui::tick_all(ui, on, kept.parts.len(), &format!("{on} of {} files", kept.parts.len())) {
                item.ticks.fill(all);
            }
            let height = (kept.parts.len() as f32 * 30.0 + 10.0).clamp(70.0, 190.0);
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
            ui.painter().rect(rect, 5.0, p.ground, egui::Stroke::new(1.0, p.card_line), egui::StrokeKind::Inside);
            fluent::within(ui, rect.shrink(4.0), ui::column(), |ui| self.tree.show(ui, &kept.parts, &mut item.ticks, false));
        }
    }

    fn many(&mut self, ui: &mut Ui) {
        let p = ui::c();
        let on = self.items.iter().filter(|i| i.on).count();
        let total: u64 = self.items.iter().filter(|i| i.on).filter_map(|i| i.size(&self.liking)).sum();
        ui.add_space(4.0);
        if self.items.iter().any(|i| i.link.starts_with("https://www.youtube.com/")) {
            self.liking.for_many(ui);
            ui.add_space(4.0);
        }
        if let Some(all) = ui::tick_all(ui, on, self.items.len(), &format!("{on} of {} chosen, {}", self.items.len(), size_text(total))) {
            self.items.iter_mut().for_each(|i| i.on = all);
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        for item in &mut self.items {
            let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
            response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, item.on, &item.name));
            if response.clicked() {
                item.on = !item.on;
            }
            if response.hovered() {
                ui.painter().rect_filled(rect, 4.0, p.ink.gamma_multiply(0.05));
            }
            if response.has_focus() {
                ui::focus_ring(ui, rect.shrink(1.0));
            }
            ui::tick_box(ui, ui::part(rect, 4.0, 18.0).center(), item.on, false);
            let end = ui::part(rect, rect.width() - 268.0, 260.0).with_min_y(rect.top() + 8.0);
            match &item.look {
                Look::Waiting | Look::Looking(..) => ui::spinner_at(ui, ui::part(rect, rect.width() - 26.0, 18.0).center(), 14.0),
                Look::Failed(_) if item.can_wait() => {
                    line_far(ui, end, &Words::ours("Waits until someone has it"), 12.5, false, p.warn);
                }
                Look::Failed(why) => {
                    line_far(ui, end, &Words::ours(why), 12.5, false, p.fail);
                }
                Look::Found if item.found.page => {
                    line_far(ui, end, &Words::ours("A web page, not a file"), 12.5, false, p.warn);
                }
                Look::Found if item.known => {
                    line_far(ui, end, &Words::ours("In the list already"), 12.5, false, p.warn);
                }
                Look::Found if item.is_live() => {
                    line_far(ui, end, &Words::ours("A live broadcast"), 12.5, false, p.warn);
                }
                Look::Found if let Some(site) = item.site.as_ref().filter(|s| s.is_many()) => {
                    line_far(ui, end, &Words::Ours(format!("{} files", site.page.parts.len())), 13.0, false, p.muted);
                }
                Look::Found => {
                    line_far(ui, end, &Words::Ours(item.size(&self.liking).map(size_text).unwrap_or_default()), 13.0, false, p.muted);
                }
            }
            let name = ui::part(rect, 32.0, rect.width() - 32.0 - 276.0).with_min_y(rect.top() + 7.0);
            line(ui, name, &Words::Name(item.name.clone()), 14.0, false, p.ink);
        }
    }

    /// The folder, and whether there is room in it.
    fn place(&mut self, ui: &mut Ui) {
        let p = ui::c();
        let first = self.items.iter().find(|i| i.on).unwrap_or(&self.items[0]);
        let folder = self.folder_of(first);
        let mixed = self.folder.is_none() && self.items.iter().any(|i| i.on && self.folder_of(i) != folder);
        if self.free.0 != folder {
            let near = folder.ancestors().find(|f| f.exists()).map(|f| f.to_path_buf());
            self.free = (folder.clone(), near.and_then(|f| win::free_space(&f)));
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(vec2(56.0, 32.0), near_row(), |ui| ui::text(ui, "Folder", 14.0, false, p.muted));
            let (rect, _) = ui.allocate_exact_size(vec2((ui.available_width() - 120.0).max(80.0), 32.0), Sense::hover());
            let text = if mixed { Words::ours("Each kind of file in its own folder") } else { Words::Name(i18n::whole(&folder.to_string_lossy())) };
            line(ui, rect.with_min_y(rect.top() + 6.0), &text, 14.0, false, p.ink);
            ui.add_enabled_ui(self.picking.is_none(), |ui| {
                if ui::secondary(ui, "Change").clicked() {
                    self.pick(&ui.ctx().clone(), || Picked::Folder(win::pick_folder("Where the files are saved")));
                }
            });
        });
        if self.may_have_folder() {
            let text = if self.count() > 1 { "In a folder of their own" } else { "In a folder of its own" };
            ui::tick(ui, &mut self.own_folder, text);
            // A group gives its name to the folder.
            if self.own_folder && self.group_of().is_empty() {
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(vec2(56.0, 32.0), near_row(), |ui| ui::text(ui, "Name", 14.0, false, p.muted));
                    let mut name = self.folder_name.clone().unwrap_or_else(|| self.name_of_folder());
                    let field = TextEdit::singleline(&mut name).align(egui::Align2([ui::near(), egui::Align::Center])).margin(Margin::symmetric(10, 6)).desired_width(ui.available_width() - 20.0);
                    let field = ui.add(field);
                    field.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, tr("Name of the folder")));
                    if field.changed() {
                        self.folder_name = Some(name);
                    }
                });
            }
        }
        let need: u64 = self.items.iter().filter(|i| i.on).filter_map(|i| i.size(&self.liking)).sum();
        if let Some(free) = self.free.1 {
            if need > free {
                ui::notice(ui, Status::Fail, &format!("There is not enough room: {} free, {} needed.", size_text(free), size_text(need)));
            } else {
                ui::small(ui, &format!("{} free on the drive", size_text(free)));
            }
        }
    }

    fn extras(&mut self, ui: &mut Ui) {
        ui.add_space(4.0);
        let symbol = if self.more { '\u{E70E}' } else { '\u{E70D}' };
        if ui::quiet(ui, Some(symbol), "More choices", "").clicked() {
            self.more = !self.more;
        }
        if !self.more {
            return;
        }
        let settings = fetching::manager().settings();
        let row = |ui: &mut Ui, name: &str, add: &mut dyn FnMut(&mut Ui)| {
            ui.horizontal(|ui| {
                ui.allocate_ui_with_layout(vec2(190.0, 32.0), near_row(), |ui| {
                    ui.set_min_width(190.0);
                    ui::text(ui, name, 14.0, false, ui::c().ink);
                });
                add(ui);
            });
        };
        if self.items.iter().any(|i| !i.torrent) {
            row(ui, "Connections for a file", &mut |ui| {
                let mut n = if self.connections == 0 { settings.connections } else { self.connections };
                if ui.add(egui::DragValue::new(&mut n).range(1..=16).speed(0.05)).changed() {
                    self.connections = n;
                }
            });
        }
        row(ui, "Limit, KB a second", &mut |ui| {
            ui.add(egui::DragValue::new(&mut self.limit).range(0..=1_000_000).speed(16));
            ui::text(ui, "0 is no limit", 12.5, false, ui::c().muted);
        });
        if self.items.iter().any(|i| !i.torrent && i.site.is_none()) {
            row(ui, "Name and password", &mut |ui| {
                ui.add(TextEdit::singleline(&mut self.user).hint_text(tr("Name")).margin(Margin::symmetric(8, 7)).desired_width(150.0));
                ui.add(TextEdit::singleline(&mut self.password).password(true).hint_text(tr("Password")).margin(Margin::symmetric(8, 7)).desired_width(150.0));
            });
            ui::small(ui, "Only if the site asks for them. They are kept so that only your account in Windows can read them.");
        }
        if let [item] = &self.items[..]
            && !item.torrent
            && item.site.is_none()
        {
            row(ui, "Checksum", &mut |ui| {
                ui.add(TextEdit::singleline(&mut self.sum).hint_text("SHA-256, SHA-1, MD5").margin(Margin::symmetric(8, 7)).desired_width(320.0));
            });
            if !self.sum.trim().is_empty() {
                match Sum::read(&self.sum) {
                    Some((kind, _)) => ui::small(ui, &format!("The file is compared with this {} when it is here.", kind.name())),
                    None => ui::notice(ui, Status::Warn, "This is no checksum. It has 32, 40 or 64 letters and numbers."),
                }
            }
        }
    }
}
