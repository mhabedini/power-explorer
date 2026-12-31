//! The window: sidebar, home page, report, settings, and the frame around each check.

use crate::guide::{self, Prepare};
use crate::i18n;
use crate::icons::{self, Icon};
use crate::model::{Outcome, Purpose, Results, Status, TestId, Verdict};
use crate::files::{self, Volume};
use crate::job::Later;
use crate::media::{library, links};
use crate::pages::explorer::playing::Shared;
use crate::pages::player::{Kind, LinkBox, Player};
use crate::pages::{self, Command, Cx, Nav, Page, Way, downloads, files::Files};
use crate::prefs::{Language, Prefs, Theme};
use crate::probe::{self, Probe, specs::Specs};
use crate::tour::Tour;
use crate::ui::{self, Mark};
use crate::archives::queue::{State as ArchiveState, desk};
use crate::downloads::{self as fetching, Order};
use crate::tray::{self, Ask};
use crate::widths::Pane;
use crate::fluent::{self, Words};
use crate::{frame, report, service, win};
use eframe::egui::{
    self, Frame, Margin, Rect, ScrollArea, Sense, Ui, UiBuilder, Vec2, ViewportCommand, pos2, vec2,
};
use eframe::egui_wgpu::RenderState;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

mod home;
mod tabs;

pub struct App {
    results: Results,
    probes: BTreeMap<TestId, Probe>,
    incoming: Receiver<Probe>,
    pages: BTreeMap<TestId, Box<dyn Page>>,
    /// What the computer is checked for, once the user said it.
    purpose: Option<Purpose>,
    /// The guided check begins as soon as that is known.
    guide_waits: bool,
    /// The apps beside the PC check.
    space: Files,
    music: Player,
    video: Player,
    downloads: downloads::Shared,
    archives: pages::archives::Archives,
    viewer: pages::viewer::Viewer,
    /// Questions and ends of the work on archives that the user was told of.
    told_archives: HashSet<(u64, bool)>,
    /// The icon near the clock stays until then, for a notice.
    icon_until: Option<Instant>,
    /// The drives and how full they are, for the launcher.
    drives: Later<Vec<Volume>>,
    /// How the background service is, for the settings.
    service: Later<Option<service::State>>,
    search: pages::search::Page,
    /// Which of the made-up states of the search the picture tour shows.
    search_state: usize,
    update: pages::update::Page,
    cards: pages::cards::Page,
    contact: pages::contact::Page,
    island: pages::island::Page,
    wallpaper: pages::wallpaper::Page,
    island_state: usize,
    /// The media keys, and the player they are for.
    keys: crate::media::keys::Keys,
    keys_for: Nav,
    /// The computer is kept from sleeping, and its screen from going dark.
    awake: (bool, bool),
    /// The page that is open, the same as that of the tab.
    nav: Nav,
    tabs: tabs::Tabs,
    explorer: pages::explorer::Explorer,
    file_settings: pages::explorer::settings::Section,
    /// The guided check is on, and this is the step it is at.
    guide: Option<Nav>,
    prepare: Prepare,
    /// Checks of the current run that wait their turn, and how many the run began with.
    queue: VecDeque<TestId>,
    run_length: usize,
    admin: bool,
    fullscreen: bool,
    /// The window stays above the others.
    pinned: bool,
    saved: Option<Result<PathBuf, String>>,
    message: Option<String>,
    /// The field for a link in the launcher.
    link: LinkBox,
    prefs: Prefs,
    dark: bool,
    /// When the theme of Windows was last looked up.
    looked: Instant,
    tour: Option<Tour>,
}

/// What is handed over when restarting as administrator.
#[derive(Serialize, Deserialize)]
struct Session {
    results: Results,
    prefs: Prefs,
    guided: bool,
    #[serde(default)]
    purpose: Option<Purpose>,
}

fn session_file() -> PathBuf {
    std::env::temp_dir().join("windows-toolbox-session.json")
}

impl App {
    /// `gpu` shows the pictures of videos. `open` are files to play at once, from the command line.
    pub fn new(ctx: &egui::Context, resume: bool, tour: Option<Tour>, gpu: Option<RenderState>, open: Vec<String>) -> Self {
        let mut prefs = tour.as_ref().map_or_else(Prefs::load, |t| t.prefs);
        let (mut results, mut guide, mut purpose) = (Results::default(), None, None);
        if resume {
            let file = session_file();
            let session = std::fs::read_to_string(&file)
                .ok()
                .and_then(|text| serde_json::from_str::<Session>(&text).ok());
            if let Some(s) = session {
                results = s.results;
                prefs = s.prefs;
                guide = s.guided.then_some(Nav::Prepare);
                purpose = s.purpose;
            }
            let _ = std::fs::remove_file(file);
        }
        if let Some(gpu) = &gpu {
            crate::pages::viewer::shape::with(gpu);
        }
        let wake = ctx.clone();
        let music = Player::new(Kind::Music, gpu.clone(), tour.as_ref().map(|t| t.media_file("music")));
        let video = Player::new(Kind::Video, gpu.clone(), tour.as_ref().map(|t| t.media_file("video")));
        // Files given to open go to their player. Otherwise a player opens again if it was the page
        // left open, but not over a run of checks. Else the launcher.
        let start = match () {
            _ if guide.is_some() || tour.is_some() => None,
            _ if !open.is_empty() => Some(player_for(&open)),
            _ if tray::is_guest() => None,
            _ if video.was_open() => Some(Nav::Video),
            _ if music.was_open() => Some(Nav::Music),
            _ => None,
        };
        let mut app = Self {
            results,
            probes: BTreeMap::new(),
            incoming: probe::start(move || wake.request_repaint()),
            pages: pages::all(),
            purpose,
            guide_waits: false,
            space: Files::default(),
            music,
            video,
            downloads: downloads::Shared::default(),
            archives: Default::default(),
            viewer: Default::default(),
            told_archives: HashSet::new(),
            icon_until: None,
            drives: Later::default(),
            service: Later::default(),
            search: pages::search::Page::default(),
            search_state: 0,
            update: Default::default(),
            cards: Default::default(),
            contact: Default::default(),
            island: pages::island::Page::default(),
            wallpaper: Default::default(),
            island_state: 0,
            keys: Default::default(),
            keys_for: Nav::Music,
            awake: (false, false),
            nav: Nav::Files,
            tabs: tabs::Tabs::new(Nav::Files),
            explorer: Default::default(),
            file_settings: Default::default(),
            guide,
            prepare: Prepare::default(),
            queue: VecDeque::new(),
            run_length: 0,
            admin: win::is_admin(),
            fullscreen: false,
            pinned: false,
            saved: None,
            message: None,
            link: LinkBox::default(),
            prefs,
            dark: false,
            looked: Instant::now(),
            tour,
        };
        app.dress(ctx);
        app.explorer.playing.share(Shared { gpu, places: [app.music.places(), app.video.places()] });
        app.drives.look(ctx, files::volumes);
        app.first_tabs(ctx);
        if let Some(nav) = guide.or(start) {
            app.go(ctx, nav);
            if !open.is_empty()
                && let Some(player) = app.player_at(nav)
            {
                player.open_paths(ctx, &open);
            }
        }
        app
    }

    /// Home, or the folders of the last time.
    fn first_tabs(&mut self, ctx: &egui::Context) {
        use crate::explorer::{place::Place, settings};
        let id = self.tabs.id();
        let had = settings::get();
        let mut last = had.tabs.into_iter().filter(|_| had.again && self.tour.is_none() && !tray::is_guest());
        self.explorer.open(ctx, id, last.next().unwrap_or(Place::Home));
        for place in last.collect::<Vec<_>>() {
            self.folder_tab(ctx, place, false);
        }
    }

    /// Puts language and theme into effect.
    fn dress(&mut self, ctx: &egui::Context) {
        i18n::set(self.prefs.language);
        self.dark = self.wants_dark();
        ui::install(ctx, self.dark);
    }

    fn wants_dark(&self) -> bool {
        self.prefs.theme.is_dark()
    }

    fn specs(&self) -> Option<&Specs> {
        match self.probes.get(&TestId::Specs) {
            Some(Probe::Specs(s)) => Some(s),
            _ => None,
        }
    }

