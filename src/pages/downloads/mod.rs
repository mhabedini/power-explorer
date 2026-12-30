//! The download manager: all downloads in one list, with those of the players, and more about the one
//! that is chosen below it.

mod add;
mod details;
mod settings;
mod sheet;
mod site;
mod tree;

use crate::downloads::{self as fetching, Kind, Order, Row, State, UNDO, View};
use crate::files::size_text;
use crate::fluent::{self, Words, line, line_far, within};
use crate::i18n::{self, tr};
use crate::media::links::{self, Link};
use crate::media::sites;
use crate::pages::player::clock;
use crate::tray::Handed;
use crate::widths::{Pane, Table};
use crate::{ui, win};
use details::Details;
use eframe::egui::{self, Align2, Color32, CursorIcon, Key, Margin, Modifiers, Rect, Response, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, Ui, Vec2, pos2, vec2};
use settings::SettingsPage;
pub use sheet::Shared;
use sheet::Sheets;
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

const SIDE: Pane = Pane::new("downloads-side", 212.0, 140.0);
/// The list keeps so much beside it.
const LEFT: f32 = 600.0;
const TABLE: Table = Table { name: "downloads", first: 170.0 };
const ROW: f32 = 54.0;
const HEAD: f32 = 32.0;
const FOOT: f32 = 34.0;
/// How long the note about a copied link stays.
const NOTE: Duration = Duration::from_secs(12);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum Filter {
    #[default]
    All,
    Running,
    Waiting,
    Finished,
    Uploading,
    Failed,
    Player,
    Of(Kind),
}

impl Filter {
    const STATES: [Filter; 7] =
        [Filter::All, Filter::Running, Filter::Waiting, Filter::Finished, Filter::Uploading, Filter::Failed, Filter::Player];

