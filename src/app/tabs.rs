//! The tabs in the top bar: folders, and the apps. An app is open in one tab only, as there is one
//! player and one list of downloads.

use super::*;
use crate::explorer::place::Place;
use crate::fluent::Words;
use crate::pages::explorer::{self, Wish};
use crate::{explorer as files, fluent};
use eframe::egui::{Color32, Context, CursorIcon, Id, Key, Modifiers, Response, Stroke, StrokeKind};

pub(super) struct Tab {
    pub id: u64,
    pub nav: Nav,
    /// The pages before this one, for the arrow in the top bar. A folder keeps its own.
    pub past: Vec<Nav>,
    pub ahead: Vec<Nav>,
}

pub(super) struct Tabs {
    all: Vec<Tab>,
    at: usize,
    next: u64,
    /// Folders whose tabs were closed, to open them again.
    closed: Vec<Place>,
    /// The tab that files are held over, and since when.
    held: Option<(u64, Instant)>,
    kept: Vec<Place>,
}

/// All pages of the PC check are one app.
fn same_app(a: Nav, b: Nav) -> bool {
    a == b || a.in_check() && b.in_check()
}

impl Tabs {
    pub fn new(nav: Nav) -> Self {
        Self { all: vec![Tab { id: 1, nav, past: Vec::new(), ahead: Vec::new() }], at: 0, next: 2, closed: Vec::new(), held: None, kept: Vec::new() }
    }

    pub fn now(&mut self) -> &mut Tab {
        &mut self.all[self.at]
    }

    pub fn id(&self) -> u64 {
        self.all[self.at].id
    }

    /// Beside the one that is open. Returns its place.
    fn add(&mut self, nav: Nav) -> usize {
        let id = self.next;
        self.next += 1;
        self.all.insert(self.at + 1, Tab { id, nav, past: Vec::new(), ahead: Vec::new() });
        self.at + 1
    }

    fn place_of(&self, nav: Nav) -> Option<usize> {
        self.all.iter().position(|t| same_app(t.nav, nav))
    }

    /// Where the one stands that is shown after this one is closed: the next, or else the one before.
    fn after_closing(&self, at: usize) -> usize {
        match () {
            _ if at < self.at => self.at - 1,
            _ if at == self.at => at.min(self.all.len().saturating_sub(2)),
            _ => self.at,
        }
    }

    pub fn every(&mut self) -> impl Iterator<Item = &mut Tab> {
        self.all.iter_mut()
    }
}

/// What the user wants of the tabs.
enum Ask {
    Show(usize),
    Close(usize),
    CloseOthers(usize),
    New,
    Double(usize),
    Move(usize, usize),
}

const WIDEST: f32 = 214.0;
const NARROWEST: f32 = 46.0;

impl App {
    // --- Going from one to another ---

    pub(super) fn go(&mut self, ctx: &Context, nav: Nav) {
        // They are in the first window.
        if nav == Nav::Downloads && !tray::may(&tray::Ask::ShowDownloads) {
            return;
        }
        if nav == self.nav {
            return;
        }
        // From one page of an app to another, and from the list of all apps, it stays the same tab.
        let other = self.tabs.place_of(nav).filter(|at| *at != self.tabs.at);
        if let Some(at) = other {
            let before = self.tabs.all[at].nav;
            self.show_tab(ctx, at);
            if before != nav {
                self.go(ctx, nav);
            }
        } else if self.nav == Nav::Home || same_app(self.nav, nav) {
            let old = self.nav;
            let tab = self.tabs.now();
            tab.past.push(old);
            tab.ahead.clear();
            self.open(ctx, nav);
        } else {
            let at = self.tabs.add(nav);
            if nav == Nav::Files {
                let id = self.tabs.all[at].id;
                self.explorer.open(ctx, id, Place::Home);
            }
            self.show_tab(ctx, at);
        }
    }

    pub(super) fn can_go(&self) -> [bool; 2] {
        let tab = &self.tabs.all[self.tabs.at];
        if tab.nav == Nav::Files { self.explorer.can_go(tab.id) } else { [!tab.past.is_empty(), !tab.ahead.is_empty()] }
    }