    fn busy(&self) -> Option<TestId> {
        self.pages.iter().find(|(_, p)| p.running()).map(|(id, _)| *id)
    }

    /// What the automatic checks still have to do, in order. One at a time, because the load tests
    /// would spoil each other. The sound test settles both the speakers and the microphone.
    fn to_run(&self) -> Vec<TestId> {
        let undone = |id| self.results.status(id).is_none() && !self.results.open.contains_key(&id);
        let mut ids: Vec<_> =
            TestId::BY_ITSELF.into_iter().chain(TestId::UNDER_LOAD).filter(|id| undone(*id)).collect();
        if ids.contains(&TestId::Microphone) && !ids.contains(&TestId::Speakers) {
            ids.insert(0, TestId::Speakers);
        }
        ids.retain(|id| *id != TestId::Microphone);
        ids
    }

    fn check_everything(&mut self) {
        self.queue = self.to_run().into();
        self.run_length = self.queue.len();
    }

    fn stop_run(&mut self) {
        self.queue.clear();
        for page in self.pages.values_mut().filter(|p| p.running()) {
            page.stop();
        }
    }

    /// Everything that is running or waiting, including the microphone, which has no turn of its own.
    fn pending(&self) -> Vec<TestId> {
        let mut ids: Vec<_> = self.busy().into_iter().chain(self.queue.iter().copied()).collect();
        if ids.contains(&TestId::Speakers) && self.results.status(TestId::Microphone).is_none() {
            ids.push(TestId::Microphone);
        }
        ids
    }

    fn open(&mut self, ctx: &egui::Context, nav: Nav) {
        if let Nav::Test(id) = self.nav {
            self.pages.get_mut(&id).unwrap().leave();
        }
        if let Nav::Test(id) = nav {
            self.pages.get_mut(&id).unwrap().enter(ctx);
        }
        // A video waits while its player is not in view. Music goes on.
        // Nor does the film of a room, which the others see too.
        if self.nav == Nav::Video && nav != Nav::Video && !self.video.in_room() {
            self.video.pause();
        }
        if nav != Nav::Files {
            self.explorer.leave();
        }
        // The preview of a folder begins where the player was.
        if nav != self.nav && let Some(player) = self.player_at(self.nav).filter(|p| p.is_open()) {
            player.save();
        }
        if nav == Nav::Space {
            self.space.enter();
        }
        if nav == Nav::Home {
            self.drives.look(ctx, files::volumes);
        }
        if matches!(nav, Nav::Home | Nav::Search) {
            self.search.enter();
        }
        if matches!(nav, Nav::Home | Nav::Island) {
            self.island.enter();
        }
        if matches!(nav, Nav::Home | Nav::Wallpaper) {
            self.wallpaper.enter();
        }
        if nav != Nav::Wallpaper {
            self.wallpaper.leave();
        }
        if nav != Nav::Viewer {
            self.viewer.leave();
        }
        if nav == Nav::Settings {
            self.service.look(ctx, || Some(service::state()));
        }
        if let Some(player) = self.player_at(nav) {
            player.enter(ctx);
        }
        if self.tour.is_none() {
            self.music.set_open(nav == Nav::Music);
            self.video.set_open(nav == Nav::Video);
        }
        if self.guide.is_some() && pages::steps().contains(&nav) {
            self.guide = Some(nav);
        }
        self.saved = None;
        self.nav = nav;
        self.tabs.now().nav = nav;
    }

    /// Video and music dropped on the window go to the player that is open, or else to the one
    /// they belong to.
    fn take_drops(&mut self, ctx: &egui::Context) {
        let dropped: Vec<String> = ctx.input(|i| {
            i.raw.dropped_files.iter().map(|f| f.path().to_string_lossy().into_owned()).filter(|p| !p.is_empty()).collect()
        });
        if dropped.is_empty() {
            return;
        }
        if self.nav == Nav::Downloads && dropped.iter().all(|p| links::is_torrent_file(p)) {
            let all = dropped.into_iter().map(|link| tray::Handed { link, ..Default::default() }).collect();
            return self.downloads.lock().offer_all(ctx, all);
        }
        let all = || dropped.iter().map(std::path::PathBuf::from).collect();
        if self.nav == Nav::Archives {
            return self.archives.take(ctx, all());
        }
        if !matches!(self.nav, Nav::Music | Nav::Video | Nav::Viewer) && dropped.iter().all(|p| pages::archives::is_archive(p) && std::path::Path::new(p).is_file()) && !dropped.iter().all(|p| crate::viewer::is_for_viewer(p)) {
            self.go(ctx, Nav::Archives);
            return self.archives.take(ctx, all());
        }
        let is_shown = |p: &String| crate::viewer::is_for_viewer(p) && std::path::Path::new(p).is_file();
        if self.nav == Nav::Viewer || !matches!(self.nav, Nav::Music | Nav::Video) && dropped.iter().all(is_shown) {
            self.go(ctx, Nav::Viewer);
            return self.viewer.take(ctx, all());
        }
        let nav = if matches!(self.nav, Nav::Music | Nav::Video) { self.nav } else { player_for(&dropped) };
        self.go(ctx, nav);
        if let Some(player) = self.player_at(nav) {
            player.open_paths(ctx, &dropped);
        }
    }

    /// Plays a link in the player that is given.
    fn play_link(&mut self, ctx: &egui::Context, nav: Nav, link: &str) {
        self.go(ctx, nav);
        if let Some(player) = self.player_at(nav) {
            player.open_link(ctx, link);
        }
    }

    fn player_at(&mut self, nav: Nav) -> Option<&mut Player> {
        match nav {
            Nav::Music => Some(&mut self.music),
            Nav::Video => Some(&mut self.video),
            _ => None,
        }
    }

    /// A file search is reading a drive.
    fn searching(&self) -> bool {
        self.space.running()
    }

    /// Where a tile of the launcher leads.
    fn app_start(&self, nav: Nav) -> Nav {
        match nav {
            Nav::Overview => self.guide.unwrap_or(Nav::Overview),
            nav => nav,
        }
    }

    fn start_guide(&mut self, ctx: &egui::Context) {
        // The overview asks for it.
        if self.purpose.is_none() {
            self.guide_waits = true;
            return self.go(ctx, Nav::Overview);
        }
        let step = self.guide.unwrap_or(Nav::Prepare);
        self.guide = Some(step);
        self.go(ctx, step);
    }

    /// The steps before and after this page, if the guide is on and leads through it.
    fn way(&self) -> Option<Way> {
        self.guide?;
        let steps = pages::steps();
        let at = steps.iter().position(|s| *s == self.nav)?;
        Some(Way { back: at.checked_sub(1).map(|i| steps[i]), next: steps.get(at + 1).copied() })
    }