    fn name(self) -> &'static str {
        match self {
            Filter::All => "All",
            Filter::Running => "Downloading",
            Filter::Waiting => "Waiting or paused",
            Filter::Finished => "Finished",
            Filter::Uploading => "Uploading",
            Filter::Failed => "With errors",
            Filter::Player => "From the player",
            Filter::Of(kind) => kind.name(),
        }
    }

    fn glyph(self) -> char {
        match self {
            Filter::All => '\u{E8FD}',
            Filter::Running => State::Downloading.glyph(),
            Filter::Waiting => State::Waiting.glyph(),
            Filter::Finished => State::Finished.glyph(),
            Filter::Uploading => State::Uploading.glyph(),
            Filter::Failed => State::Failed.glyph(),
            Filter::Player => '\u{E8B2}',
            Filter::Of(kind) => kind.glyph(),
        }
    }

    fn lets(self, row: &Row) -> bool {
        match self {
            Filter::All => true,
            Filter::Running => row.state.runs(),
            Filter::Waiting => matches!(row.state, State::Waiting | State::Paused),
            Filter::Finished => row.done,
            Filter::Uploading => row.state == State::Uploading || row.up > 0,
            Filter::Failed => row.error.is_some() || row.right == Some(false),
            Filter::Player => row.from_player,
            Filter::Of(kind) => row.kind == kind,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Column {
    Name,
    Size,
    Progress,
    State,
    Speed,
    Left,
}

impl Column {
    fn name(self) -> &'static str {
        match self {
            Column::Name => "Name",
            Column::Size => "Size",
            Column::Progress => "Progress",
            Column::State => "State",
            Column::Speed => "Speed",
            Column::Left => "Time left",
        }
    }

    fn width(self) -> f32 {
        match self {
            Column::Name => 0.0,
            Column::Size => 84.0,
            Column::Progress => 148.0,
            Column::State => 150.0,
            Column::Speed => 116.0,
            Column::Left => 74.0,
        }
    }
}

/// What the user is asked before files are deleted.
struct Question {
    ids: Vec<String>,
    text: String,
}

#[derive(Default)]
pub struct Downloads {
    filter: Filter,
    sort: Option<(Column, bool)>,
    search: String,
    find: bool,
    chosen: BTreeSet<String>,
    last: Option<String>,
    details: Details,
    adding: Sheets,
    settings: Option<SettingsPage>,
    asked: Option<Question>,
    /// Groups whose downloads are out of sight.
    folded: BTreeSet<String>,
    /// These are to go into a group, whose name is being written.
    naming: Option<(Vec<String>, String)>,
    /// Where dragged rows would go: before the one of this number.
    drop: Option<usize>,
    /// A link that was copied elsewhere, for a note at the bottom.
    pub copied: Option<(String, Instant)>,
    /// The last link that was offered. It is not offered twice.
    offered: String,
    removed: Option<Instant>,
    /// To be played.
    play: Option<String>,
    /// To be played as soon as its download has begun, in the folder that was chosen for it.
    play_soon: Option<(String, Instant)>,
    toured: usize,
    /// Asked for in a window of its own, to be played in the first one.
    play_beside: Option<String>,
}

/// A copied text that is worth asking about: a torrent, or the address of a file to keep.
pub fn worth_a_notice(text: &str) -> Option<String> {
    if text.len() > 8000 {
        return None;
    }
    match links::read(text)? {
        Link::Torrent(link) => links::is_link(&link).then_some(link),
        Link::Web(link) if sites::is_site(&link) => Some(link),
        Link::Web(link) => {
            let name = links::file_name(&link).to_ascii_lowercase();
            let page = ["html", "htm", "php", "aspx", "asp", "jsp", "txt", "md", "csv"].iter().any(|e| name.ends_with(&format!(".{e}")));
            (!page && name.contains('.') && Kind::of(&name) != Kind::Other).then_some(link)
        }
    }
}

pub fn name_of(link: &str) -> String {
    let name = links::file_name(link);
    if name == "Torrent" { tr("Torrent") } else { name }
}

impl Downloads {
    /// Whether a copied link was not offered yet and is not in the list.
    pub fn is_news(&mut self, link: &str) -> bool {
        // A video is the same in every quality.
        let listed = || fetching::manager().view().rows.iter().any(|r| r.id == links::id_of(link) || sites::plain(&r.id) == sites::plain(link));
        let known = self.offered == link || self.adding.has(link) || listed();
        self.offered = link.to_owned();
        !known
    }

    /// Opens a window for a new download with this in it.
    pub fn offer(&mut self, ctx: &egui::Context, what: Handed) {
        self.offer_all(ctx, vec![what]);
    }

    /// The same for several that belong together.
    pub fn offer_all(&mut self, ctx: &egui::Context, all: Vec<Handed>) {
        self.copied = None;
        all.iter().for_each(|what| sites::take_given(&what.link, what.post.as_ref()));
        self.adding.open(ctx, all);
    }

    fn play_now(&mut self, link: String) {
        self.play_beside = Some(link);
    }

    /// The windows for new downloads, which stay open on every page. Gives what is to be played.
    pub fn windows(&mut self, ctx: &egui::Context) -> Option<String> {
        let manager = fetching::manager();
        if let Some(link) = self.play_beside.take() {
            return Some(link);
        }
        if let Some(link) = self.adding.show(ctx) {
            // Before the others that wait.
            manager.order(Order::Now(vec![links::id_of(&link)]));
            self.play_soon = Some((link, Instant::now()));
        }
        let (link, since) = self.play_soon.as_ref()?;
        let row = manager.row(&links::id_of(link));
        // A broadcast is not in the list.
        let ready = row.as_ref().is_none_or(|r| r.have > 0 || r.state == State::Finished) && since.elapsed() > Duration::from_millis(300);
        if row.is_some_and(|r| r.state == State::Failed) {
            self.play_soon = None;
        } else if ready || since.elapsed() > Duration::from_secs(10) {
            return self.play_soon.take().map(|p| p.0);
        } else {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        None
    }

    /// Begins a plain link without asking. False when it is a torrent, whose files are to be chosen.
    pub fn take_at_once(&mut self, what: &Handed) -> bool {
        self.take_into(what, None)
    }

    /// The same, with a folder that the user chose.
    pub fn take_into(&mut self, what: &Handed, chosen: Option<std::path::PathBuf>) -> bool {
        let Some(Link::Web(link)) = links::read(&what.link) else { return false };
        let settings = fetching::manager().settings();
        sites::take_given(&link, what.post.as_ref());
        if sites::is_site(&link) {
            // Of several things the user chooses, and the site gets nothing that is from the browser.
            if sites::is_many(&link) {
                return false;
            }
            let link = if sites::is_youtube(&link) && sites::chosen(&link).is_empty() { sites::with(&link, &sites::height_word(settings.height)) } else { link };
            let new = fetching::New { address: sites::given_address(&link), link, name: what.name.clone(), group: what.group.clone(), folder: chosen.unwrap_or_else(|| settings.folder_for(Kind::Video)), titles: settings.titles.clone(), start: true, ..Default::default() };
            fetching::manager().order(Order::Add(Box::new(new)));
            return true;
        }
        let folder = chosen.unwrap_or_else(|| settings.folder_for(Kind::of(if what.name.is_empty() { &link } else { &what.name })));
        let access = add::access_of(what);
        let new = fetching::New { link, name: what.name.clone(), group: what.group.clone(), folder, access, start: true, ..Default::default() };
        fetching::manager().order(Order::Add(Box::new(new)));
        true
    }

    /// For the picture tour, one step at a time.
    pub fn tour_step(&mut self, ctx: &egui::Context) {
        let manager = fetching::manager();
        let link = std::env::var("TOOLBOX_LINK").ok();
        self.toured += 1;
        match self.toured {
            1 => {
                if let Some(link) = link {
                    self.offer(ctx, Handed { link, ..Default::default() });
                    self.adding.first(|a| a.own_folder = true);
                }
                // Each in a window of its own.
                for link in std::env::var("TOOLBOX_MORE").iter().flat_map(|l| l.split('|')) {
                    self.offer(ctx, Handed { link: link.to_owned(), ..Default::default() });
                }
            }
            2 => {
                if let Some(add) = self.adding.take_first() {
                    add.begin(true);
                }
                if let Some(media) = std::env::var_os("TOOLBOX_MEDIA") {
                    let to = crate::places::data().join("tour.torrent");
                    manager.order(Order::MakeTorrent { from: media.into(), to, trackers: vec!["udp://tracker.example:80".into()] });
                }
            }
            3..=10 => {
                let view = manager.view();
                let torrent = self.toured > 6;
                let row = view.rows.iter().find(|r| r.torrent == torrent).or(view.rows.first());
                self.chosen = row.map(|r| r.id.clone()).into_iter().collect();
                self.details.open = true;
                self.details.tab = [0, 1, 2, 3, 1, 2, 3, 4][self.toured - 3];
            }
            11 => self.settings = Some(SettingsPage::new()),
            12 => self.settings = Some(SettingsPage::for_tour("Speed")),
            13 => self.settings = Some(SettingsPage::for_tour("Queue")),
            _ => {
                self.settings = None;
                self.ask(&view_rows(&manager.view(), &self.chosen));
            }
        }
    }

    /// Gives a film or song that is to be played.
    pub fn show(&mut self, ui: &mut Ui) -> Option<String> {
        let ctx = ui.ctx().clone();
        let manager = fetching::manager();
        let view = manager.view();
        self.chosen.retain(|id| view.rows.iter().any(|r| r.id == *id));
        if let Some(settings) = &mut self.settings {
            if settings.show(ui, &view) {
                self.settings = None;
            }
            return None;
        }
        let one = self.chosen.iter().next().filter(|_| self.chosen.len() == 1 && self.details.open).cloned();
        manager.watch(one.as_deref());

        let area = ui.available_rect_before_wrap();
        let wide = SIDE.wide(area.width(), LEFT);
        let side = ui::part(area, 0.0, wide);
        let main = ui::part(area, wide, area.width() - wide);
        within(ui, side.shrink2(vec2(10.0, 0.0)).with_min_y(area.top() + 4.0), ui::column(), |ui| self.sidebar(ui, &view));

        let main = main.with_max_x(main.right() - if i18n::farsi() { 0.0 } else { 16.0 }).with_min_x(main.left() + if i18n::farsi() { 16.0 } else { 0.0 });
        let bar = Rect::from_min_size(main.min, vec2(main.width(), 44.0));
        within(ui, bar, near_row(), |ui| self.toolbar(ui, &view));
        let foot = Rect::from_min_max(pos2(main.left(), main.bottom() - FOOT), main.max);
        self.foot(ui, foot, &view);

        let mut rest = Rect::from_min_max(pos2(main.left(), bar.bottom() + 4.0), pos2(main.right(), foot.top()));
        rest = self.notes(ui, rest, &view);
        if let Some(id) = one
            && let Some(row) = view.rows.iter().find(|r| r.id == id)
        {
            let height = self.details.height(rest.height());
            let below = Rect::from_min_max(pos2(rest.left(), rest.bottom() - height), rest.max);
            rest.max.y = below.top() - 8.0;
            self.details.show(ui, below, row, view.detail.as_ref().filter(|d| d.id == id), &mut self.play);
        }
        self.list(ui, rest, &view);
        SIDE.handle(ui, side, false, area.width(), LEFT);
        self.question(&ctx);
        self.name_group(&ctx, &view);
        if self.asked.is_none() {
            self.keys(&ctx, &view);
        }
        self.play.take()
    }

    // --- The side ---

    fn sidebar(&mut self, ui: &mut Ui, view: &View) {
        ui.spacing_mut().item_spacing.y = 2.0;
        ScrollArea::vertical().id_salt("filters").auto_shrink(false).show(ui, |ui| {
            for filter in Filter::STATES {
                self.filter_entry(ui, filter, view);
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.add_space(12.0);
                ui::text(ui, "Kind of file", 12.0, false, ui::c().muted);
            });
            for kind in Kind::ALL {
                self.filter_entry(ui, Filter::Of(kind), view);
            }
        });
    }

    fn filter_entry(&mut self, ui: &mut Ui, filter: Filter, view: &View) {
        let p = ui::c();
        let on = self.filter == filter;
        let count = view.rows.iter().filter(|r| filter.lets(r)).count();
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, tr(filter.name())));
        if on || response.hovered() {
            ui.painter().rect_filled(rect, 5.0, if on { p.chosen } else { p.subtle });
        }
        if on {
            ui.painter().rect_filled(Rect::from_center_size(ui::part(rect, 0.0, 3.0).center(), vec2(3.0, 16.0)), 1.5, p.accent);
        }
        let color = if filter == Filter::Failed && count > 0 { p.fail } else { p.ink };
        ui::glyph(ui, ui::part(rect, 12.0, 18.0).center(), filter.glyph(), 15.0, color);
        let text = ui::part(rect, 40.0, rect.width() - 40.0 - if count > 0 { 38.0 } else { 6.0 }).with_min_y(rect.top() + 8.0);
        line(ui, text, &Words::ours(filter.name()), 14.0, false, p.ink);
        if count > 0 {
            let end = ui::part(rect, rect.width() - 44.0, 34.0).with_min_y(rect.top() + 9.0);
            line_far(ui, end, &Words::Ours(count.to_string()), 12.5, false, p.muted);
        }
        if response.has_focus() {
            ui::focus_ring(ui, rect);
        }
        if response.clicked() {
            self.filter = filter;
        }
    }

    // --- The top ---

    fn toolbar(&mut self, ui: &mut Ui, view: &View) {
        let ctx = ui.ctx().clone();
        let manager = fetching::manager();
        ui.spacing_mut().item_spacing.x = 4.0;
        if ui::tip(ui::primary(ui, "Add a download"), "Add a link or a torrent (Ctrl+N)").clicked() {
            self.offer(&ctx, Handed::default());
        }
        ui.add_space(6.0);
        let rows = view_rows(view, &self.chosen);
        let ids: Vec<String> = rows.iter().map(|r| r.id.clone()).collect();
        let can_go = rows.iter().any(can_resume);
        let can_stop = rows.iter().any(can_pause);
        ui.add_enabled_ui(can_go, |ui| {
            if fluent::icon_button(ui, '\u{E768}', "Resume", false).clicked() {
                manager.order(Order::Resume(ids.clone()));
            }
        });
        ui.add_enabled_ui(can_stop, |ui| {
            if fluent::icon_button(ui, '\u{E769}', "Pause", false).clicked() {
                manager.order(Order::Pause(ids.clone()));
            }
        });
        ui.add_enabled_ui(!rows.is_empty(), |ui| {
            if fluent::icon_button(ui, '\u{E74D}', "Remove or delete", false).clicked() {
                self.remove(&rows);
            }
        });
        let running = view.rows.iter().any(can_pause);
        let paused = view.rows.iter().any(|r| r.state == State::Paused && !r.from_player);
        let all = fluent::icon_button(ui, '\u{E712}', "More", false);
        fluent::menu(&all, false, |ui| {
            if running && fluent::item(ui, Some('\u{E769}'), &Words::ours("Pause all")) {
                manager.order(Order::PauseAll);
            }
            if paused && fluent::item(ui, Some('\u{E768}'), &Words::ours("Resume all")) {
                manager.order(Order::ResumeAll);
            }
            let done: Vec<String> = view.rows.iter().filter(|r| r.state == State::Finished && !r.from_player).map(|r| r.id.clone()).collect();
            if !done.is_empty() && fluent::item(ui, Some('\u{E894}'), &Words::ours("Clear finished from the list")) {
                self.removed = Some(Instant::now());
                manager.order(Order::Remove(done));
            }
            if fluent::item(ui, Some('\u{E8A5}'), &Words::ours("Make a torrent of a file")) {
                make_torrent(false);
            }
            if fluent::item(ui, Some('\u{E8B7}'), &Words::ours("Make a torrent of a folder")) {
                make_torrent(true);
            }
        });
        self.speed_menu(ui);
        ui.with_layout(ui::from_far(), |ui| {
            if fluent::icon_button(ui, '\u{E713}', "Settings of the downloads", false).clicked() {
                self.settings = Some(SettingsPage::new());
            }
            let width = (ui.available_width() - 8.0).clamp(60.0, 230.0);
            let field = TextEdit::singleline(&mut self.search)
                .hint_text(tr("Search"))
                .align(Align2([ui::near(), egui::Align::Center]))
                .margin(Margin::symmetric(10, 7))
                .desired_width(width);
            let response = ui.add(field);
            if std::mem::take(&mut self.find) {
                response.request_focus();
            }
            if response.has_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
                self.search.clear();
            }
        });
    }

    /// Quick limits, for when something else needs the line.
    fn speed_menu(&mut self, ui: &mut Ui) {
        let manager = fetching::manager();
        let settings = manager.settings();
        let limited = settings.down > 0 || settings.slow.on && settings.slow.hold_now();
        let button = fluent::icon_button(ui, '\u{EC4A}', "Limit the speed", limited);
        fluent::menu(&button, false, |ui| {
            for limit in [0, 256, 1024, 5 * 1024, 20 * 1024] {
                let text = if limit == 0 { "No limit".to_owned() } else { format!("{} a second", size_text(limit << 10)) };
                let mark = (settings.down == limit).then_some('\u{E73E}');
                if fluent::item(ui, mark, &Words::Ours(text)) {
                    manager.order(Order::Settings(Box::new(fetching::Settings { down: limit, ..(*settings).clone() })));
                }
            }
            if fluent::item(ui, Some('\u{E713}'), &Words::ours("More about speed")) {
                self.settings = Some(SettingsPage::at("Speed"));
            }
        });
    }

    // --- Notes above the list ---

    fn notes(&mut self, ui: &mut Ui, mut rest: Rect, view: &View) -> Rect {
        let ctx = ui.ctx().clone();
        let manager = fetching::manager();
        if let Some((then, at)) = view.ending {
            let left = at.saturating_duration_since(Instant::now()).as_secs();
            let text = match then {
                fetching::Then::ShutDown => format!("Everything is here. The computer shuts down in {left} seconds."),
                _ => format!("Everything is here. The computer goes to sleep in {left} seconds."),
            };
            ctx.request_repaint_after(Duration::from_millis(250));
            if note(ui, &mut rest, '\u{E7E8}', &Words::Ours(text), &["Stay on"]) == Some(0) {
                manager.order(Order::Stay);
            }
        }
        if let Some(trouble) = &view.trouble
            && note(ui, &mut rest, '\u{E783}', &Words::ours(trouble), &["Close"]) == Some(0)
        {
            manager.order(Order::Read);
        }
        if let Some((link, since)) = self.copied.clone() {
            if since.elapsed() > NOTE {
                self.copied = None;
            } else {
                ctx.request_repaint_after(Duration::from_secs(1));
                let text = format!("Download the copied link? {}", i18n::whole(&name_of(&link)));
                match note(ui, &mut rest, '\u{E8C8}', &Words::Ours(text), &["Download", "No"]) {
                    Some(0) => self.offer(&ctx, Handed { link, ..Default::default() }),
                    Some(_) => self.copied = None,
                    None => {}
                }
            }
        }
        if view.making {
            note(ui, &mut rest, '\u{E9D5}', &Words::ours("The torrent is being made. All of the file is read once."), &[]);
        }
        if self.removed.is_some_and(|t| t.elapsed() > UNDO) || view.undo == 0 && self.removed.is_some_and(|t| t.elapsed() > Duration::from_secs(2)) {
            self.removed = None;
        }
        if self.removed.is_some() && view.undo > 0 {
            ctx.request_repaint_after(Duration::from_secs(1));
            let text = if view.undo == 1 {
                "Removed from the list. The file is still there.".to_owned()
            } else {
                format!("{} removed from the list. The files are still there.", view.undo)
            };
            if note(ui, &mut rest, '\u{E74D}', &Words::Ours(text), &["Undo"]) == Some(0) {
                self.removed = None;
                manager.order(Order::Undo);
            }
        }
        rest
    }

    // --- The list ---

    /// The numbers of the rows to show, in their order.
    fn shown(&self, view: &View) -> Vec<usize> {
        let search = self.search.trim().to_lowercase();
        let fits = |r: &Row| self.filter.lets(r) && (search.is_empty() || r.name.to_lowercase().contains(&search) || r.id.to_lowercase().contains(&search));
        let mut list: Vec<usize> = (0..view.rows.len()).filter(|&i| fits(&view.rows[i])).collect();
        let Some((column, down)) = self.sort else { return list };
        list.sort_by(|&a, &b| {
            let (a, b) = (&view.rows[a], &view.rows[b]);
            let order = match column {
                Column::Name => crate::media::library::natural(&a.name, &b.name),
                Column::Size => a.size.cmp(&b.size),
                Column::Progress => a.share.total_cmp(&b.share),
                Column::State => a.state.name().cmp(b.state.name()),
                Column::Speed => (a.down + a.up).cmp(&(b.down + b.up)),
                // Those that never end come last.
                Column::Left => a.left.unwrap_or(u64::MAX).cmp(&b.left.unwrap_or(u64::MAX)),
            };
            if down { order.reverse() } else { order }
        });
        list
    }

    fn list(&mut self, ui: &mut Ui, rect: Rect, view: &View) {
        let p = ui::c();
        let (shown, lines) = in_groups(self.shown(view), view, &self.folded);
        ui.painter().rect(rect, fluent::ROUND, p.card, Stroke::new(1.0, fluent::edge(0.0)), StrokeKind::Inside);
        if shown.is_empty() {
            return self.empty(ui, rect, view);
        }
        let columns = columns(rect.width());
        self.heading(ui, Rect::from_min_size(rect.min, vec2(rect.width(), HEAD)), &columns);
        let inside = Rect::from_min_max(rect.min + vec2(4.0, HEAD), rect.max - vec2(4.0, 4.0));
        let mut before = None;
        within(ui, inside, ui::column(), |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ScrollArea::vertical().id_salt("downloads").auto_shrink(false).show_rows(ui, ROW, lines.len(), |ui, range| {
                for at in range {
                    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click_and_drag());
                    let n = match &lines[at] {
                        Shown::Row(n) => *n,
                        Shown::Group(name, members) => {
                            self.group(ui, rect, &response, view, name, members, &columns);
                            continue;
                        }
                    };
                    self.row(ui, rect, &response, view, &shown, n, &columns);
                    // Between the rows, half of each belongs to the gap above it.
                    if let Some(at) = ui.ctx().pointer_hover_pos().filter(|_| self.drop.is_some() && rect.x_range().contains(at_x(ui))) {
                        if rect.with_max_y(rect.center().y).contains(at) {
                            before = Some((n, rect.top()));
                        } else if rect.contains(at) {
                            before = Some((n + 1, rect.bottom()));
                        }
                    }
                }
            });
        });
        // Only the order of the queue can be changed, not a sorted one.
        if self.drop.is_some() {
            if let Some((n, y)) = before {
                self.drop = Some(n);
                ui.painter().hline(inside.x_range(), y, Stroke::new(2.0, p.accent));
            }
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            if ui.input(|i| i.pointer.any_released()) {
                let to = self.drop.take().and_then(|n| shown[n.min(shown.len())..].iter().map(|&i| &view.rows[i].id).find(|id| !self.chosen.contains(*id)));
                fetching::manager().order(Order::Move(self.chosen.iter().cloned().collect(), to.cloned()));
            }
        }
    }

    fn heading(&mut self, ui: &mut Ui, rect: Rect, columns: &[(Column, f32, f32)]) {
        let p = ui::c();
        ui.painter().hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, p.line));
        for &(column, start, width) in columns {
            let cell = ui::part(rect, start, width);
            let response = ui.interact(cell, ui.scope_id().with(("sort", column.name())), Sense::click());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr(column.name())));
            if response.hovered() {
                ui.painter().rect_filled(cell.shrink2(vec2(0.0, 4.0)).expand2(vec2(6.0, 0.0)), 4.0, p.subtle);
            }
            let sorted = self.sort.filter(|s| s.0 == column);
            let on = sorted.is_some();
            let text = ui::part(cell, 0.0, (width - if on { ui::SORT_MARK } else { 0.0 }).max(0.0)).with_min_y(rect.top() + 8.0);
            let at = line(ui, text, &Words::ours(column.name()), 12.5, on, if on { p.ink } else { p.muted });
            if let Some((_, down)) = sorted {
                let x = if i18n::farsi() { at.left() - 13.0 } else { at.right() + 13.0 };
                ui::sort_mark(ui.painter(), pos2(x, at.center().y), 12.5, down);
            }
            if response.has_focus() {
                ui::focus_ring(ui, cell.shrink2(vec2(0.0, 4.0)));
            }
            if response.clicked() {
                self.sort = match self.sort {
                    Some((c, false)) if c == column => Some((column, true)),
                    Some((c, true)) if c == column => None,
                    _ => Some((column, false)),
                };
            }
            ui::tip(response, "Click to sort. The third click gives back the order of the queue.");
        }
        let others: Vec<_> = columns[1..].iter().map(|c| (c.0.name(), c.2)).collect();
        TABLE.handles(ui, rect, columns[1].1, &others);
    }

    #[allow(clippy::too_many_arguments)]
    fn row(&mut self, ui: &mut Ui, rect: Rect, response: &Response, view: &View, shown: &[usize], n: usize, columns: &[(Column, f32, f32)]) {
        let p = ui::c();
        let row = &view.rows[shown[n]];
        let on = self.chosen.contains(&row.id);
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, on, &row.name));
        let body = rect.shrink2(vec2(0.0, 1.0));
        let fill = if on { ui::mix(p.card, p.accent_soft, 0.75) } else if response.hovered() { p.card_hover } else { p.card };
        ui.painter().rect_filled(body, 5.0, fill);
        if on {
            ui.painter().rect_stroke(body, 5.0, Stroke::new(1.0, ui::mix(p.card_line, p.accent, 0.5)), StrokeKind::Inside);
        }
        for &(column, start, width) in columns {
            // The heading is 4 points wider at each side.
            let cell = ui::part(body, start - 4.0, width);
            let text = cell.with_min_y(rect.top() + 18.0);
            match column {
                Column::Name => {
                    // Those of a group stand a little further in.
                    let cell = if row.group.is_empty() { cell } else { ui::part(cell, 24.0, cell.width() - 24.0) };
                    ui::glyph(ui, ui::part(cell, 4.0, 24.0).center(), row.kind.glyph(), 18.0, p.accent);
                    let words = ui::part(cell, 40.0, cell.width() - 44.0);
                    let at = line(ui, words.with_min_y(rect.top() + 8.0), &Words::Name(i18n::whole(&row.name)), 14.0, false, p.ink);
                    let color = if row.error.is_some() || row.right == Some(false) { p.fail } else { p.muted };
                    line(ui, words.with_min_y(rect.top() + 29.0), &Words::Ours(about(row, view)), 12.5, false, color);
                    let whole = ui.interact(at, response.id.with("name"), Sense::hover());
                    if whole.hovered() {
                        whole.on_hover_ui(|ui| {
                            ui.set_max_width(460.0);
                            ui::as_is(ui, &row.name, 13.0, false, ui::c().ink);
                        });
                    }
                }
                Column::Size => {
                    if let Some(size) = row.size {
                        line(ui, text, &Words::Ours(size_text(size)), 13.0, false, p.ink);
                    }
                }
                Column::Progress => {
                    let percent = format!("{}%", (row.share * 100.0).floor());
                    line(ui, ui::part(text, 0.0, 42.0), &Words::Ours(percent), 13.0, false, p.ink);
                    let bar = ui::part(cell, 44.0, width - 60.0);
                    bar_of(ui, Rect::from_center_size(bar.center(), vec2(bar.width(), 5.0)), row.share, color_of(row.state));
                }
                Column::State => {
                    ui::glyph(ui, ui::part(cell, 0.0, 16.0).center(), row.state.glyph(), 13.0, color_of(row.state));
                    line(ui, ui::part(text, 22.0, width - 26.0), &Words::ours(row.state.name()), 13.0, false, p.ink);
                }
                Column::Speed => {
                    let speed = if row.done { row.up } else { row.down };
                    if speed > 0 {
                        line(ui, text, &Words::Ours(format!("{}/s", size_text(speed))), 13.0, false, p.ink);
                    }
                }
                Column::Left => {
                    if let Some(left) = row.left {
                        line(ui, text, &Words::Name(i18n::numerals(&clock(left as f64))), 13.0, false, p.ink);
                    }
                }
            }
        }
        if response.has_focus() {
            ui::focus_ring(ui, body.shrink(1.0));
        }
        let add = ui.input(|i| i.modifiers);
        if response.clicked() || response.secondary_clicked() && !on {
            self.choose(view, shown, n, add);
        }
        if response.double_clicked() {
            self.open(row);
        }
        if response.drag_started() && self.sort.is_none() && !row.done {
            if !self.chosen.contains(&row.id) {
                self.choose(view, shown, n, Modifiers::NONE);
            }
            self.drop = Some(n);
        }
        let mut chosen = None;
        egui::Popup::context_menu(response).show(|ui| {
            ui.set_width(280.0);
            ui.spacing_mut().item_spacing.y = 2.0;
            chosen = Some(view_rows(view, &self.chosen)).filter(|r| !r.is_empty());
            if let Some(rows) = &chosen {
                self.menu(ui, rows);
            }
        });
    }

    /// The line above the downloads of a group: how far all of them are. A click chooses them all.
    #[allow(clippy::too_many_arguments)]
    fn group(&mut self, ui: &mut Ui, rect: Rect, response: &Response, view: &View, name: &str, members: &[usize], columns: &[(Column, f32, f32)]) {
        let p = ui::c();
        let rows: Vec<&Row> = members.iter().map(|&i| &view.rows[i]).collect();
        let all = Together::of(&rows);
        let on = rows.iter().all(|r| self.chosen.contains(&r.id));
        let folded = self.folded.contains(name);
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, on, name));
        let body = rect.shrink2(vec2(0.0, 1.0));
        let ground = ui::mix(p.card, p.ink, 0.035);
        ui.painter().rect_filled(body, 5.0, if on { ui::mix(p.card, p.accent_soft, 0.75) } else if response.hovered() { ui::mix(p.card, p.ink, 0.06) } else { ground });
        let mut fold = false;
        for &(column, start, width) in columns {
            let cell = ui::part(body, start - 4.0, width);
            let text = cell.with_min_y(rect.top() + 18.0);
            match column {
                Column::Name => {
                    let spot = Rect::from_center_size(ui::part(cell, 0.0, 22.0).center(), Vec2::splat(28.0));
                    let arrow = if folded { if i18n::farsi() { '\u{E76B}' } else { '\u{E76C}' } } else { '\u{E70D}' };
                    fold = fluent::icon_at(ui, spot, response.id.with("fold"), arrow, if folded { "Show the downloads of this group" } else { "Hide the downloads of this group" }).clicked();
                    ui::glyph(ui, ui::part(cell, 24.0, 24.0).center(), '\u{F12B}', 18.0, p.accent);
                    let words = ui::part(cell, 58.0, cell.width() - 62.0);
                    line(ui, words.with_min_y(rect.top() + 8.0), &Words::Name(i18n::whole(name)), 14.0, true, p.ink);
                    line(ui, words.with_min_y(rect.top() + 29.0), &Words::Ours(format!("{} of {} are finished", all.done, rows.len())), 12.5, false, p.muted);
                }
                Column::Size if all.size > 0 => drop(line(ui, text, &Words::Ours(size_text(all.size)), 13.0, false, p.ink)),
                Column::Progress => {
                    line(ui, ui::part(text, 0.0, 42.0), &Words::Ours(format!("{}%", (all.share * 100.0).floor())), 13.0, false, p.ink);
                    let bar = ui::part(cell, 44.0, width - 60.0);
                    bar_of(ui, Rect::from_center_size(bar.center(), vec2(bar.width(), 5.0)), all.share, color_of(all.state));
                }
                Column::State => {
                    ui::glyph(ui, ui::part(cell, 0.0, 16.0).center(), all.state.glyph(), 13.0, color_of(all.state));
                    line(ui, ui::part(text, 22.0, width - 26.0), &Words::ours(all.state.name()), 13.0, false, p.ink);
                }
                Column::Speed if all.down > 0 => drop(line(ui, text, &Words::Ours(format!("{}/s", size_text(all.down))), 13.0, false, p.ink)),
                _ => {}
            }
        }
        if response.has_focus() {
            ui::focus_ring(ui, body.shrink(1.0));
        }
        if (fold || response.double_clicked()) && !self.folded.remove(name) {
            self.folded.insert(name.to_owned());
        }
        if !fold && (response.clicked() || response.secondary_clicked() && !on) {
            if !ui.input(|i| i.modifiers.command) {
                self.chosen.clear();
            }
            self.chosen.extend(rows.iter().map(|r| r.id.clone()));
            self.details.wake();
        }
        egui::Popup::context_menu(response).show(|ui| {
            ui.set_width(280.0);
            ui.spacing_mut().item_spacing.y = 2.0;
            let rows = view_rows(view, &self.chosen);
            self.menu(ui, &rows);
        });
    }

    /// Asks for the name of a group, or lets the user take one that is there.
    fn name_group(&mut self, ctx: &egui::Context, view: &View) {
        let Some((ids, name)) = &mut self.naming else { return };
        let groups: BTreeSet<&String> = view.rows.iter().map(|r| &r.group).filter(|g| !g.is_empty()).collect();
        let mut answer = None;
        let closed = fluent::dialog(ctx, "group", 420.0, |ui| {
            ui::text(ui, "Put in a group", 18.0, true, ui::c().ink);
            ui::need(ctx, name);
            let field = ui.add(TextEdit::singleline(name).hint_text(tr("Name of the group")).align(egui::Align2([ui::near(), egui::Align::Center])).margin(egui::Margin::symmetric(10, 7)).desired_width(f32::INFINITY));
            if ui.memory(|m| m.focused().is_none()) {
                field.request_focus();
            }
            if !groups.is_empty() {
                ui::small(ui, "Or one that is there already:");
                ScrollArea::vertical().id_salt("groups").max_height(150.0).show(ui, |ui| {
                    for group in &groups {
                        if fluent::item(ui, Some('\u{F12B}'), &Words::Name((*group).clone())) {
                            answer = Some((*group).clone());
                        }
                    }
                });
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let enter = ui.input(|i| i.key_pressed(Key::Enter));
                if (ui::primary(ui, "Put in this group").clicked() || enter) && !name.trim().is_empty() {
                    answer = Some(name.clone());
                }
                if ui::secondary(ui, "Cancel").clicked() {
                    answer = Some(String::new());
                }
            });
        });
        if let Some(name) = answer.as_ref().filter(|n| !n.is_empty()) {
            fetching::manager().order(Order::Group(ids.clone(), name.clone()));
        }
        if answer.is_some() || closed {
            self.naming = None;
        }
    }

    fn choose(&mut self, view: &View, shown: &[usize], n: usize, add: Modifiers) {
        let id = view.rows[shown[n]].id.clone();
        let from = self.last.as_ref().and_then(|l| shown.iter().position(|&i| view.rows[i].id == *l));
        match from {
            Some(from) if add.shift => {
                if !add.command {
                    self.chosen.clear();
                }
                self.chosen.extend(shown[from.min(n)..=from.max(n)].iter().map(|&i| view.rows[i].id.clone()));
            }
            _ if add.command => {
                if !self.chosen.remove(&id) {
                    self.chosen.insert(id.clone());
                }
                self.last = Some(id);
            }
            _ => {
                self.chosen = BTreeSet::from([id.clone()]);
                self.last = Some(id);
                self.details.wake();
            }
        }
    }

    /// What a double click does: opens what is here, and else shows more about it.
    fn open(&mut self, row: &Row) {
        match &row.file {
            Some(file) if row.done => {
                if win::shell_open(&file.to_string_lossy()).is_err() {
                    let _ = crate::explorer::reveal(&file.to_string_lossy());
                }
            }
            _ => self.details.open = true,
        }
    }

    fn menu(&mut self, ui: &mut Ui, rows: &[Row]) {
        let manager = fetching::manager();
        let ids: Vec<String> = rows.iter().map(|r| r.id.clone()).collect();
        let one = (rows.len() == 1).then(|| &rows[0]);
        let item = |ui: &mut Ui, symbol, text: &str| {
            let clicked = fluent::item(ui, Some(symbol), &Words::ours(text));
            if clicked {
                ui.close();
            }
            clicked
        };
        if let Some(row) = one {
            if row.done && item(ui, '\u{E8E5}', "Open") {
                self.open(row);
            }
            if let Some(link) = &row.plays
                && item(ui, '\u{F5B0}', if row.done { "Play here" } else { "Play while it downloads" })
            {
                self.play = Some(link.clone());
            }
            if item(ui, '\u{E838}', "Show in folder") {
                show_folder(row);
            }
        }
        if rows.iter().any(can_resume) && item(ui, '\u{E768}', "Resume") {
            manager.order(Order::Resume(ids.clone()));
        }
        if rows.iter().any(|r| r.state == State::Waiting) && item(ui, '\u{E8AB}', "Start now, before the others") {
            manager.order(Order::Now(ids.clone()));
        }
        if rows.iter().any(can_pause) && item(ui, '\u{E769}', "Pause") {
            manager.order(Order::Pause(ids.clone()));
        }
        if rows.iter().any(|r| r.state == State::Uploading) && item(ui, '\u{E71A}', "Stop uploading") {
            manager.order(Order::StopSending(ids.clone()));
        }
        if rows.iter().any(|r| r.torrent && r.state == State::Finished) && item(ui, '\u{E898}', "Upload to others") {
            manager.order(Order::Send(ids.clone()));
        }
        if let Some(row) = one {
            if row.from_player && !row.done && item(ui, '\u{E896}', "Download the rest and keep it") {
                manager.order(Order::Rest(row.id.clone(), None));
            }
            if item(ui, '\u{E8C8}', "Copy the link") {
                win::copy_text(&if row.torrent { format!("magnet:?xt=urn:btih:{}&dn={}", row.id, links::encoded(&row.name)) } else { sites::plain(&row.id).to_owned() });
            }
            if row.torrent && item(ui, '\u{E9D5}', "Check the files again") {
                manager.order(Order::Recheck(row.id.clone()));
            }
            if !row.torrent
                && item(ui, '\u{E8DE}', "Move to another folder")
                && let Some(folder) = win::pick_folder("Move to another folder")
            {
                manager.order(Order::Folder(row.id.clone(), folder.into()));
            }
            if item(ui, '\u{E946}', "More about it") {
                self.details.open = true;
            }
        }
        let group = rows.first().map(|r| r.group.clone()).filter(|g| rows.iter().all(|r| r.group == *g)).unwrap_or_default();
        if item(ui, '\u{F12B}', if group.is_empty() { "Put in a group" } else { "Another group, or another name" }) {
            self.naming = Some((ids.clone(), group));
        }
        if rows.iter().any(|r| !r.group.is_empty()) && item(ui, '\u{E8DE}', "Take out of the group") {
            manager.order(Order::Group(ids.clone(), String::new()));
        }
        if rows.iter().all(|r| r.done) && item(ui, '\u{E894}', "Remove from the list") {
            self.removed = Some(Instant::now());
            manager.order(Order::Remove(ids));
        }
        if item(ui, '\u{E74D}', "Delete from this computer") {
            self.ask(rows);
        }
    }

    /// What is complete only leaves the list. Of the rest nothing would be left that is of use, so
    /// it is deleted, once the user says yes.
    fn remove(&mut self, rows: &[Row]) {
        if rows.iter().all(|r| r.done) {
            self.removed = Some(Instant::now());
            fetching::manager().order(Order::Remove(rows.iter().map(|r| r.id.clone()).collect()));
        } else {
            self.ask(rows);
        }
    }

    fn ask(&mut self, rows: &[Row]) {
        let here = size_text(rows.iter().map(|r| r.have).sum());
        let text = match rows {
            [] => return,
            [row] => format!("Delete {} for good? This frees {here}.", row.name),
            _ => format!("Delete {} downloads with their files for good? This frees {here}.", rows.len()),
        };
        self.asked = Some(Question { ids: rows.iter().map(|r| r.id.clone()).collect(), text });
    }

    fn question(&mut self, ctx: &egui::Context) {
        let Some(question) = &self.asked else { return };
        let mut answer = None;
        let closed = fluent::dialog(ctx, "delete", 460.0, |ui| {
            ui::text(ui, &question.text, 16.0, true, ui::c().ink);
            ui::paragraph(ui, "The files are deleted from the drive and do not go to the Recycle Bin.");
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui::primary(ui, "Delete").clicked() {
                    answer = Some(true);
                }
                let keep = ui::secondary(ui, "Cancel");
                // Enter must not delete anything by accident.
                if ui.memory(|m| m.focused().is_none()) {
                    keep.request_focus();
                }
                if keep.clicked() {
                    answer = Some(false);
                }
            });
        });
        if answer == Some(true) {
            fetching::manager().order(Order::Delete(question.ids.clone()));
        }
        if answer.is_some() || closed {
            self.asked = None;
        }
    }

    fn empty(&mut self, ui: &mut Ui, rect: Rect, view: &View) {
        let p = ui::c();
        let ctx = ui.ctx().clone();
        let at = rect.center() - vec2(0.0, 40.0);
        if !view.rows.is_empty() {
            let text = if self.search.trim().is_empty() { "There is nothing of this kind." } else { "Nothing in the list has this name." };
            return ui::centered(ui, at, text, 14.0, false, p.muted);
        }
        crate::icons::paint(ui, crate::icons::Icon::AppDownloads, Rect::from_center_size(at - vec2(0.0, 40.0), Vec2::splat(64.0)));
        ui::centered(ui, at + vec2(0.0, 18.0), "Nothing is downloading yet", 18.0, true, p.ink);
        ui::centered(ui, at + vec2(0.0, 44.0), "Add a link, a magnet link or a torrent file. You can also drop it here.", 13.0, false, p.muted);
        fluent::middle(ui, "empty", at + vec2(0.0, 86.0), 34.0, |ui| {
            if ui::primary(ui, "Add a download").clicked() {
                self.offer(&ctx, Handed::default());
            }
        });
    }

    fn foot(&self, ui: &mut Ui, rect: Rect, view: &View) {
        let p = ui::c();
        within(ui, rect, near_row(), |ui| {
            ui.spacing_mut().item_spacing.x = 18.0;
            for (symbol, speed, hint) in [('\u{E896}', view.down, "Downloading"), ('\u{E898}', view.up, "Uploading")] {
                let (cell, response) = ui.allocate_exact_size(vec2(138.0, 24.0), Sense::hover());
                ui::glyph(ui, ui::part(cell, 0.0, 16.0).center(), symbol, 13.0, if speed > 0 { p.accent } else { p.muted });
                line(ui, ui::part(cell, 22.0, 116.0).with_min_y(cell.top() + 4.0), &Words::Ours(format!("{}/s", size_text(speed))), 12.5, false, p.ink);
                ui::tip(response, hint);
            }
            let running = view.running();
            ui::text(ui, &format!("{running} running"), 12.5, false, p.muted);
            if view.resting {
                ui::text(ui, "The queue rests until its hours", 12.5, false, p.warn);
            }
            ui.with_layout(ui::from_far(), |ui| {
                if let Some(free) = view.free {
                    let low = free < 2 << 30;
                    ui::text(ui, &format!("{} free on the drive", size_text(free)), 12.5, false, if low { p.fail } else { p.muted });
                }
            });
        });
    }

    fn keys(&mut self, ctx: &egui::Context, view: &View) {
        let pressed = |key, modifiers| ctx.input_mut(|i| i.consume_key(modifiers, key));
        if pressed(Key::N, Modifiers::COMMAND) {
            self.offer(ctx, Handed::default());
        }
        if pressed(Key::F, Modifiers::COMMAND) {
            self.find = true;
        }
        if ctx.egui_wants_keyboard_input() || egui::Popup::is_any_open(ctx) {
            return;
        }
        // All of it, as there may be many links.
        let pasted = ctx.input(|i| i.events.iter().find_map(|e| if let egui::Event::Paste(t) = e { Some(t.clone()) } else { None }));
        if let Some(text) = pasted
            && links::read(&text).is_some()
        {
            self.offer(ctx, Handed { link: text, ..Default::default() });
            return;
        }
        let shown = self.shown(view);
        if pressed(Key::A, Modifiers::COMMAND) {
            self.chosen = shown.iter().map(|&i| view.rows[i].id.clone()).collect();
        }
        let at = self.last.as_ref().and_then(|l| shown.iter().position(|&i| view.rows[i].id == *l));
        for (key, step) in [(Key::ArrowDown, 1), (Key::ArrowUp, -1)] {
            for modifiers in [Modifiers::SHIFT, Modifiers::NONE] {
                if !shown.is_empty() && pressed(key, modifiers) {
                    let to = at.map_or(0, |n| n.saturating_add_signed(step).min(shown.len() - 1));
                    let last = self.last.clone();
                    self.choose(view, &shown, to, modifiers);
                    if modifiers.shift && last.is_some() {
                        self.last = Some(view.rows[shown[to]].id.clone());
                    }
                }
            }
        }
        let rows = view_rows(view, &self.chosen);
        if rows.is_empty() || ctx.memory(|m| m.focused().is_some()) {
            return;
        }
        let ids = || rows.iter().map(|r| r.id.clone()).collect();
        if pressed(Key::Delete, Modifiers::NONE) {
            self.remove(&rows);
        } else if pressed(Key::Space, Modifiers::NONE) {
            let pause = rows.iter().any(can_pause);
            fetching::manager().order(if pause { Order::Pause(ids()) } else { Order::Resume(ids()) });
        } else if pressed(Key::Enter, Modifiers::NONE) {
            self.open(&rows[0]);
        }
    }
}

