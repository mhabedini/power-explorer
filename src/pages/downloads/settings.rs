//! The settings of the downloads. Every change holds at once.

use crate::downloads::{self as fetching, Hours, Order, Settings, Then, View};
use crate::fluent::{self, Words};
use crate::i18n::{self, tr};
use crate::model::Status;
use crate::{browser, ui, win};
use eframe::egui::{self, DragValue, Margin, Rect, Sense, TextEdit, Ui, vec2};
use std::path::PathBuf;

pub struct SettingsPage {
    draft: Settings,
    /// The group to show first.
    first: Option<&'static str>,
    proxy: String,
    blocklist: String,
    wrong: Option<&'static str>,
    /// The steps for the browser are shown.
    steps: Option<browser::Kind>,
    trouble: Option<String>,
}

/// A card with a switch.
fn turn(ui: &mut Ui, title: &str, note: &str, on: &mut bool) -> bool {
    ui::setting(ui, None, title, note, 60.0, |ui| fluent::switch(ui, on, title))
}

fn number<N: egui::emath::Numeric>(ui: &mut Ui, title: &str, note: &str, value: &mut N, most: std::ops::RangeInclusive<N>, unit: &str, speed: f64) {
    ui::setting(ui, None, title, note, 190.0, |ui| {
        if !unit.is_empty() {
            ui::text(ui, unit, 13.0, false, ui::c().muted);
        }
        ui.add_sized(vec2(84.0, 30.0), DragValue::new(value).range(most).speed(speed));
    });
}

/// "22:30" to be dragged or typed.
fn time(ui: &mut Ui, minutes: &mut u32) {
    let read = |text: &str| {
        let (h, m) = text.trim().split_once(':').unwrap_or((text.trim(), "0"));
        let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
        (h < 24 && m < 60).then_some((h * 60 + m) as f64)
    };
    let value = DragValue::new(minutes)
        .range(0..=1439)
        .speed(5)
        .custom_formatter(|n, _| format!("{:02}:{:02}", n as u32 / 60, n as u32 % 60))
        .custom_parser(read);
    ui.add_sized(vec2(66.0, 30.0), value);
}

/// Days and hours, below the switch that they belong to.
fn hours(ui: &mut Ui, hours: &mut Hours) {
    let p = ui::c();
    ui::panel(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
            // The week begins as people are used to.
            let first = if i18n::farsi() { 6 } else { 1 };
            for n in 0..7 {
                let day = (first + n) % 7;
                let on = hours.days[day];
                let name = tr(DAYS[day]);
                // Farsi days are told apart only by the whole word.
                let short = if i18n::farsi() { name.clone() } else { name.chars().take(3).collect() };
                let laid = ui::as_is_galley(ui, &short, 13.0, false, if on { p.on_accent } else { p.ink }, f32::INFINITY);
                let size = laid.0.size();
                let (rect, response) = ui.allocate_exact_size(vec2(size.x + 18.0, 30.0), Sense::click());
                response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, &name));
                ui.painter().rect(rect, 15.0, if on { p.accent } else { p.control }, egui::Stroke::new(1.0, if on { p.accent } else { p.control_line }), egui::StrokeKind::Inside);
                ui::draw_as_is(ui, Rect::from_center_size(rect.center(), size), laid);
                if response.has_focus() {
                    ui::focus_ring(ui, rect);
                }
                if response.clicked() {
                    hours.days[day] = !on;
                }
            }
        });
        ui.horizontal(|ui| {
            ui::text(ui, "From", 13.5, false, p.muted);
            time(ui, &mut hours.from);
            ui::text(ui, "to", 13.5, false, p.muted);
            time(ui, &mut hours.to);
            if hours.from >= hours.to {
                ui::text(ui, "of the next day", 13.5, false, p.muted);
            }
        });
    });
}