    fn restart_as_admin(&mut self, ctx: &egui::Context) {
        fetching::manager().note_all();
        let session =
            Session { results: self.results.clone(), prefs: self.prefs, guided: self.guide.is_some(), purpose: self.purpose };
        let saved = serde_json::to_string(&session)
            .map_err(|e| e.to_string())
            .and_then(|text| std::fs::write(session_file(), text).map_err(|e| e.to_string()));
        match saved.and_then(|()| win::relaunch_as_admin(if tray::is_guest() { "--resume beside" } else { "--resume" })) {
            Ok(()) => {
                tray::quit();
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            Err(_) => {
                let _ = std::fs::remove_file(session_file());
                self.message = Some("Power Explorer was not restarted, because Windows did not give permission.".into());
            }
        }
    }

    fn obey(&mut self, ctx: &egui::Context, command: Command) {
        match command {
            Command::Go(nav) => self.go(ctx, nav),
            Command::StartGuide => self.start_guide(ctx),
            Command::Check(purpose) => {
                self.purpose = Some(purpose);
                self.saved = None;
                if std::mem::take(&mut self.guide_waits) {
                    self.start_guide(ctx);
                }
            }
            Command::LeaveGuide => {
                self.guide = None;
                // These two pages only exist inside the guide.
                if matches!(self.nav, Nav::Prepare | Nav::Automatic) {
                    self.go(ctx, Nav::Overview);
                }
                for tab in self.tabs.every() {
                    tab.past.retain(|n| !matches!(n, Nav::Prepare | Nav::Automatic));
                    tab.ahead.retain(|n| !matches!(n, Nav::Prepare | Nav::Automatic));
                }
            }
            Command::CheckEverything => self.check_everything(),
            Command::StopRun => self.stop_run(),
            Command::RestartAsAdmin => self.restart_as_admin(ctx),
            Command::SetPrefs(prefs) => {
                self.prefs = prefs;
                self.dress(ctx);
                prefs.save();
                std::thread::spawn(|| {
                    crate::island::reload();
                    crate::archives::shell::renew();
                });
            }
        }
    }

    /// Background work that goes on whichever page is open.
    fn advance(&mut self, commands: &mut Vec<Command>) {
        while let Ok(p) = self.incoming.try_recv() {
            let id = p.id();
            // A resumed battery result may hold a drain test, which must not be lost.
            let keep = id == TestId::Battery
                && self.results.outcomes.get(&id).is_some_and(|o| o.details.iter().any(|(k, _)| k == "Drain test"));
            if !keep {
                self.results.set(id, p.outcome());
            }
            self.probes.insert(id, p);
        }
        let (busy, pending, guide) = (self.busy(), self.pending(), self.way());
        let mut cx = Cx {
            results: &mut self.results,
            probes: &self.probes,
            admin: self.admin,
            busy,
            pending: &pending,
            guide,
            commands,
        };
        for page in self.pages.values_mut() {
            page.tick(&mut cx);
        }
        self.space.tick();
        // A file search would spoil the drive speed test, and the load tests would slow it down.
        if self.busy().is_none()
            && !self.searching()
            && let Some(id) = self.queue.pop_front()
        {
            self.pages.get_mut(&id).unwrap().start();
        }
    }
}

impl eframe::App for App {
    /// The window library is built without the clipboard of Windows, so this is done here.
    fn raw_input_hook(&mut self, _ctx: &egui::Context, input: &mut egui::RawInput) {
        let first = input.viewport_id == egui::ViewportId::ROOT;
        // While Windows moves files that were dragged out, it keeps the mouse to itself.
        if first && std::mem::take(&mut self.archives.let_go) {
            let pos = _ctx.pointer_latest_pos().unwrap_or_default();
            input.events.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() });
            input.events.push(egui::Event::PointerGone);
        }
        if first {
            crate::explorer::drag::feed(input, _ctx.pointer_latest_pos());
            input.events.extend(self.tour.as_ref().and_then(|t| t.pointer).map(egui::Event::PointerMoved));
        }
        // Of the other windows only the one that is typed in.
        if !first && !input.focused || !frame::wants_paste(first) {
            return;
        }
        // Files, when no field is open that takes text.
        self.explorer.pasted = first && self.nav == Nav::Files;
        // The picture tour leaves alone what the user has copied.
        let copied = if self.tour.is_some() { std::env::var("TOOLBOX_LINK").ok() } else { win::copied_text() };
        if let Some(text) = copied.filter(|t| !t.is_empty()) {
            input.events.push(egui::Event::Paste(text.replace("\r\n", "\n")));
        }
    }

    fn output_hook(&mut self, _ctx: &egui::Context, output: &mut egui::FullOutput) {
        output.platform_output.commands.retain(|c| match c {
            egui::OutputCommand::CopyText(text) => {
                win::copy_text(text);
                false
            }
            _ => true,
        });
    }

    /// Runs before each picture, and alone while the window is closed or minimized.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        for what in tray::asked() {
            self.answer(ctx, what);
        }
        self.mind_closing(ctx);
        self.music.tick(ctx);
        self.video.tick(ctx);
        // One sound at a time: the player in view wins.
        if self.music.playing() && self.video.playing() {
            if self.nav == Nav::Music && !self.video.in_room() { self.video.pause() } else { self.music.pause() }
        }
        // The preview goes before both when it begins, and is silent when one of them does.
        let room = self.video.in_room();
        if self.explorer.playing.has_begun() {
            self.music.pause();
            if !room {
                self.video.pause();
            }
        } else if self.explorer.playing.plays() && (self.music.playing() || self.video.playing() && !room) {
            self.explorer.playing.pause();
        }
        self.tell_keys();
        let view = fetching::manager().view();
        // Sleep would spoil a check, a search or a download, and a dark screen a film. Otherwise
        // Windows decides.
        let film = self.video.playing() || self.explorer.playing.plays_film();
        let works = film || self.music.playing() || self.explorer.playing.plays() || self.searching() || view.is_coming() || desk().is_busy();
        let awake = (works, film || self.guide.is_some() || !self.pending().is_empty());
        if awake != self.awake {
            self.awake = awake;
            win::keep_awake(awake.0, awake.1);
        }
        tray::set_open(self.video.is_open(), self.music.is_open());
        self.mind_archives(ctx);
        self.mind_updates();
        if self.tour.is_none() && !tray::is_guest() {
            let told = self.icon_until.is_some_and(|t| t > Instant::now());
            let on = tray::is_hidden() || view.is_busy() || desk().is_busy() || told || fetching::starts_with_windows();
            let paused = view.running() == 0 && view.rows.iter().any(|r| r.state == fetching::State::Paused && !r.from_player);
            // The work on archives is told while nothing is downloaded.
            let rows = if view.running() == 0 { desk().rows() } else { Vec::new() };
            let tip = rows.iter().find(|r| !r.state.is_over()).map(|r| format!("{}\n{}  {}%", r.name, i18n::tr(r.what.name()), (r.share() * 100.0).floor()));
            tray::set_icon(on && !tray::is_quitting(), &tip.unwrap_or_else(|| fetching::tip(&view)), paused);
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let mut commands = Vec::new();
        self.advance(&mut commands);
        if self.busy().is_some() || self.searching() {
            ctx.request_repaint_after(Duration::from_millis(300));
        }
        if self.looked.elapsed() > Duration::from_secs(1) {
            self.looked = Instant::now();
            if self.wants_dark() != self.dark {
                self.dress(&ctx);
            }
        }


        self.explorer.begin();
        self.take_drops(&ctx);
        if !self.fullscreen {
            self.tab_keys(&ctx);
        }
        // In a folder these keys make a new folder, as in Explorer.
        let in_folder = self.nav == Nav::Files && self.explorer.place(self.tabs.id()).is_some_and(|p| p.takes_files());
        if !in_folder && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::N)) || ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::N)) {
            self.new_window();
        }
        // A torrent of songs that was opened in the video player, or the other way round.
        if let Some(link) = self.video.pass_on.take() {
            self.play_link(&ctx, Nav::Music, &link);
        }
        if let Some(link) = self.music.pass_on.take() {
            self.play_link(&ctx, Nav::Video, &link);
        }
        let covering = match self.nav {
            Nav::Test(id) => self.pages[&id].fullscreen(),
            Nav::Video => self.video.fullscreen(),
            Nav::Music => self.music.fullscreen(),
            Nav::Viewer => self.viewer.fullscreen(),
            _ => false,
        };
        if covering != self.fullscreen {
            self.fullscreen = covering;
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(covering));
        }
        let pinned = match self.nav {
            Nav::Video => self.video.pinned(),
            Nav::Music => self.music.pinned(),
            _ => false,
        };
        if pinned != self.pinned {
            self.pinned = pinned;
            ctx.send_viewport_cmd(ViewportCommand::WindowLevel(if pinned { egui::WindowLevel::AlwaysOnTop } else { egui::WindowLevel::Normal }));
            // Beside other work it may be small.
            ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(if pinned { vec2(600.0, 360.0) } else { crate::SMALLEST }));
        }
        if covering {
            frame::hide();
            match self.nav {
                Nav::Test(id) => self.pages.get_mut(&id).unwrap().show_fullscreen(ui),
                Nav::Video => self.video.show_fullscreen(ui),
                Nav::Music => self.music.show_fullscreen(ui),
                Nav::Viewer => self.viewer.show_fullscreen(ui),
                _ => {}
            }
        } else {
            self.window(ui, &mut commands);
        }
        for command in commands {
            self.obey(&ctx, command);
        }
        // Apps take files as before. Over a folder it is said which one.
        use crate::explorer::drag::{Target, set_target};
        let target = std::mem::take(&mut self.explorer.target);
        set_target(if target == Target::Nothing && self.nav != Nav::Files { Target::Page } else { target });
        self.downloads.show_beside(&ctx, self.nav == Nav::Downloads);
        if self.nav == Nav::Archives && !covering {
            self.archives.windows(&ctx);
        }
        if !covering {
            let film = self.nav == Nav::Video && self.video.playing();
            self.update.show(&ctx, film);
            // Never in a tour, but for the one that shows it, nor in a second window.
            if self.tour.as_ref().map_or(!tray::is_guest(), |t| t.cards)
                && self.cards.show(&ctx, film || self.update.is_open() || crate::update::news().is_some())
            {
                // The settings look it up again.
                self.file_settings = Default::default();
            }
        }
        let play = self.downloads.lock().windows(&ctx);
        if let Some(link) = play {
            tray::show();
            self.play_download(&ctx, &link);
        }
        self.follow_tour(&ctx);
    }
}