fn at_x(ui: &Ui) -> f32 {
    ui.ctx().pointer_hover_pos().map_or(f32::NAN, |p| p.x)
}

/// A line of the list.
#[derive(Debug, PartialEq)]
enum Shown {
    /// By its number among all that are shown.
    Row(usize),
    /// Its name, and the rows that belong to it.
    Group(String, Vec<usize>),
}

/// Brings those of a group together, where its first one stands. Gives all rows in their new order, and the lines.
fn in_groups(shown: Vec<usize>, view: &View, folded: &BTreeSet<String>) -> (Vec<usize>, Vec<Shown>) {
    let (mut order, mut lines, mut seen) = (Vec::new(), Vec::new(), BTreeSet::new());
    for &i in &shown {
        let group = &view.rows[i].group;
        if group.is_empty() {
            lines.push(Shown::Row(order.len()));
            order.push(i);
        } else if seen.insert(group) {
            let members: Vec<usize> = shown.iter().copied().filter(|&m| view.rows[m].group == *group).collect();
            lines.push(Shown::Group(group.clone(), members.clone()));
            if !folded.contains(group) {
                lines.extend((order.len()..order.len() + members.len()).map(Shown::Row));
            }
            order.extend(members);
        }
    }
    (order, lines)
}

/// How the downloads of a group are doing, taken as one.
#[derive(Debug, PartialEq)]
struct Together {
    done: usize,
    size: u64,
    share: f32,
    down: u64,
    state: State,
}