    pub(super) fn step(&mut self, ctx: &Context, back: bool) {
        if self.nav == Nav::Files {
            return self.explorer.step(ctx, self.tabs.id(), back);
        }
        let now = self.nav;
        let tab = self.tabs.now();
        let (from, to) = if back { (&mut tab.past, &mut tab.ahead) } else { (&mut tab.ahead, &mut tab.past) };
        if let Some(nav) = from.pop() {
            to.push(now);
            self.open(ctx, nav);
        }
    }

    fn show_tab(&mut self, ctx: &Context, at: usize) {
        self.tabs.at = at.min(self.tabs.all.len() - 1);
        let nav = self.tabs.now().nav;
        // What is typed or open in the tab before does not follow.
        ctx.memory_mut(|m| {
            if let Some(id) = m.focused() {
                m.surrender_focus(id);
            }
        });
        self.open(ctx, nav);
    }

    /// Opens a folder in a tab of its own.
    pub(super) fn folder_tab(&mut self, ctx: &Context, place: Place, front: bool) {
        let at = self.tabs.add(Nav::Files);
        let id = self.tabs.all[at].id;
        self.explorer.open(ctx, id, place);
        if front {
            self.show_tab(ctx, at);
        }
    }

    /// From outside: a folder, or a file to show in its folder. A tab that still stands at Home is used.
    pub(super) fn folder_asked(&mut self, ctx: &Context, path: &str, choose: bool) {
        let fresh = self.nav == Nav::Files && self.explorer.place(self.tabs.id()) == Some(&Place::Home) && self.can_go() == [false; 2];
        if !fresh {
            self.folder_tab(ctx, Place::Home, true);
        }
        let tab = self.tabs.id();
        match () {
            _ if path.is_empty() => {}
            _ if choose => self.explorer.show_file(ctx, tab, path),
            _ => self.explorer.open(ctx, tab, Place::Folder(files::place::tidy(path))),
        }
        if !fresh && !path.is_empty() {
            // It never was at Home for the user.
            self.explorer.forget_way(tab);
        }
    }