impl App {
    /// Something from outside the pages: the icon near the clock, a second start, a copied link.
    fn answer(&mut self, ctx: &egui::Context, what: Ask) {
        let manager = fetching::manager();
        match what {
            Ask::Nothing => {}
            Ask::Show => tray::show(),
            Ask::Play(paths) => {
                tray::show();
                let nav = player_for(&paths);
                self.go(ctx, nav);
                if let Some(player) = self.player_at(nav) {
                    player.open_paths(ctx, &paths);
                }
            }
            Ask::Archive(file) => {
                tray::show();
                self.go(ctx, Nav::Archives);
                self.archives.open(ctx, &file);
            }
            Ask::View(files) => {
                tray::show();
                self.go(ctx, Nav::Viewer);
                self.viewer.open(ctx, files, 0);
            }
            Ask::Download(handed) => {
                if manager.settings().ask || !self.downloads.lock().take_at_once(&handed) {
                    tray::show();
                    self.downloads.lock().offer(ctx, handed);
                } else if !(tray::is_in_front() && self.nav == Nav::Downloads) {
                    // Otherwise it is gone from the browser, and nothing tells where it went.
                    let name = if handed.name.is_empty() { crate::pages::downloads::name_of(&handed.link) } else { handed.name };
                    self.notify("Downloading in Power Explorer", &i18n::whole(&name), Ask::ShowDownloads);
                }
            }
            Ask::Join(link) => {
                tray::show();
                self.play_link(ctx, Nav::Video, &link);
            }
            Ask::Fetch(all, folder) => {
                for handed in &all {
                    if !self.downloads.lock().take_into(handed, Some(folder.clone())) {
                        tray::show();
                        self.downloads.lock().offer(ctx, handed.clone());
                    }
                }
            }
            Ask::ShowDownloads => self.show_the_downloads(ctx),
            Ask::Folder(path, choose) => {
                tray::show();
                self.folder_asked(ctx, &path, choose);
            }
            Ask::ShowFile(file) => {
                let _ = crate::explorer::reveal(&file.to_string_lossy());
            }
            Ask::Done(said) => {
                // The Island says it when it is there, and Windows otherwise.
                if !(tray::is_in_front() && self.nav == Nav::Downloads) && !crate::island::finished(&said) {
                    let files = i18n::tr(&format!("{} files downloaded", said.files));
                    let text = if said.files == 1 { said.name } else if said.name.is_empty() { files } else { format!("{}: {files}", said.name) };
                    self.notify("Download finished", &i18n::whole(&text), Ask::ShowFile(said.file));
                }
            }
            Ask::Open(word) if Nav::of(&word) == Nav::Downloads => self.show_the_downloads(ctx),
            Ask::Open(word) => {
                tray::show();
                self.go(ctx, Nav::of(&word));
            }
            Ask::Update => {
                tray::show();
                self.update.open();
            }
            Ask::NewWindow => self.new_window(),
            Ask::Media(press) => {
                use crate::media::keys::Press;
                let Some(player) = self.player_at(self.keys_for) else { return };
                match press {
                    Press::Play | Press::Pause if player.playing() != (press == Press::Play) => player.play_pause(),
                    Press::Next => player.skip(ctx),
                    Press::Back => player.back(ctx),
                    Press::To(second) => player.go_to(second),
                    _ => {}
                }
            }
            Ask::PauseArchives => desk().pause_all(),
            Ask::GoOnArchives => desk().go_on_all(),
            Ask::PauseAll => manager.order(Order::PauseAll),
            Ask::GoOnAll => manager.order(Order::ResumeAll),
            Ask::Quit if desk().has_open() > 0 && !self.archives.leave => self.ask_to_leave(ctx),
            Ask::Quit => {
                tray::quit();
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            Ask::Copied => {
                if self.tour.is_some() || !manager.settings().watch {
                    return;
                }
                let Some(link) = win::copied_by_others().and_then(|t| crate::pages::downloads::worth_a_notice(&t)) else { return };
                if !self.downloads.lock().is_news(&link) {
                    return;
                }
                if tray::is_in_front() {
                    self.downloads.lock().copied = Some((link, Instant::now()));
                } else {
                    let handed = tray::Handed { link: link.clone(), ..Default::default() };
                    let name = crate::pages::downloads::name_of(&link);
                    self.notify("Download the copied link?", &i18n::whole(&name), Ask::Download(handed));
                }
            }
        }
    }

    /// Lets the media keys and the Island know what plays: what was started last, for as long as it
    /// is open.
    fn tell_keys(&mut self) {
        if self.tour.is_some() {
            return;
        }
        if self.video.playing() {
            self.keys_for = Nav::Video;
        } else if self.music.playing() {
            self.keys_for = Nav::Music;
        }
        let player = if self.keys_for == Nav::Video { &self.video } else { &self.music };
        let now = player.current_path().filter(|_| player.is_open()).and_then(|path| {
            let (at, length) = player.position()?;
            Some(crate::media::keys::Now {
                film: self.keys_for == Nav::Video,
                title: player.title_of(&path),
                artist: player.artist().unwrap_or_default(),
                playing: player.playing(),
                path,
                at,
                length,
            })
        });
        self.keys.tell(now);
    }

    /// While the window is closed, Windows tells of a new version. Otherwise a card in the window does.
    fn mind_updates(&mut self) {
        if self.tour.is_some() || tray::is_guest() || !tray::is_hidden() || !crate::update::is_untold() {
            return;
        }
        let Some(next) = crate::update::view().next else { return };
        crate::update::told();
        let new: Vec<&str> = next.of(crate::update::Kind::New).map(|c| c.title.as_str()).filter(|t| !t.is_empty()).collect();
        let text = if new.is_empty() { i18n::tr("Improvements and fixes") } else { i18n::whole(&new.join(", ")) };
        self.notify(&format!("Version {} is here", next.version), &text, Ask::Update);
    }

    fn notify(&mut self, title: &str, text: &str, click: Ask) {
        if self.tour.is_some() {
            return;
        }
        let view = fetching::manager().view();
        self.icon_until = Some(Instant::now() + Duration::from_secs(60));
        tray::set_icon(true, &fetching::tip(&view), false);
        tray::notify(&i18n::tr(title), text, click);
    }

    /// Opens one more window beside this one.
    fn new_window(&mut self) {
        if self.tour.is_none()
            && let Err(why) = tray::new_window(None)
        {
            self.message = Some(why);
        }
    }

    /// Closing the window lets the downloads go on, when the user has it so.
    fn mind_closing(&mut self, ctx: &egui::Context) {
        if !ctx.input(|i| i.viewport().close_requested()) || tray::is_quitting() || tray::is_guest() || self.tour.is_some() {
            return;
        }
        let manager = fetching::manager();
        let settings = manager.settings();
        let packing = desk().has_open() > 0;
        if !settings.tray || !(manager.view().is_busy() || packing || fetching::starts_with_windows()) {
            if packing && !self.archives.leave {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.ask_to_leave(ctx);
            }
            return;
        }
        ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        self.stop_run();
        // Whoever closes the window leaves the room.
        self.video.leave_room();
        for player in [&mut self.music, &mut self.video] {
            player.pause();
            player.save();
        }
        self.explorer.playing.close();
        tray::hide();
        if !settings.told {
            let settings = fetching::Settings { told: true, ..(*settings).clone() };
            manager.order(Order::Settings(Box::new(settings)));
            self.notify(if packing { "The work on your archives goes on" } else { "Downloads go on" }, &i18n::tr("Power Explorer is near the clock. Click the icon to open it again."), Ask::Show);
        }
    }
}

impl App {
    /// The window or the program is to end, but archives are still worked on.
    fn ask_to_leave(&mut self, ctx: &egui::Context) {
        tray::show();
        self.go(ctx, Nav::Archives);
        self.archives.ask_to_leave();
    }