impl Together {
    fn of(rows: &[&Row]) -> Self {
        let done = rows.iter().filter(|r| r.done).count();
        let size = rows.iter().filter_map(|r| r.size).sum();
        // By their size, when that is known of all.
        let known = rows.iter().all(|r| r.size.is_some_and(|s| s > 0));
        let weight = |r: &Row| if known { r.size.unwrap_or(1) as f64 } else { 1.0 };
        let share = rows.iter().map(|r| r.share as f64 * weight(r)).sum::<f64>() / rows.iter().map(|r| weight(r)).sum::<f64>().max(1.0);
        let any = |f: &dyn Fn(&Row) -> bool| rows.iter().any(|r| f(r));
        let state = match () {
            _ if any(&|r| r.state.runs()) => State::Downloading,
            _ if any(&|r| r.state == State::Failed) => State::Failed,
            _ if done == rows.len() => State::Finished,
            _ if any(&|r| r.state == State::Waiting) => State::Waiting,
            _ => State::Paused,
        };
        Self { done, size, share: if done == rows.len() { 1.0 } else { (share as f32).min(0.9999) }, down: rows.iter().map(|r| r.down).sum(), state }
    }
}

fn view_rows(view: &View, chosen: &BTreeSet<String>) -> Vec<Row> {
    view.rows.iter().filter(|r| chosen.contains(&r.id)).cloned().collect()
}