fn folder(ui: &mut Ui, title: &str, note: &str, now: Option<&PathBuf>, none: &str, chosen: bool) -> Option<Option<PathBuf>> {
    let mut new = None;
    let text = match now {
        Some(f) => i18n::whole(&f.to_string_lossy()),
        None => tr(none),
    };
    ui::setting(ui, None, title, note, 420.0, |ui| {
        if ui::secondary(ui, "Change").clicked()
            && let Some(f) = win::pick_folder(title)
        {
            new = Some(Some(f.into()));
        }
        if chosen && fluent::icon_button(ui, '\u{E7A7}', "As it was at first", false).clicked() {
            new = Some(None);
        }
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
        fluent::line_far(ui, rect.with_min_y(rect.top() + 6.0), &Words::Name(text), 13.0, false, ui::c().muted);
    });
    new
}

impl SettingsPage {
    pub fn new() -> Self {
        let draft = (*fetching::manager().settings()).clone();
        Self { first: None, proxy: draft.proxy.clone(), blocklist: draft.blocklist.clone(), wrong: None, steps: None, trouble: None, draft }
    }

    pub fn at(group: &'static str) -> Self {
        Self { first: Some(group), ..Self::new() }
    }

    /// For the picture tour.
    pub fn for_tour(group: &'static str) -> Self {
        let mut page = Self::at(group);
        page.steps = browser::set_up().is_ok().then_some(browser::Kind::Firefox);
        page.draft.slow.on = true;
        page
    }

    /// True when it is to be closed.
    pub fn show(&mut self, ui: &mut Ui, view: &View) -> bool {
        let mut close = false;
        let before = self.draft.clone();
        fluent::page(ui, "download settings", 860.0, |ui| {
            ui.horizontal(|ui| {
                let arrow = if i18n::farsi() { '\u{E72A}' } else { '\u{E72B}' };
                close = fluent::icon_button(ui, arrow, "Back to the list", false).clicked();
                ui::text(ui, "Settings of the downloads", 24.0, true, ui::c().ink);
            });
            ui.spacing_mut().item_spacing.y = 4.0;
            self.general(ui);
            self.folders(ui, view);
            self.connections(ui);
            self.speed(ui);
            self.torrents(ui);
            self.queue(ui);
            self.browser(ui);
        });
        if self.draft != before {
            fetching::manager().order(Order::Settings(Box::new(self.draft.clone())));
        }
        close || ui.input(|i| i.key_pressed(egui::Key::Escape)) && ui.memory(|m| m.focused().is_none())
    }

    fn group(&mut self, ui: &mut Ui, name: &'static str) {
        ui.add_space(14.0);
        let response = ui::text(ui, name, 16.0, true, ui::c().ink);
        if self.first == Some(name) {
            self.first = None;
            response.scroll_to_me(Some(egui::Align::Min));
        }
        ui.add_space(2.0);
    }

    fn general(&mut self, ui: &mut Ui) {
        self.group(ui, "General");
        let s = &mut self.draft;
        turn(ui, "Go on when the window is closed", "The program stays near the clock while something is downloading.", &mut s.tray);
        let mut starts = fetching::starts_with_windows();
        if turn(ui, "Start with Windows", "It waits near the clock and goes on with your downloads.", &mut starts) {
            fetching::set_starts_with_windows(starts);
        }
        turn(ui, "Tell me when a download is finished", "", &mut s.notices);
        turn(ui, "Watch for copied links", "When you copy the link of a file in another program, it asks whether to download it.", &mut s.watch);
        let note = "Windows opens its settings. Choose Power Downloads there for magnet links and torrent files.";
        ui::setting(ui, None, "Open magnet links and torrent files with this program", note, 110.0, |ui| {
            if ui::secondary(ui, "Choose").clicked() {
                let _ = win::shell_open("ms-settings:defaultapps?registeredAppMachine=Power%20Downloads");
            }
        });
    }

    fn folders(&mut self, ui: &mut Ui, view: &View) {
        self.group(ui, "Folders");
        let s = &mut self.draft;
        let now = s.folder.clone().or_else(|| Some(view.folder.clone()));
        if let Some(new) = folder(ui, "Where files are saved", "", now.as_ref(), "", s.folder.is_some()) {
            s.folder = new;
        }
        turn(ui, "A folder for each kind of file", "Videos, music, documents, programs and archives apart.", &mut s.by_kind);
        let note = "Files lie there until they are complete. Best on the same drive, or each is copied at the end.";
        if let Some(new) = folder(ui, "Another folder for unfinished files", note, s.aside.as_ref(), "Beside the finished ones", s.aside.is_some()) {
            s.aside = new;
        }
    }