    /// The questions of the work on archives need the window. What went wrong is told also without it.
    fn mind_archives(&mut self, ctx: &egui::Context) {
        if self.archives.leave && !tray::is_quitting() {
            tray::quit();
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        if self.tour.is_some() {
            return;
        }
        for row in desk().rows() {
            let asks = row.state == ArchiveState::Asks;
            if !(asks || row.state.is_over()) || self.told_archives.contains(&(row.id, asks)) {
                continue;
            }
            self.told_archives.insert((row.id, asks));
            let seen = tray::is_in_front() && self.nav == Nav::Archives;
            let open = Ask::Open("archives".into());
            match row.state {
                ArchiveState::Asks if !row.by_itself => {
                    tray::show();
                    self.go(ctx, Nav::Archives);
                }
                _ if seen => {}
                ArchiveState::Asks => self.notify("An archive has a question", &i18n::whole(&row.name), open),
                ArchiveState::Failed => self.notify("An archive could not be finished", &i18n::whole(&row.name), open),
                ArchiveState::Warned => self.notify("Something in an archive is damaged", &i18n::whole(&row.name), open),
                ArchiveState::Done if row.by_itself => {
                    let to = row.report.map(|r| r.to).unwrap_or_default();
                    if !crate::island::archive_done(row.what.done(), &row.name, &to) {
                        self.notify("Unpacked", &i18n::whole(&row.name), Ask::ShowFile(to));
                    }
                }
                ArchiveState::Done => {
                    let to = row.report.map(|r| r.to).unwrap_or_default();
                    crate::island::archive_done(row.what.done(), &row.name, &to);
                }
                _ => {}
            }
        }
    }
}

const TOUR_TITLE: &str = "Power Explorer picture tour: runs by itself, then closes";

/// Between the content and the edges of the window.
const SIDE: i8 = 28;
const SIDEBAR: Pane = Pane::new("check-side", 264.0, 200.0);
/// The page keeps so much beside it.
const PAGE: f32 = 560.0;

impl App {
    fn follow_tour(&mut self, ctx: &egui::Context) {
        let Some(mut tour) = self.tour.take() else { return };
        ctx.send_viewport_cmd(ViewportCommand::Title(TOUR_TITLE.into()));
        let scanned = self.results.status(TestId::Wireless).is_some();
        let ready = self.probes.len() == TestId::AT_START.len() && (self.nav != Nav::Test(TestId::Wireless) || scanned);
        match tour.step(ctx, ready, !self.pending().is_empty() || self.searching()) {
            Some(stop) => {
                self.guide = stop.guided.then_some(stop.nav);
                if stop.guided {
                    self.purpose = Some(Purpose::Buying);
                }
                self.go(ctx, stop.nav);
                match stop.nav {
                    Nav::Test(id) if stop.start => self.pages.get_mut(&id).unwrap().start(),
                    Nav::Automatic if stop.start => self.check_everything(),
                    Nav::Overview if stop.start => {
                        let at = Purpose::ALL.iter().position(|p| Some(*p) == self.purpose).map_or(0, |i| i + 1);
                        self.purpose = Purpose::ALL.get(at).copied();
                    }
                    Nav::Space if stop.start => self.space.tour_step(),
                    Nav::Music if stop.start => self.music.tour_step(ctx),
                    Nav::Video if stop.start && tour.rooms => self.video.tour_room(ctx),
                    Nav::Video if stop.start => self.video.tour_step(ctx),
                    Nav::Downloads if stop.start => self.downloads.lock().tour_step(ctx),
                    Nav::Archives if stop.start => self.archives.tour_step(ctx),
                    Nav::Viewer if stop.start => self.viewer.tour_step(ctx),
                    Nav::Settings if stop.start && tour.cards => self.cards.tour_step(),
                    Nav::Settings if stop.start => self.update.tour_step(),
                    Nav::Search if stop.start => self.search_state += 1,
                    Nav::Island if stop.start => self.island_state += 1,
                    Nav::Wallpaper if stop.start => self.wallpaper.tour_on(),
                    Nav::Files if stop.start => {
                        let tab = self.tabs.id();
                        self.explorer.tour_step(ctx, tab);
                    }
                    _ => {}
                }
            }
            None if tour.done() => {
                let page = report::html(&self.results, self.checked_for(), self.specs(), &report::now());
                tour.save_report(&page);
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            // The list beside a film that plays.
            None if tour.beside && self.nav == Nav::Video && self.video.playing() => {
                tour.beside = false;
                self.show_the_downloads(ctx);
            }
            None => {}
        }
        self.tour = Some(tour);
    }

    fn window(&mut self, ui: &mut Ui, commands: &mut Vec<Command>) {
        let ground = Frame::new().fill(ui::c().ground);
        // Around a film the bar is as dark as the film's own ground.
        let film = self.nav == Nav::Video && self.video.theater();
        egui::Panel::top("frame")
            .exact_size(frame::HEIGHT)
            .resizable(false)
            .show_separator_line(false)
            .frame(if film { Frame::new().fill(egui::Color32::BLACK) } else { ground })
            .show(ui, |ui| {
                if film {
                    ui::in_dark(egui::Color32::BLACK, || self.top_bar(ui, commands));
                } else {
                    self.top_bar(ui, commands);
                }
            });
        // Only the PC check has a list at its side. The other apps have the whole window.
        if self.nav.in_check() {
            let sidebar =
                if i18n::rtl() { egui::Panel::right("sidebar") } else { egui::Panel::left("sidebar") };
            let room = ui.available_width();
            let shown = sidebar
                .exact_size(SIDEBAR.wide(room, PAGE))
                .resizable(false)
                .show_separator_line(false)
                .frame(ground.inner_margin(Margin { left: 12, right: 12, top: 2, bottom: 10 }))
                .show(ui, |ui| ui.with_layout(ui::column(), |ui| self.sidebar(ui, commands)));
            SIDEBAR.handle(ui, shown.response.rect, false, room, PAGE);
        }
        if self.way().is_some() {
            egui::Panel::top("steps")
                .resizable(false)
                .show_separator_line(false)
                .frame(ground.inner_margin(Margin { left: SIDE, right: SIDE, top: 2, bottom: 0 }))
                .show(ui, |ui| in_rows(ui, |ui| self.strip(ui, commands)));
        }
        if self.has_bar() {
            egui::Panel::bottom("bar")
                .resizable(false)
                .show_separator_line(false)
                .frame(ground.inner_margin(Margin { left: SIDE, right: SIDE, top: 12, bottom: 14 }))
                .show(ui, |ui| {
                    let top = ui.max_rect().top() - 11.0;
                    let line = egui::Stroke::new(1.0, ui::c().control_line);
                    ui.painter().hline(ui.max_rect().x_range(), top, line);
                    in_rows(ui, |ui| self.bar(ui, commands));
                });
        }
        // The launcher and the players lay out all the room below the top bar themselves.
        if matches!(self.nav, Nav::Files | Nav::Home | Nav::Music | Nav::Video | Nav::Downloads | Nav::Archives | Nav::Viewer) {
            egui::CentralPanel::no_frame().frame(ground).show(ui, |ui| match self.nav {
                Nav::Files => self.show_files(ui),
                Nav::Home => self.home(ui, commands),
                Nav::Music => self.music.show(ui),
                Nav::Downloads => self.show_downloads(ui),
                Nav::Archives => self.archives.show(ui),
                Nav::Viewer => self.viewer.show(ui),
                _ if self.video.theater() => self.video.show_stage(ui),
                _ => self.video.show(ui),
            });
            return;
        }
        egui::CentralPanel::no_frame()
            .frame(ground.inner_margin(Margin { left: SIDE, right: SIDE - 14, top: 8, bottom: 8 }))
            .show(ui, |ui| self.content(ui, commands));
    }

    fn show_downloads(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        // The links have their player, and the torrents too.
        let play = self.downloads.lock().show(ui);
        if let Some(link) = play {
            self.play_download(&ctx, &link);
        }
    }

    /// Asked for from outside, as by another window. A film that plays here goes on, and the list
    /// gets a window of its own.
    fn show_the_downloads(&mut self, ctx: &egui::Context) {
        if self.nav == Nav::Video && self.video.playing() && !tray::is_hidden() {
            return self.downloads.open_beside(ctx);
        }
        tray::show();
        self.go(ctx, Nav::Downloads);
    }

    fn play_download(&mut self, ctx: &egui::Context, link: &String) {
        let nav = player_for(std::slice::from_ref(link));
        self.go(ctx, nav);
        if let Some(player) = self.player_at(nav) {
            player.go_on_with(ctx, link);
        }
    }

    fn strip(&mut self, ui: &mut Ui, commands: &mut Vec<Command>) {
        let steps = pages::steps();
        let at = steps.iter().position(|s| *s == self.nav).unwrap_or(0);
        let running = !self.pending().is_empty();
        let area = ui.available_rect_before_wrap();
        if let Some(step) = guide::strip(ui, self.nav, &self.results, running) {
            commands.push(Command::Go(step));
        }
        // The counter goes at the far end of the row that the icons begin.
        let row = Rect::from_min_size(area.min, vec2(area.width(), 36.0));
        ui.scope_builder(UiBuilder::new().max_rect(row).layout(ui::from_far()), |ui| {
            if ui::quiet(ui, Some('\u{E711}'), "", "Leave the guide").clicked() {
                commands.push(Command::LeaveGuide);
            }
            ui::text(ui, &format!("Step {} of {}", at + 1, steps.len()), 13.0, false, ui::c().muted);
        });
    }

    fn top_bar(&mut self, ui: &mut Ui, commands: &mut Vec<Command>) {
        let ways = self.can_go();
        let pressed = frame::show(ui, ways, |ui: &mut Ui, part| match part {
            frame::Part::Tabs(room) => self.tab_strip(ui, room),
            frame::Part::Extras => {
            ui.spacing_mut().item_spacing.x = 2.0;
            match self.nav {
                Nav::Video => self.video.pin_button(ui),
                Nav::Music => self.music.pin_button(ui),
                _ => {}
            }
            let (symbol, hint, next) = match self.prefs.theme {
                Theme::System => ('\u{E770}', "Colours: same as Windows", Theme::Light),
                Theme::Light => ('\u{E706}', "Colours: light", Theme::Dark),
                Theme::Dark => ('\u{E708}', "Colours: dark", Theme::System),
            };
            if ui::quiet(ui, Some(symbol), "", hint).clicked() {
                commands.push(Command::SetPrefs(Prefs { theme: next, ..self.prefs }));
            }
            if let Some(language) = fluent::languages(ui, self.prefs.language) {
                commands.push(Command::SetPrefs(Prefs { language, ..self.prefs }));
            }
            self.update.button(ui);
            0.0
            }
        });
        if pressed.back || pressed.forward {
            self.step(&ui.ctx().clone(), pressed.back);
        }
    }

    fn sidebar(&mut self, ui: &mut Ui, commands: &mut Vec<Command>) {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.spacing_mut().interact_size.y = 18.0;
        // Every entry has to be in view: on a small screen nothing would tell the buyer that
        // the load tests are further down. So the rows shrink before the list scrolls.
        let rows = Results::total() as f32 + 3.0;
        let between = 3.0 * 24.0 + 2.0 * rows + 4.0;
        let pending = self.pending();
        let automatic: Vec<_> = TestId::AT_START.into_iter().chain(TestId::BY_ITSELF).collect();
        let row = ((ui.available_height() - between) / rows).floor().clamp(17.0, 34.0);
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            if ui::entry(ui, row, Icon::Home, "Overview", self.nav == Nav::Overview, Mark::None).clicked() {
                commands.push(Command::Go(Nav::Overview));
            }
            let guiding = matches!(self.nav, Nav::Prepare | Nav::Automatic);
            if ui::entry(ui, row, Icon::Guide, "Guided check", guiding, Mark::None).clicked() {
                commands.push(Command::StartGuide);
            }
            for (heading, ids) in [
                ("Automatic", &automatic[..]),
                ("Try it yourself", &TestId::HANDS_ON[..]),
                ("Under load", &TestId::UNDER_LOAD[..]),
            ] {
                ui.add_space(3.0);
                ui.horizontal(|ui| {
                    ui.add_space(10.0);
                    ui::text(ui, heading, 12.0, false, ui::c().muted);
                });
                for id in ids {
                    let mark = self.mark(*id, &pending);
                    if ui::entry(ui, row, id.icon(), id.name(), self.nav == Nav::Test(*id), mark).clicked() {
                        commands.push(Command::Go(Nav::Test(*id)));
                    }
                }
            }
            ui.add_space(4.0);
            for nav in [Nav::Report] {
                let mark = Mark::None;
                if ui::entry(ui, row, nav.icon(), nav.name(), self.nav == nav, mark).clicked() {
                    commands.push(Command::Go(nav));
                }
            }
        });
    }