fn can_resume(row: &Row) -> bool {
    matches!(row.state, State::Paused | State::Failed)
}

fn can_pause(row: &Row) -> bool {
    row.state.runs() || matches!(row.state, State::Waiting | State::Uploading)
}

fn show_folder(row: &Row) {
    let _ = match &row.file {
        Some(file) if file.is_file() => crate::explorer::reveal(&file.to_string_lossy()),
        _ => crate::explorer::reveal(&row.folder.to_string_lossy()),
    };
}

fn make_torrent(folder: bool) {
    let title = if folder { "Make a torrent of a folder" } else { "Make a torrent of a file" };
    let from = if folder { win::pick_folder(title) } else { win::open_files(title, &[], false).pop() };
    let Some(from) = from else { return };
    let name = std::path::Path::new(&from).file_name().unwrap_or_default().to_string_lossy().into_owned();
    let filter = [("Torrents", "*.torrent".to_owned())];
    if let Some(to) = win::save_file("Save the torrent file", &format!("{name}.torrent"), &filter, "torrent") {
        fetching::manager().order(Order::MakeTorrent { from: from.into(), to: to.into(), trackers: Vec::new() });
    }
}

/// A row that begins at the reading side.
pub fn near_row() -> egui::Layout {
    if i18n::farsi() { egui::Layout::right_to_left(egui::Align::Center) } else { egui::Layout::left_to_right(egui::Align::Center) }
}