    fn connections(&mut self, ui: &mut Ui) {
        self.group(ui, "Connections");
        let s = &mut self.draft;
        number(ui, "Connections for a file", "More can be faster. Some sites allow only a few, and then fewer are used.", &mut s.connections, 1..=16, "", 0.05);
        number(ui, "Downloads at once", "The others wait for their turn.", &mut s.at_once, 1..=20, "", 0.05);
        number(ui, "Tries after a lost connection", "After that it is tried again every minute.", &mut s.tries, 1..=50, "", 0.05);
        ui::setting(ui, None, "Proxy", "For example socks5://address:port or http://address:port. Torrents use only SOCKS5.", 270.0, |ui| {
            if entry(ui, &mut self.proxy, "None") {
                let text = self.proxy.trim().to_owned();
                let good = text.is_empty() || ["http://", "https://", "socks5://", "socks5h://"].iter().any(|b| text.starts_with(b) && text.len() > b.len());
                self.wrong = (!good).then_some("This is no address of a proxy. It should begin with http:// or socks5://");
                if good {
                    s.proxy = text;
                }
            }
        });
        if let Some(wrong) = self.wrong {
            ui::notice(ui, Status::Warn, wrong);
        }
    }

    fn speed(&mut self, ui: &mut Ui) {
        self.group(ui, "Speed");
        let s = &mut self.draft;
        const MOST: u64 = 10_000_000;
        number(ui, "Most for downloading", "For all downloads together. 0 is no limit.", &mut s.down, 0..=MOST, "KB/s", 16.0);
        number(ui, "Most for uploading", "0 is no limit. A small limit keeps the internet quick for everything else.", &mut s.up, 0..=MOST, "KB/s", 16.0);
        turn(ui, "Other limits at some hours", "For example slower while you work.", &mut s.slow.on);
        if s.slow.on {
            hours(ui, &mut s.slow);
            number(ui, "Downloading at these hours", "", &mut s.slow_down, 0..=MOST, "KB/s", 16.0);
            number(ui, "Uploading at these hours", "", &mut s.slow_up, 0..=MOST, "KB/s", 16.0);
        }
    }

    fn torrents(&mut self, ui: &mut Ui) {
        self.group(ui, "Torrents");
        let s = &mut self.draft;
        turn(ui, "Let others connect to this computer", "It finds more people. Windows may ask once whether to allow it. The players never do this.", &mut s.listen);
        if s.listen {
            let open = crate::media::torrent::shelf().port();
            let note = open.map_or_else(|| "0 takes any port that is free.".to_owned(), |port| format!("0 takes any port that is free. Now it is {port}."));
            ui::setting(ui, None, "Port", &note, 190.0, |ui| {
                ui.add_sized(vec2(84.0, 30.0), DragValue::new(&mut s.port).range(0..=65535).update_while_editing(false));
            });
            turn(ui, "Open the port in the router", "Asks the router by itself, if it knows how (UPnP).", &mut s.router);
        }
        turn(ui, "Find people without a tracker (DHT)", "Magnet links often need it.", &mut s.dht);
        turn(ui, "Find people in the home network", "", &mut s.local);
        number(ui, "People for a torrent at most", "", &mut s.peers, 5..=500, "", 1.0);
        ui::setting(ui, None, "List of blocked addresses", "The web address of a list. None is needed.", 270.0, |ui| {
            if entry(ui, &mut self.blocklist, "None") {
                let text = self.blocklist.trim();
                if text.is_empty() || crate::media::links::is_web(text) {
                    s.blocklist = text.to_owned();
                }
            }
        });
        self.group(ui, "Uploading");
        let s = &mut self.draft;
        turn(ui, "Upload after a torrent is finished", "People can only download a torrent because others send it. It ends at the first of the two below.", &mut s.seed);
        if s.seed {
            number(ui, "Until this ratio", "1 means that as much was sent as the torrent is large. 0 is without.", &mut s.ratio, 0.0..=100.0, "", 0.05);
            number(ui, "Or for so many hours", "0 is without.", &mut s.hours, 0..=8760, "", 0.2);
        }
    }