    fn mark(&self, id: TestId, pending: &[TestId]) -> Mark {
        let running = self.pages[&id].running()
            || (TestId::AT_START.contains(&id) && !self.probes.contains_key(&id));
        match self.results.status(id) {
            _ if running => Mark::Running,
            Some(status) => Mark::Status(status),
            None if pending.contains(&id) => Mark::Waiting,
            None => Mark::None,
        }
    }

    fn content(&mut self, ui: &mut Ui, commands: &mut Vec<Command>) {
        if let Nav::Test(id) = self.nav
            && !self.pages[&id].scrolls()
        {
            return inset(ui, |ui| self.page(ui, commands));
        }
        // Each page keeps its own place.
        ScrollArea::vertical().id_salt(format!("{:?}", self.nav)).auto_shrink(false).show(ui, |ui| {
            inset(ui, |ui| self.page(ui, commands));
        });
    }

    fn page(&mut self, ui: &mut Ui, commands: &mut Vec<Command>) {
        if let Some(text) = self.message.clone() {
            ui::notice(ui, Status::Warn, &text);
            if ui::secondary(ui, "Close").clicked() {
                self.message = None;
            }
        }
        match self.nav {
            Nav::Overview => return self.overview(ui, commands),
            Nav::Report => return self.report(ui, commands),
            Nav::Settings => return self.settings(ui, commands),
            _ => {}
        }
        let (busy, pending, guide) = (self.busy(), self.pending(), self.way());
        let left = self.to_run().len();
        let marks: BTreeMap<_, _> = TestId::all().map(|id| (id, self.mark(id, &pending))).collect();
        let mut cx = Cx {
            results: &mut self.results,
            probes: &self.probes,
            admin: self.admin,
            busy,
            pending: &pending,
            guide,
            commands,
        };
        match self.nav {
            Nav::Test(id) => self.pages.get_mut(&id).unwrap().show(ui, &mut cx),
            Nav::Prepare => self.prepare.show(ui, &mut cx),
            Nav::Space => self.space.show(ui, &mut cx),
            Nav::Search => self.search.show(ui, self.tour.is_some().then_some(self.search_state)),
            Nav::Wallpaper => self.wallpaper.show(ui),
            Nav::Island => self.island.show(ui, self.tour.is_some().then_some(self.island_state)),
            _ => guide::automatic(ui, &mut cx, left, |id| marks[&id]),
        }
    }

    // --- The bar at the bottom ---

    fn has_bar(&self) -> bool {
        match self.nav {
            // Pages that run by themselves have nothing to settle until they are done.
            Nav::Test(id) => {
                self.guide.is_some()
                    || self.results.status(id).is_some()
                    || self.results.open.contains_key(&id)
                    || self.pages[&id].evidence().is_some()
            }
            Nav::Prepare | Nav::Automatic => true,
            Nav::Report => self.way().is_some(),
            Nav::Space => self.space.has_bar(),
            Nav::Files | Nav::Home | Nav::Overview | Nav::Settings | Nav::Music | Nav::Video | Nav::Downloads | Nav::Archives | Nav::Viewer | Nav::Search | Nav::Island | Nav::Wallpaper => false,
        }
    }