fn color_of(state: State) -> Color32 {
    let p = ui::c();
    match state {
        State::Finished => p.pass,
        State::Failed => p.fail,
        State::Paused | State::Waiting => p.muted,
        _ => p.accent,
    }
}

/// How much of a file is here.
pub fn bar_of(ui: &Ui, rect: Rect, share: f32, color: Color32) {
    let round = rect.height() / 2.0;
    ui.painter().rect_filled(rect, round, ui::c().ink.gamma_multiply(0.13));
    if share > 0.0 {
        ui.painter().rect_filled(ui::filled(rect, (rect.width() * share).max(rect.height())), round, color);
    }
}

/// The columns that have room, with where each begins and how wide it is.
fn columns(width: f32) -> Vec<(Column, f32, f32)> {
    let mut list = vec![Column::Size, Column::Progress, Column::State, Column::Speed, Column::Left];
    let all = |list: &[Column]| list.iter().map(|c| c.width()).sum::<f32>();
    // The name comes first. What does not fit beside it stands below it anyway.
    for (least, name) in [(Column::Size, 250.0), (Column::Left, 250.0), (Column::Speed, 180.0)] {
        if width - all(&list) < name {
            list.retain(|c| *c != least);
        }
    }
    let wide = TABLE.wide(&list.iter().map(|c| (c.name(), c.width())).collect::<Vec<_>>(), width - 16.0);
    let name = width - wide.iter().sum::<f32>() - 16.0;
    let mut columns = vec![(Column::Name, 12.0, name - 12.0)];
    let mut start = name + 4.0;
    for (column, wide) in list.into_iter().zip(wide) {
        columns.push((column, start, wide));
        start += wide;
    }
    columns
}