    fn browser(&mut self, ui: &mut Ui) {
        self.group(ui, "Browser");
        let note = "It hands over what you download in the browser, with your sign-in to the site. The site's cookies go only to this program, and from there only to that site.";
        for (kind, name, note) in [
            (browser::Kind::Chrome, "Extension for Chrome, Edge and Brave", note),
            (browser::Kind::Firefox, "Extension for Firefox", "The same for Firefox. Until Mozilla has signed it, Firefox forgets it when it closes."),
        ] {
            ui::setting(ui, None, name, note, 130.0, |ui| {
                if ui.push_id(name, |ui| ui::secondary(ui, "Show the steps").clicked()).inner {
                    self.trouble = browser::set_up().err();
                    self.steps = self.trouble.is_none().then_some(kind);
                }
            });
        }
        if let Some(why) = &self.trouble {
            ui::notice(ui, Status::Fail, why);
        }
        if let Some(kind) = self.steps {
            let folder = browser::folder(kind);
            ui::panel(ui, |ui| {
                let firefox = kind == browser::Kind::Firefox;
                ui::paragraph(ui, if firefox { "Firefox needs this again after each start, until Mozilla has signed the extension." } else { "Browsers let only you add an extension that is not from their store. It takes a minute, once." });
                ui.add_space(4.0);
                if firefox {
                    step(ui, 1, "In Firefox, paste this in the address bar:", "about:debugging#/runtime/this-firefox");
                    step(ui, 2, "Press Load Temporary Add-on, and choose this file:", &folder.join("manifest.json").to_string_lossy());
                } else {
                    step(ui, 1, "In the browser, paste this in the address bar:", "chrome://extensions");
                    step(ui, 2, "Turn on Developer mode on that page.", "");
                    step(ui, 3, "Press Load unpacked, and choose this folder:", &folder.to_string_lossy());
                }
                ui::small(ui, "Leave the folder where it is. The button of the extension then shows whether it is connected.");
            });
        }
        turn(ui, "Ask before a download from the browser", "Shows the file and its folder first. Without it, files begin at once.", &mut self.draft.ask);
    }

    fn queue(&mut self, ui: &mut Ui) {
        self.group(ui, "Queue");
        let s = &mut self.draft;
        turn(ui, "Download only at some hours", "The queue rests outside of them.", &mut s.queue.on);
        if s.queue.on {
            hours(ui, &mut s.queue);
        }
        ui::setting(ui, None, "When everything is downloaded", "You have a minute to stop it.", 330.0, |ui| {
            const ALL: [Then; 3] = [Then::Nothing, Then::Sleep, Then::ShutDown];
            let mut at = ALL.iter().position(|t| *t == s.then).unwrap_or(0);
            if ui::choice(ui, &["Do nothing", "Sleep", "Shut down"], &mut at) {
                s.then = ALL[at];
            }
        });
    }
}

/// A step to take in the browser, with what is to be pasted there.
fn step(ui: &mut Ui, n: usize, text: &str, paste: &str) {
    let p = ui::c();
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::hover());
        ui.painter().circle_filled(rect.center(), 11.0, p.accent);
        ui::centered(ui, rect.center(), &n.to_string(), 13.0, true, p.on_accent);
        ui::text(ui, text, 14.0, false, p.ink);
    });
    if paste.is_empty() {
        return;
    }
    ui.horizontal(|ui| {
        ui.add_space(34.0);
        if ui::secondary(ui, "Copy").clicked() {
            win::copy_text(paste);
        }
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
        fluent::line(ui, rect.with_min_y(rect.top() + 6.0), &Words::Name(i18n::whole(paste)), 13.0, false, p.muted);
    });
}

/// A field that counts once the user leaves it.
fn entry(ui: &mut Ui, text: &mut String, hint: &str) -> bool {
    let field = TextEdit::singleline(text).hint_text(tr(hint)).margin(Margin::symmetric(8, 7)).desired_width(240.0);
    ui.add(field).lost_focus()
}