    fn bar(&mut self, ui: &mut Ui, commands: &mut Vec<Command>) {
        if self.nav == Nav::Space {
            return self.space.bar(ui);
        }
        let way = self.way();
        if let Nav::Test(id) = self.nav {
            let (busy, pending) = (self.busy(), self.pending());
            let evidence = self.pages[&id].evidence();
            let mut cx = Cx {
                results: &mut self.results,
                probes: &self.probes,
                admin: self.admin,
                busy,
                pending: &pending,
                guide: way,
                commands,
            };
            // A page that the guide does not lead through, opened while the guide is on.
            let detour = self.guide.filter(|_| way.is_none());
            return pages::footer(ui, id, evidence, detour, &mut cx);
        }
        let way = way.unwrap_or(Way { back: None, next: None });
        let listening = self.pending().contains(&TestId::Speakers);
        let start = self.nav == Nav::Prepare && self.busy().is_none() && !self.to_run().is_empty();
        ui.horizontal(|ui| {
            if let Some(back) = way.back
                && ui::secondary(ui, "Back").clicked()
            {
                commands.push(Command::Go(back));
            }
            ui.with_layout(ui::from_far(), |ui| match way.next {
                Some(next) if start => {
                    if ui::primary(ui, "Start the automatic checks").clicked() {
                        commands.push(Command::CheckEverything);
                        commands.push(Command::Go(next));
                    }
                }
                Some(next) => {
                    // The keys and clicks of the next steps would end up in the recording.
                    let free = !(listening && self.nav == Nav::Automatic);
                    // Starting the checks comes first on that page.
                    let first = self.nav == Nav::Automatic && self.busy().is_none() && !self.to_run().is_empty();
                    let text = format!("Next: {}", next.name());
                    ui.add_enabled_ui(free, |ui| {
                        let go = if first { ui::secondary(ui, &text) } else { ui::primary(ui, &text) };
                        if go.clicked() {
                            commands.push(Command::Go(next));
                        }
                    });
                }
                None => {
                    if ui::primary(ui, "Finish").clicked() {
                        commands.push(Command::LeaveGuide);
                        commands.push(Command::Go(Nav::Overview));
                    }
                }
            });
        });
    }

    // --- The overview of the PC check ---

    /// Before the user said it, the computer is taken for their own.
    fn checked_for(&self) -> Purpose {
        self.purpose.unwrap_or(Purpose::Mine)
    }