/// The second line of a row.
fn about(row: &Row, view: &View) -> String {
    let have = size_text(row.have);
    let text = match () {
        _ if row.right == Some(false) => "The checksum is wrong. The file is not what it should be.".into(),
        _ if row.error.is_some() => return row.error.clone().unwrap_or_default(),
        _ if row.state == State::Uploading => format!("{} sent to others", size_text(row.sent)),
        _ if row.done && row.right == Some(true) => "The checksum is right".into(),
        _ if row.done => String::new(),
        _ if row.state == State::Waiting && view.resting => "Waits for the hours of the queue".into(),
        _ if row.state == State::Waiting => "Waits for its turn".into(),
        _ if row.torrent && row.people > 0 => format!("{have} here, from {} people", row.people),
        _ if row.have > 0 && row.size.is_some() => format!("{have} of {}", size_text(row.size.unwrap_or(0))),
        _ if row.have > 0 => format!("{have} here"),
        _ => String::new(),
    };
    match (row.from_player, text.is_empty()) {
        (true, true) => "From the player".into(),
        (true, false) => format!("{}. {}", tr("From the player"), tr(&text)),
        (_, true) => if row.torrent { "Torrent".into() } else { host_of(&row.id) },
        _ => text,
    }
}

fn host_of(link: &str) -> String {
    link.split("//").nth(1).and_then(|r| r.split(['/', '?', '#']).next()).unwrap_or("").to_owned()
}