    fn close_tab(&mut self, ctx: &Context, at: usize) {
        if self.tabs.all.len() == 1 {
            return ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        let next = self.tabs.after_closing(at);
        let (id, nav, showing) = (self.tabs.all[at].id, self.tabs.all[at].nav, at == self.tabs.at);
        if nav == Nav::Files {
            if let Some(place) = self.explorer.place(id) {
                self.tabs.closed.push(place.clone());
            }
            self.explorer.close(id);
        }
        // A player without a tab would play from nowhere.
        if let Some(player) = self.player_at(nav) {
            player.pause();
        }
        if showing {
            // The page is left while it is still known which one it was.
            let nav = self.tabs.all[if next >= at { next + 1 } else { next }].nav;
            self.tabs.at = if next >= at { next + 1 } else { next };
            self.open(ctx, nav);
        }
        self.tabs.all.remove(at);
        self.tabs.at = next;
    }

    /// The keys for tabs, as in a browser.
    pub(super) fn tab_keys(&mut self, ctx: &Context) {
        const CTRL: Modifiers = Modifiers::COMMAND;
        let shift = CTRL | Modifiers::SHIFT;
        let pressed = |m, k| ctx.input_mut(|i| i.consume_key(m, k));
        let count = self.tabs.all.len();
        if pressed(shift, Key::T) {
            if let Some(place) = self.tabs.closed.pop() {
                self.folder_tab(ctx, place, true);
            }
        } else if pressed(CTRL, Key::T) {
            self.folder_tab(ctx, Place::Home, true);
        } else if pressed(CTRL, Key::W) || pressed(CTRL, Key::F4) {
            self.close_tab(ctx, self.tabs.at);
        } else if pressed(shift, Key::Tab) || pressed(CTRL, Key::PageUp) {
            self.show_tab(ctx, (self.tabs.at + count - 1) % count);
        } else if pressed(CTRL, Key::Tab) || pressed(CTRL, Key::PageDown) {
            self.show_tab(ctx, (self.tabs.at + 1) % count);
        }
        for (n, key) in [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9].into_iter().enumerate() {
            if pressed(CTRL, key) {
                // The last key is for the last tab.
                let at = if n == 8 { count - 1 } else { n };
                if at < count {
                    self.show_tab(ctx, at);
                }
            }
        }
        if self.nav != Nav::Files {
            if pressed(Modifiers::ALT, Key::ArrowLeft) {
                self.step(ctx, true);
            } else if pressed(Modifiers::ALT, Key::ArrowRight) {
                self.step(ctx, false);
            }
        }
    }

    // --- What a folder asks for ---

    pub(super) fn show_files(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.explorer.apps = self.app_notes();
        let tab = self.tabs.id();
        for wish in self.explorer.show(ui, tab) {
            match wish {
                Wish::Tab(place, front) => self.folder_tab(&ctx, place, front),
                Wish::Window(path) => {
                    if self.tour.is_none()
                        && let Err(why) = tray::new_window(Some(&path))
                    {
                        self.message = Some(why);
                    }
                }
                Wish::Go(nav) => {
                    let nav = self.app_start(nav);
                    self.go(&ctx, nav);
                }
                Wish::Play(paths) => {
                    let nav = player_for(&paths);
                    self.go(&ctx, nav);
                    if let Some(player) = self.player_at(nav) {
                        player.open_paths(&ctx, &paths);
                    }
                }
                Wish::Archive(file) => {
                    self.go(&ctx, Nav::Archives);
                    self.archives.open(&ctx, &file);
                }
                Wish::View(files, at) => {
                    self.go(&ctx, Nav::Viewer);
                    self.viewer.open(&ctx, files, at);
                }
                Wish::Torrents(all) => {
                    let all = all.into_iter().map(|link| tray::Handed { link, ..Default::default() }).collect();
                    self.downloads.lock().offer_all(&ctx, all);
                }
                Wish::Search => self.search_all(&ctx),
            }
        }
        self.keep_tabs();
    }

    /// Opens the search bar, or the page where it is turned on.
    pub(super) fn search_all(&mut self, ctx: &Context) {
        if self.search.is_on() && self.tour.is_none() {
            std::thread::spawn(|| {
                crate::search::bar::start();
                crate::search::bar::open();
            });
        } else {
            self.go(ctx, Nav::Search);
        }
    }

    /// The apps for Home and the side of the explorer, with what each is doing.
    fn app_notes(&mut self) -> Vec<explorer::App> {
        let view = fetching::manager().view();
        let running = view.running() > 0;
        let work = desk().rows().iter().find(|r| !r.state.is_over()).map(|r| r.what.name());
        let checking = !self.pending().is_empty();
        let playing = |p: &Player, note: &str| match p.current_path() {
            Some(path) if p.playing() => Words::Name(p.title_of(&path)),
            _ => Words::ours(note),
        };
        let app = |nav, note, live| explorer::App { nav, note, live };
        vec![
            app(Nav::Downloads, Words::ours(if view.down > 0 { format!("{}/s", files::size_of(view.down)) } else { "Files and torrents".into() }), running),
            app(Nav::Music, playing(&self.music, "Songs and playlists"), self.music.playing()),
            app(Nav::Video, playing(&self.video, "Films and series"), self.video.playing()),
            app(Nav::Archives, Words::ours(work.unwrap_or("RAR, 7z, ZIP and more")), work.is_some()),
            app(Nav::Viewer, Words::ours("Photos, PDFs, Office, books"), false),
            app(Nav::Overview, Words::ours(if checking { "Checking…" } else { "How healthy it is" }), checking),
            app(Nav::Space, Words::ours("Big and repeated files"), self.space.running()),
            app(Nav::Search, Words::ours("Files, apps and sums"), false),
            app(Nav::Wallpaper, Words::ours("Pictures and videos"), false),
            app(Nav::Island, Words::ours("Always in sight"), false),
            app(Nav::Settings, Words::ours("Language, colours, files"), false),
            app(Nav::Home, Words::ours("With all that goes on"), false),
        ]
    }

    /// The folders that are open are noted, for the next time.
    fn keep_tabs(&mut self) {
        if self.tour.is_some() || tray::is_guest() {
            return;
        }
        let places: Vec<Place> = self.tabs.all.iter().filter(|t| t.nav == Nav::Files).filter_map(|t| self.explorer.place(t.id).cloned()).collect();
        if places != self.tabs.kept {
            self.tabs.kept.clone_from(&places);
            files::settings::change(|s| s.tabs = if s.again { places } else { Vec::new() });
        }
    }

    // --- The strip ---

    /// Draws them from the left, and returns where they end.
    pub(super) fn tab_strip(&mut self, ui: &mut Ui, rect: Rect) -> f32 {
        let ctx = ui.ctx().clone();
        let count = self.tabs.all.len();
        const PLUS: f32 = 34.0;
        const LIST: f32 = 30.0;
        let whole = rect.width() - PLUS;
        let fit = ((whole / NARROWEST).floor() as usize).max(1);
        let many = count > fit || whole / (count as f32) < 90.0;
        let room = whole - if many { LIST } else { 0.0 };
        let fit = ((room / NARROWEST).floor() as usize).max(1).min(count);
        let width = (room / fit as f32).min(WIDEST);
        // The one that is open is always among them.
        let first = self.tabs.at.saturating_sub(fit - 1).min(count - fit);
        let mut ask = None;
        for (n, at) in (first..first + fit).enumerate() {
            let place = Rect::from_min_size(pos2(rect.left() + n as f32 * width, rect.top() + 4.0), vec2(width, 33.0));
            if let Some(asked) = self.tab(ui, place, at, first, width) {
                ask = Some(asked);
            }
        }
        let mut end = rect.left() + fit as f32 * width + 2.0;
        let small = |end: f32, side: f32| Rect::from_center_size(pos2(end + side / 2.0, rect.top() + 20.0), vec2(28.0, 28.0));
        if fluent::icon_at(ui, small(end, PLUS), Id::unique("new tab"), '\u{E710}', "New tab (Ctrl+T)").clicked() {
            ask = Some(Ask::New);
        }
        end += PLUS;
        if many {
            let button = fluent::icon_at(ui, small(end, LIST), Id::unique("all tabs"), '\u{E70D}', "All tabs");
            let names: Vec<_> = (0..count).map(|i| self.tab_face(&ctx, i).0).collect();
            fluent::menu(&button, false, |ui| {
                for (i, name) in names.iter().enumerate() {
                    if fluent::item(ui, (i == self.tabs.at).then_some('\u{E73E}'), name) {
                        ask = Some(Ask::Show(i));
                    }
                }
            });
            end += LIST;
        }
        match ask {
            Some(Ask::Show(at)) => self.show_tab(&ctx, at),
            Some(Ask::Close(at)) => self.close_tab(&ctx, at),
            Some(Ask::New) => self.folder_tab(&ctx, Place::Home, true),
            Some(Ask::CloseOthers(keep)) => {
                self.show_tab(&ctx, keep);
                let id = self.tabs.id();
                while let Some(at) = self.tabs.all.iter().position(|t| t.id != id) {
                    self.close_tab(&ctx, at);
                }
            }
            Some(Ask::Double(at)) => {
                if let Some(place) = self.explorer.place(self.tabs.all[at].id).cloned() {
                    self.folder_tab(&ctx, place, true);
                }
            }
            Some(Ask::Move(from, to)) if to < count => {
                let open = self.tabs.id();
                let tab = self.tabs.all.remove(from);
                self.tabs.all.insert(to, tab);
                self.tabs.at = self.tabs.all.iter().position(|t| t.id == open).unwrap_or(0);
            }
            _ => {}
        }
        end
    }

    fn tab_face(&mut self, ctx: &Context, at: usize) -> (Words, Option<egui::TextureHandle>) {
        let (id, nav) = (self.tabs.all[at].id, self.tabs.all[at].nav);
        if nav == Nav::Files {
            let (name, icon) = self.explorer.face_of(ctx, id);
            return (Words::Name(name), icon);
        }
        (Words::ours(nav.app_name()), None)
    }

    fn tab(&mut self, ui: &mut Ui, place: Rect, at: usize, first: usize, width: f32) -> Option<Ask> {
        let p = ui::c();
        let ctx = ui.ctx().clone();
        let (id, nav, on) = (self.tabs.all[at].id, self.tabs.all[at].nav, at == self.tabs.at);
        let (name, icon) = self.tab_face(&ctx, at);
        let rect = place.shrink2(vec2(2.0, 0.0));
        let response = ui.interact(rect, Id::unique(("tab", id)), Sense::click_and_drag());
        let said = match &name {
            Words::Ours(t) => i18n::tr(t),
            Words::Name(t) => t.clone(),
        };
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, on, &said));
        let folder = self.explorer.place(id).and_then(|p| p.folder().map(str::to_owned));
        let into = folder.is_some_and(|f| self.explorer.offer(rect, &f));
        let fill = match () {
            _ if into => ui::mix(p.ground, p.accent, 0.3),
            _ if on => p.card,
            _ if response.hovered() => p.subtle,
            _ => Color32::TRANSPARENT,
        };
        ui.painter().rect(rect, 6.0, fill, if on { Stroke::new(1.0, p.card_line) } else { Stroke::NONE }, StrokeKind::Inside);
        // A thin line between two that rest.
        if !on && at != first && at != self.tabs.at + 1 && !response.hovered() {
            ui.painter().vline(place.left(), place.shrink(9.0).y_range(), Stroke::new(1.0, p.line));
        }
        let narrow = width < 90.0;
        let pointed = response.hovered() && !response.dragged();
        let (mark, cross) = if narrow {
            small_tab(rect, ctx.animate_bool_with_time(Id::unique(("tab steps aside", id)), pointed, 0.1))
        } else {
            let at = |x: f32, side: f32| Rect::from_center_size(pos2(x, rect.center().y), Vec2::splat(side));
            (at(rect.left() + 18.0, 16.0), at(rect.right() - 16.0, 22.0))
        };
        match (icon, self.player_at(nav).map(|p| p.playing())) {
            (_, Some(true)) => fluent::beat(ui, mark.shrink(1.5), true, p.accent),
            (Some(icon), _) => fluent::picture(ui, mark, &icon, 0.0, Color32::WHITE),
            _ if nav == Nav::Files => icons::paint(ui, Icon::Home, mark),
            _ => icons::paint(ui, nav.app_icon(), mark),
        }
        let mut ask = None;
        let closable = pointed || on && !narrow;
        if !narrow {
            let end = if closable { 28.0 } else { 8.0 };
            let text = Rect::from_min_max(pos2(rect.left() + 33.0, rect.center().y - 9.5), pos2(rect.right() - end, rect.bottom()));
            // Tabs stand from left to right in every language, and so do their names.
            let laid = fluent::fitted(ui, &name, 13.0, false, if on { p.ink } else { ui::mix(p.ground, p.ink, 0.82) }, text.width());
            ui::draw_as_is(ui, Rect::from_min_size(text.min, laid.0.size()), laid);
        }
        if closable {
            let close = ui.interact(cross, Id::unique(("close tab", id)), Sense::CLICK);
            close.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, i18n::tr("Close the tab")));
            if close.hovered() {
                ui.painter().rect_filled(cross, 4.0, p.ink.gamma_multiply(0.1));
            }
            ui::glyph(ui, cross.center(), '\u{E711}', 9.0, if on { p.ink } else { p.muted });
            if close.clicked() {
                ask = Some(Ask::Close(at));
            }
        }
        if response.has_focus() {
            ui::focus_ring(ui, rect);
        }
        // Chosen as the button goes down, like in a browser.
        if response.is_pointer_button_down_on() && ctx.input(|i| i.pointer.primary_pressed()) && !on || response.clicked() && !on && ask.is_none() {
            ask = Some(Ask::Show(at));
        }
        if response.middle_clicked() {
            ask = Some(Ask::Close(at));
        }
        // Dragged to another place among them.
        if response.dragged()
            && let Some(x) = ctx.pointer_latest_pos().map(|p| p.x)
        {
            ctx.set_cursor_icon(CursorIcon::Grabbing);
            if x < place.left() - 6.0 && at > 0 {
                ask = Some(Ask::Move(at, at - 1));
            } else if x > place.right() + 6.0 {
                ask = Some(Ask::Move(at, at + 1));
            }
        }
        // Files that are held over a tab for a moment open it.
        const HOLD: Duration = Duration::from_millis(700);
        if self.explorer.over().is_some_and(|o| rect.contains(o)) {
            match self.tabs.held {
                Some((held, since)) if held == id => {
                    if since.elapsed() > HOLD && !on {
                        ask = Some(Ask::Show(at));
                    }
                }
                _ => self.tabs.held = Some((id, Instant::now())),
            }
            ctx.request_repaint_after(HOLD);
        } else if self.tabs.held.is_some_and(|h| h.0 == id) {
            self.tabs.held = None;
        }
        let count = self.tabs.all.len();
        egui::Popup::context_menu(&response).show(|ui| {
            ui.set_width(230.0);
            ui.spacing_mut().item_spacing.y = 2.0;
            ui::in_theme(|| {
                let mut row = |on: bool, sign, name: &str, what: Ask| {
                    if on && fluent::item(ui, Some(sign), &Words::ours(name)) {
                        ask = Some(what);
                    }
                };
                row(true, '\u{E710}', "New tab", Ask::New);
                row(nav == Nav::Files, '\u{E8C8}', "The same folder once more", Ask::Double(at));
                row(at > 0, '\u{E72B}', "Move to the left", Ask::Move(at, at.saturating_sub(1)));
                row(at + 1 < count, '\u{E72A}', "Move to the right", Ask::Move(at, at + 1));
                row(true, '\u{E711}', "Close the tab", Ask::Close(at));
                row(count > 1, '\u{E8BB}', "Close the others", Ask::CloseOthers(at));
            });
        });
        if narrow {
            self.name_tip(&response, &name);
        }
        ask
    }

    fn name_tip(&self, response: &Response, name: &Words) {
        let name = name.clone();
        response.clone().on_hover_ui(move |ui| {
            ui::in_theme(|| match &name {
                Words::Ours(t) => {
                    ui::label(ui, t);
                }
                Words::Name(t) => {
                    ui::as_is(ui, t, 13.0, false, ui::c().ink);
                }
            });
        });
    }
}