    /// Asks what the computer is checked for.
    fn question(&self, ui: &mut Ui, commands: &mut Vec<Command>) {
        ui::section(ui, "What do you want to check?");
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            for purpose in Purpose::ALL {
                let (icon, note) = match purpose {
                    Purpose::Mine => (Icon::Home, "Is it healthy? The checks run by themselves, look at the battery, the drive, the memory, the speed and the sound, and take a few minutes."),
                    Purpose::Buying => (Icon::Guide, "All 18 checks before you pay, one step at a time, with a verdict at the end."),
                    Purpose::Selling => (Icon::Report, "The same 18 checks, and a report to show the buyer, without the serial number."),
                };
                if ui::link_card(ui, icon, purpose.name(), note, Mark::None).clicked() {
                    commands.push(Command::Check(purpose));
                }
            }
        });
        ui.add_space(4.0);
        ui::small(ui, "You can change this at any time. What was checked already stays.");
    }

    fn overview(&mut self, ui: &mut Ui, commands: &mut Vec<Command>) {
        let name = self.specs().map(Specs::title).unwrap_or_else(|| "Reading this computer".into());
        let lead = match self.specs() {
            Some(s) => format!(
                "{}, {} memory, {}",
                s.cpu,
                crate::probe::specs::ram_size(s.fitted_ram()),
                s.gpus.iter().map(|g| g.name.as_str()).collect::<Vec<_>>().join(" + ")
            ),
            None => "The first checks have started by themselves.".into(),
        };
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(124.0, 80.0), Sense::hover());
            icons::paint(ui, Icon::Laptop, rect);
            ui.add_space(8.0);
            let room = vec2(ui.available_width(), 80.0);
            ui.allocate_ui_with_layout(room, ui::column(), |ui| {
                ui.add_space(12.0);
                ui::text(ui, &name, 24.0, true, ui::c().ink);
                ui::paragraph(ui, &lead);
            });
        });
        ui.add_space(6.0);
        let Some(purpose) = self.purpose else { return self.question(ui, commands) };
        let mut at = Purpose::ALL.iter().position(|p| *p == purpose).unwrap_or(0);
        if ui::choice(ui, &Purpose::ALL.map(Purpose::name), &mut at) {
            commands.push(Command::Check(Purpose::ALL[at]));
        }
        ui.add_space(4.0);
        self.verdict(ui);
        self.actions(ui, purpose, commands);

        let by_hand = guide::left_for_the_buyer(&self.results, &self.pending());
        if !by_hand.is_empty() {
            ui::section(ui, "Try these yourself too");
            ui::small(ui, "The automatic checks cannot judge everything about these. Listen and look for yourself.");
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                for (id, hint) in by_hand {
                    let mark = self.results.status(id).map_or(Mark::None, Mark::Status);
                    if ui::link_card(ui, id.icon(), id.name(), &hint, mark).clicked() {
                        commands.push(Command::Go(Nav::Test(id)));
                    }
                }
            });
        }

        let worth = if purpose == Purpose::Buying { "Worth discussing" } else { "Worth knowing" };
        for (heading, status) in [("Problems", Status::Fail), (worth, Status::Warn), ("Fine so far", Status::Pass)] {
            let found: Vec<(TestId, Outcome)> =
                self.results.seen(purpose, status).map(|(id, o)| (id, o.clone())).collect();
            if found.is_empty() {
                continue;
            }
            ui::section(ui, heading);
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                for (id, o) in found {
                    if ui::link_card(ui, id.icon(), id.name(), &o.summary, Mark::Status(o.status)).clicked() {
                        commands.push(Command::Go(Nav::Test(id)));
                    }
                }
            });
        }
        ui.add_space(6.0);
        ui::small(
            ui,
            "Power Explorer leaves the computer's settings as they were. Its one file, for drive speed, is deleted afterwards.",
        );
    }

    /// The ways on from the overview. The own computer is checked by what runs by itself, any other one with the guide.
    fn actions(&mut self, ui: &mut Ui, purpose: Purpose, commands: &mut Vec<Command>) {
        if let Some(now) = self.busy() {
            let position = self.run_length.saturating_sub(self.queue.len()).max(1);
            let note = if self.run_length > 1 {
                format!("Check {position} of {}", self.run_length)
            } else {
                String::new()
            };
            let stop = ui::setting(ui, Some(now.icon()), &format!("Checking {}", now.name()), &note, 130.0, |ui| {
                let stop = ui::secondary(ui, "Stop").clicked();
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                ui::paint_mark(ui, rect.center(), Mark::Running);
                stop
            });
            if stop {
                commands.push(Command::StopRun);
            }
        }
        let mine = purpose == Purpose::Mine;
        let (done, total) = self.results.progress(purpose);
        let finished = done == total;
        if finished {
            let note = match purpose {
                Purpose::Mine => "Save it or print it, to compare with later.",
                Purpose::Buying => "Save it, print it, or show it to the seller.",
                Purpose::Selling => "Save it, print it, or show it to the buyer.",
            };
            if ui::link_card(ui, Icon::Report, "See the report", note, Mark::None).clicked() {
                commands.push(Command::Go(Nav::Report));
            }
        }
        if mine {
            self.only_automatic(ui, mine, commands);
        }
        let (title, note, button) = match self.guide {
            Some(_) => ("Continue the guided check", "Goes on where you left it.", "Continue"),
            None if mine => (
                "Guided check",
                "Also takes you through what you try yourself: the screen, the keyboard, the touchpad, the ports and the body.",
                "Start",
            ),
            None => (
                "Guided check",
                "Takes you through every check, one step at a time. Best if this is your first time.",
                "Start",
            ),
        };
        let start = ui::setting(ui, Some(Icon::Guide), title, note, 110.0, |ui| {
            if finished || mine { ui::secondary(ui, button).clicked() } else { ui::primary(ui, button).clicked() }
        });
        if start {
            commands.push(Command::StartGuide);
        }
        if !mine {
            self.only_automatic(ui, mine, commands);
        }
    }

    /// Starts what runs by itself, as long as something of it is left.
    fn only_automatic(&self, ui: &mut Ui, first: bool, commands: &mut Vec<Command>) {
        if self.busy().is_none() && !self.to_run().is_empty() {
            let run = ui::setting(
                ui,
                Some(Icon::Automatic),
                if first { "Automatic checks" } else { "Only the automatic checks" },
                "Takes a few minutes and needs nobody. It plays a few tones, opens the camera for a moment, \
                 then loads the computer. Unplug headphones first.",
                110.0,
                |ui| if first { ui::primary(ui, "Start").clicked() } else { ui::secondary(ui, "Start").clicked() },
            );
            if run {
                commands.push(Command::CheckEverything);
            }
        }
    }

    fn verdict(&self, ui: &mut Ui) {
        let purpose = self.checked_for();
        let (headline, reason) = report::verdict_text(&self.results, purpose);
        let p = ui::c();
        let (color, status) = match self.results.verdict(purpose) {
            Verdict::Good => (p.pass, Some(Status::Pass)),
            Verdict::Negotiate => (p.warn, Some(Status::Warn)),
            Verdict::WalkAway => (p.fail, Some(Status::Fail)),
            Verdict::Unfinished => (p.accent, None),
        };
        let (done, total) = self.results.progress(purpose);
        ui::panel(ui, |ui| {
            ui.horizontal(|ui| {
                ui::ring(ui, 76.0, done as f32 / total as f32, color, &format!("{done}/{total}"));
                ui.add_space(8.0);
                let room = vec2(ui.available_width(), 76.0);
                ui.allocate_ui_with_layout(room, ui::column(), |ui| {
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if let Some(status) = status {
                            let (rect, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
                            ui::badge(ui, rect.center(), 20.0, status);
                        }
                        ui::text(ui, headline, 20.0, true, p.ink);
                    });
                    ui::paragraph(ui, &reason);
                });
            });
        });
    }

    // --- Report and settings ---

    fn report(&mut self, ui: &mut Ui, commands: &mut Vec<Command>) {
        let purpose = self.checked_for();
        let lead = match purpose {
            Purpose::Mine => "Save it as a web page, or print it, as a record of the computer's state to compare with later.",
            Purpose::Buying => "Save it as a web page to show the seller, print it, or keep it as a record of the computer's state.",
            Purpose::Selling => "Save it as a web page to show the buyer, or print it. The serial number is left out, all that was found is in it.",
        };
        ui::title_with(ui, Some(Icon::Report), "Report", lead);
        self.verdict(ui);
        if ui::primary(ui, "Save and open").clicked() {
            let saved = report::save(&self.results, purpose, self.specs());
            if let Ok(path) = &saved {
                let _ = win::shell_open(&path.to_string_lossy());
            }
            self.saved = Some(saved);
        }
        match &self.saved {
            Some(Ok(path)) => ui::notice(ui, Status::Pass, &format!("Saved to {}", path.display())),
            Some(Err(e)) => ui::notice(ui, Status::Fail, e),
            None => {}
        }
        ui.add_space(4.0);
        ui.spacing_mut().item_spacing.y = 4.0;
        for id in report::listed(&self.results, purpose) {
            let mut note = guide::summary(&self.results, id);
            if note.is_empty() {
                note = "Not done yet.".into();
            }
            let mark = self.results.status(id).map_or(Mark::None, Mark::Status);
            if ui::link_card(ui, id.icon(), id.name(), &note, mark).clicked() {
                commands.push(Command::Go(Nav::Test(id)));
            }
        }
    }

    // --- Settings ---

    fn settings(&mut self, ui: &mut Ui, commands: &mut Vec<Command>) {
        ui::title_with(ui, Some(Icon::Settings), "Settings", "");
        let mut prefs = self.prefs;
        ui.spacing_mut().item_spacing.y = 4.0;
        ui::setting(ui, Some(Icon::Language), "Language", "Also used for the saved report.", 200.0, |ui| {
            let mut at = Language::ALL.iter().position(|l| *l == prefs.language).unwrap_or(0);
            let names = Language::ALL.map(|l| Words::Name(l.name().into()));
            ui::need(ui.ctx(), &Language::ALL.map(Language::name).concat());
            if pages::archives::sheets::pick(ui, "Language", &names, &mut at, 200.0) {
                prefs.language = Language::ALL[at];
            }
        });
        ui::setting(ui, Some(Icon::Screen), "Colours", "Light or dark, or as Windows has it.", 310.0, |ui| {
            const THEMES: [Theme; 3] = [Theme::System, Theme::Light, Theme::Dark];
            let mut at = THEMES.iter().position(|t| *t == prefs.theme).unwrap_or(0);
            if ui::choice(ui, &["Same as Windows", "Light", "Dark"], &mut at) {
                prefs.theme = THEMES[at];
            }
        });
        if prefs != self.prefs {
            commands.push(Command::SetPrefs(prefs));
        }
        self.file_settings.show(ui);
        self.update.settings(ui);
        ui::section(ui, "The program");
        let (note, state) = match self.service.get() {
            None => ("", ""),
            Some(service::State::Running(s)) if s.version != env!("CARGO_PKG_VERSION") => {
                ("It is from another version. Run the setup again to bring both together.", "Running")
            }
            Some(service::State::Running(s)) if !s.search.on => {
                ("It keeps the names of files for the search. That is off, so it only waits.", "Running")
            }
            Some(service::State::Running(_)) => ("It keeps the names of files for the search.", "Running"),
            Some(service::State::Stopped) => ("Windows starts it again with the computer.", "Stopped"),
            Some(service::State::Missing) => ("It comes with the setup. Everything else works without it.", "Not installed"),
        };
        ui::setting(ui, Some(Icon::Automatic), "Background service", note, 120.0, |ui| {
            ui::text(ui, state, 14.0, false, ui::c().muted);
        });
        self.contact.settings(ui);
        ui::section(ui, "About");
        ui::panel(ui, |ui| {
            ui::rows(
                ui,
                [
                    ("Version", env!("CARGO_PKG_VERSION")),
                    ("Licence", "Free software under the GPL 3, without any warranty. Its text is in PowerExplorer-LICENSE.txt in the folder of the program"),
                    ("Internet", "For what you open or turn on, and once a day to look for a new version"),
                    ("Players", "FFmpeg 9.1, under the LGPL 3. Its licence is in the folder of the program"),
                    ("Archives", "7-Zip 26.06, under the LGPL 2.1 and the unRAR licence. They are in the folder of the program"),
                    ("Viewer", "hayro, resvg, skrifa and others, under MIT or the Apache License 2.0"),
                    ("Torrents", "librqbit, under the Apache License 2.0"),
                    ("Farsi font", "Vazirmatn, under the SIL Open Font License 1.1"),
                    ("Everything else", "The list and the licences are in third-party-licences.txt in the folder of the program"),
                    ("Files", "Settings and playlists in your own program data, reports in Documents"),
                    ("Claude", "The name and the logo belong to Anthropic, which has no part in this program"),
                ],
            );
        });
    }
}

/// The player for these files: the video player if any of them is a video, or a folder with one.
fn player_for(paths: &[String]) -> Nav {
    let video = paths.iter().any(|p| {
        if crate::together::Secret::read(p).is_some() {
            true
        } else if links::is_link(p) || links::is_torrent_file(p) {
            // Few links tell what they are. Films are the rule.
            !library::is_audio(p)
        } else if std::path::Path::new(p).is_dir() {
            library::scan(p).iter().any(|f| Kind::Video.plays(f))
        } else {
            Kind::Video.plays(p)
        }
    });
    if video { Nav::Video } else { Nav::Music }
}

/// Contents from the reading side, in a panel that is only as high as they are.
fn in_rows(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(vec2(ui.available_width(), 0.0), ui::column(), add);
}

/// Keeps content clear of the scrollbar, and lines at a readable length in a wide window.
fn inset(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    const BAR: f32 = 14.0;
    const WIDEST: f32 = 1000.0;
    let area = ui.available_rect_before_wrap();
    let spare = (area.width() - BAR - WIDEST).max(0.0);
    let (left, right) = if i18n::rtl() { (spare, BAR) } else { (0.0, BAR + spare) };
    let inner = Rect::from_min_max(
        pos2(area.left() + left, area.top()),
        pos2(area.right() - right, area.bottom()),
    );
    ui.scope_builder(UiBuilder::new().max_rect(inner).layout(ui::column()), add);
}