/// A line above the list with buttons at its end. Gives the number of the one that was pressed.
pub(crate) fn note(ui: &mut Ui, rest: &mut Rect, symbol: char, text: &Words, buttons: &[&str]) -> Option<usize> {
    let p = ui::c();
    let rect = Rect::from_min_size(rest.min, vec2(rest.width(), 44.0));
    rest.min.y = rect.bottom() + 6.0;
    ui.painter().rect(rect, 6.0, p.accent_soft, Stroke::new(1.0, ui::mix(p.card_line, p.accent, 0.4)), StrokeKind::Inside);
    ui::glyph(ui, ui::part(rect, 12.0, 20.0).center(), symbol, 15.0, p.accent);
    let mut pressed = None;
    let mut room = rect.width() - 48.0;
    within(ui, rect.shrink2(vec2(8.0, 0.0)), ui::from_far(), |ui| {
        for (i, button) in buttons.iter().enumerate().rev() {
            if ui::secondary(ui, button).clicked() {
                pressed = Some(i);
            }
        }
        room -= ui.min_rect().width();
    });
    line(ui, ui::part(rect, 42.0, room.max(40.0)).with_min_y(rect.top() + 12.0), text, 13.5, false, p.ink);
    pressed
}

#[cfg(test)]
mod tests {
    #[test]
    fn groups_stand_together() {
        let row = |id: &str, group: &str, share: f32, size: u64| Row { id: id.into(), group: group.into(), share, size: Some(size), done: share == 1.0, state: if share == 1.0 { State::Finished } else { State::Paused }, ..Default::default() };
        let view = View { rows: vec![row("a", "", 0.0, 1), row("b", "Trip", 1.0, 100), row("c", "", 0.0, 1), row("d", "Trip", 0.0, 300), row("e", "Songs", 1.0, 5)], ..Default::default() };
        let (order, lines) = in_groups(vec![0, 1, 2, 3, 4], &view, &BTreeSet::from(["Songs".to_owned()]));
        assert_eq!(order, [0, 1, 3, 2, 4]);
        assert_eq!(lines, [Shown::Row(0), Shown::Group("Trip".into(), vec![1, 3]), Shown::Row(1), Shown::Row(2), Shown::Row(3), Shown::Group("Songs".into(), vec![4])]);
        let trip = Together::of(&[&view.rows[1], &view.rows[3]]);
        assert_eq!((trip.done, trip.size, trip.share, trip.state), (1, 400, 0.25, State::Paused));
        assert_eq!(Together::of(&[&view.rows[4]]).state, State::Finished);
        // A search that finds only one of them shows the group with that one.
        assert_eq!(in_groups(vec![3], &view, &BTreeSet::new()).1, [Shown::Group("Trip".into(), vec![3]), Shown::Row(0)]);
    }

    use super::*;

    #[test]
    fn only_files_are_worth_a_notice() {
        for yes in ["https://a.example/setup.exe", "https://a.example/x/film.mkv?key=1", "magnet:?xt=urn:btih:0123456789abcdef0123456789ABCDEF01234567"] {
            assert_eq!(worth_a_notice(yes).as_deref(), Some(yes));
        }
        for no in ["https://a.example", "https://a.example/page.html", "https://a.example/photo.jpg", "https://a.example/a/b", "C:\\x.torrent", "words"] {
            assert_eq!(worth_a_notice(no), None, "{no}");
        }
    }

    #[test]
    fn columns_fit() {
        for width in [560.0, 700.0, 900.0, 1400.0] {
            let list = columns(width);
            let (_, start, last) = *list.last().unwrap();
            assert!(start + last <= width && list[0].2 > 150.0, "{width}: {list:?}");
            assert!(list.iter().any(|c| c.0 == Column::State));
        }
    }
}