/// Where the picture and the cross stand in a tab that has no room for its name. The picture stands
/// alone in the middle, and steps aside for the cross while the mouse is there.
fn small_tab(rect: Rect, aside: f32) -> (Rect, Rect) {
    const PICTURE: f32 = 16.0;
    const CROSS: f32 = 18.0;
    let edge = ((rect.width() - PICTURE - CROSS - 4.0) / 2.0).clamp(1.0, 8.0);
    let at = |x: f32, side: f32| Rect::from_center_size(pos2(x, rect.center().y), Vec2::splat(side));
    let left = rect.left() + edge + PICTURE / 2.0;
    (at(egui::lerp(rect.center().x..=left, aside), PICTURE), at(rect.right() - edge - CROSS / 2.0, CROSS))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_has_one_tab() {
        let mut tabs = Tabs::new(Nav::Files);
        tabs.at = tabs.add(Nav::Music);
        tabs.at = tabs.add(Nav::Overview);
        assert_eq!(tabs.place_of(Nav::Music), Some(1));
        // Every page of the check is the same app.
        assert_eq!(tabs.place_of(Nav::Test(TestId::Battery)), Some(2));
        assert_eq!(tabs.place_of(Nav::Video), None);
        let ids: Vec<u64> = tabs.every().map(|t| t.id).collect();
        assert_eq!(ids, [1, 2, 3]);
    }

    #[test]
    fn a_small_tab_has_room_for_its_cross() {
        for width in [NARROWEST, 60.0, 89.0] {
            let tab = Rect::from_min_size(pos2(300.0, 4.0), vec2(width, 33.0)).shrink2(vec2(2.0, 0.0));
            // Nobody points at it: the picture is in the middle.
            assert_eq!(small_tab(tab, 0.0).0.center(), tab.center());
            let (mark, cross) = small_tab(tab, 1.0);
            assert!(tab.contains_rect(mark) && tab.contains_rect(cross), "{width}");
            assert!(mark.right() < cross.left(), "{width}: they touch");
        }
    }

    #[test]
    fn closing_shows_a_neighbour() {
        let mut tabs = Tabs::new(Nav::Files);
        for _ in 0..3 {
            tabs.at = tabs.add(Nav::Files);
        }
        tabs.at = 1;
        assert_eq!((tabs.after_closing(1), tabs.after_closing(0), tabs.after_closing(3)), (1, 0, 1));
        tabs.at = 3;
        assert_eq!(tabs.after_closing(3), 2);
    }
}
