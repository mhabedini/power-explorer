//! Free up space, an app of the launcher: pick a drive, watch the search for its biggest files and for files that are on
//! it more than once, choose what goes to the Recycle Bin.
//! Not a check: it has no result and is not in the report.

use super::{Command, Cx, small};
use crate::files::{self, BigFile, Check, Find, Found, Group, Live, Options, Stage, Volume, size_text};
use crate::icons::{self, Icon};
use crate::job::Job;
use crate::model::Status;
use crate::{ui, win};
use eframe::egui::{Color32, Sense, Ui, Vec2, vec2};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

const SMALLEST: [(&str, u64); 3] = [("100 KB", 100 << 10), ("1 MB", 1 << 20), ("10 MB", 10 << 20)];
/// Rows shown at first, and added by each "Show more".
const PAGE: usize = 40;
const FIND: [(&str, Find); 3] =
    [("Biggest and repeated", Find::Both), ("Biggest only", Find::Big), ("Repeated only", Find::Repeated)];
/// The ways to find repeated files: step by step, then each check on its own.
const WAYS: [(&str, &str); 5] = [
    (
        "Step by step",
        "Starts with name and size, which takes seconds. After each step you see what it found, and choose to delete files, stop there, or go on to a surer check.",
    ),
    (
        "Name and size",
        "Seconds, and no file is read. Misses copies with another name, and can pair different files that share a name and size, like two edits of one document.",
    ),
    (
        "Start and end",
        "Minutes. Reads the first and last 4 KB of files of the same size, so renamed copies are found too. Files that differ only in the middle, like an edited video or a disk image, can look alike.",
    ),
    (
        "Spot checks",
        "Also reads 16 pieces spread over each file that looks alike. Wrong only in rare cases, such as a small change that falls between the pieces.",
    ),
    (
        "Every byte",
        "Reads the whole of each file that looks alike, so a match is proof. On a big hard disk it can take an hour.",
    ),
];

/// What a set found by a check means.
fn sureness(check: Check) -> &'static str {
    match check {
        Check::Names => "These files share a name and size. They are likely copies, but nothing was read to prove it.",
        Check::Ends => "These files share their size and their first and last 4 KB. Most are copies, but files that differ only in the middle can look alike.",
        Check::Spots => "These files also match in 16 pieces spread over each. They are almost surely copies.",
        Check::Bytes => "Every byte of these files was compared, so they are exact copies.",
    }
}

/// A few words on how sure a set is, beside its heading.
fn tag(check: Check) -> &'static str {
    match check {
        Check::Names => "Likely, by name and size",
        Check::Ends => "Likely, by start and end",
        Check::Spots => "Almost sure, by spot checks",
        Check::Bytes => "Exact copies",
    }
}

struct Search {
    volume: Volume,
    find: Find,
    job: Option<Job<Live, Found>>,
    live: Live,
    found: Option<Found>,
    /// The checks this search goes through, for the steps shown while it runs.
    plan: Vec<Check>,
    /// Pauses after each check, for the user to go on or not.
    stepwise: bool,
    /// The user stopped going on.
    settled: bool,
}

type Deleting = Job<(), (Vec<(String, u64)>, Result<(), String>)>;

pub struct Files {
    volumes: Vec<Volume>,
    smallest: usize,
    /// Index in [`FIND`] and [`WAYS`].
    find: usize,
    way: usize,
    search: Option<Search>,
    /// The sets of copies so far, the most room first, and which set each path is in.
    groups: Vec<Arc<Group>>,
    group_of: HashMap<String, usize>,
    /// Tells when the sets change.
    groups_print: usize,
    /// 0 for the biggest files, 1 for the repeated ones.
    view: usize,
    chosen: BTreeSet<String>,
    /// Moved to the Recycle Bin.
    gone: HashSet<String>,
    asking: bool,
    deleting: Option<Deleting>,
    message: Option<(Status, String)>,
    shown_big: usize,
    shown_groups: usize,
}

impl Default for Files {
    fn default() -> Self {
        Self {
            volumes: Vec::new(),
            smallest: 1,
            find: 0,
            way: 0,
            search: None,
            groups: Vec::new(),
            group_of: HashMap::new(),
            groups_print: 0,
            view: 0,
            chosen: BTreeSet::new(),
            gone: HashSet::new(),
            asking: false,
            deleting: None,
            message: None,
            shown_big: PAGE,
            shown_groups: PAGE,
        }
    }
}

fn drive_name(v: &Volume) -> String {
    match (v.label.is_empty(), v.removable) {
        (false, _) => format!("{} ({}:)", v.label, v.letter),
        (true, true) => format!("USB drive ({}:)", v.letter),
        (true, false) => format!("Local disk ({}:)", v.letter),
    }
}

fn split(path: &str) -> (&str, &str) {
    match path.rfind('\\') {
        Some(at) => (&path[at + 1..], if at <= 2 { &path[..at + 1] } else { &path[..at] }),
        None => (path, ""),
    }
}

/// A drive with how full it is, and the button that searches it. True when that was clicked.
fn drive_card(ui: &mut Ui, v: &Volume, may: bool) -> bool {
    let mut note = format!("{}, {} free of {}", v.file_system, size_text(v.free), size_text(v.total));
    if v.windows {
        note = format!("{note}. Windows runs from it.");
    }
    ui::panel(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 14.0;
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::hover());
            icons::paint(ui, Icon::Storage, rect);
            let room = vec2(ui.available_width() - 130.0, 52.0);
            ui.allocate_ui_with_layout(room, ui::column(), |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui::strong(ui, &drive_name(v));
                small(ui, &note);
                ui::bar(ui, v.full(), fullness_color(v));
            });
            ui.with_layout(ui::from_far(), |ui| ui.add_enabled_ui(may, |ui| ui::primary(ui, "Search").clicked()).inner).inner
        })
        .inner
    })
}

/// Red when nearly full, as File Explorer shows it.
pub fn fullness_color(v: &Volume) -> Color32 {
    if v.full() > 0.9 { ui::c().fail } else { ui::c().accent }
}

/// 2968956 as "2,968,956".
fn count(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn files_word(n: usize) -> String {
    if n == 1 { "1 file".into() } else { format!("{} files", count(n as u64)) }
}

fn duration(seconds: f32) -> String {
    if seconds < 1.5 {
        "1 second".to_owned()
    } else if seconds < 90.0 {
        format!("{seconds:.0} seconds")
    } else {
        format!("{:.0} minutes", seconds / 60.0)
    }
}

impl Files {
    /// A line for its tile in the launcher.
    pub fn status(&self) -> Option<String> {
        let search = self.search.as_ref()?;
        let drive = drive_name(&search.volume);
        Some(if self.running() { format!("Searching {drive}") } else { format!("Last search: {drive}") })
    }

    /// What the copies found so far take beyond one of each, and how many sets there are.
    pub fn extra(&self) -> Option<(u64, usize)> {
        let sets: Vec<_> = self.groups.iter().filter(|g| self.left_of(g).len() > 1).collect();
        let bytes = sets.iter().map(|g| g.size * (self.left_of(g).len() as u64 - 1)).sum();
        (!sets.is_empty()).then_some((bytes, sets.len()))
    }

    pub fn enter(&mut self) {
        if !self.running() {
            self.volumes = files::volumes();
        }
    }

    pub fn running(&self) -> bool {
        self.search.as_ref().is_some_and(|s| s.job.is_some())
    }

    /// For the picture tour: search the Windows drive, and once it is done, show the copies and choose the extra ones.
    pub fn tour_step(&mut self) {
        if self.search.is_none() {
            if let Some(v) = self.volumes.iter().find(|v| v.windows).cloned() {
                self.start(v);
            }
        } else {
            self.view = 1;
            self.choose_extra_copies();
        }
    }

    fn start(&mut self, volume: Volume) {
        let find = FIND[self.find].1;
        let options = Options { smallest: SMALLEST[self.smallest].1, protect: true, find };
        let stepwise = find != Find::Big && self.way == 0;
        let plan = match find {
            Find::Big => Vec::new(),
            _ if stepwise => Check::ALL.to_vec(),
            // A check past the start and end reads only what that one left alike.
            _ => match Check::ALL[self.way - 1] {
                c if c <= Check::Ends => vec![c],
                c => vec![Check::Ends, c],
            },
        };
        let first = if stepwise { vec![Check::Names] } else { plan.clone() };
        let job = files::start(volume.root(), options, first);
        let (volumes, smallest, way) = (std::mem::take(&mut self.volumes), self.smallest, self.way);
        *self = Self { volumes, smallest, find: self.find, way, ..Self::default() };
        let live = Live::default();
        self.search = Some(Search { volume, find, job: Some(job), live, found: None, plan, stepwise, settled: false });
    }

    /// The next, surer check, on what the last one left alike.
    fn go_on(&mut self) {
        let Some(search) = &mut self.search else { return };
        let Some(found) = &mut search.found else { return };
        let (Some(carry), Some(next)) = (found.carry.take(), found.next.clone()) else { return };
        search.job = Some(files::resume(carry, vec![next.check], self.gone.clone()));
        search.live = Live::default();
        self.message = None;
    }

    /// The biggest files and the sets of copies as they stand.
    fn latest(&self) -> Option<(&[BigFile], &[Arc<Group>])> {
        let s = self.search.as_ref()?;
        Some(match (&s.job, &s.found) {
            // A check that goes on from the last one has not said anything yet.
            (Some(_), Some(f)) if s.live.files == 0 => (&f.big, &f.groups),
            (None, Some(f)) => (&f.big, &f.groups),
            _ => (&s.live.big, &s.live.groups),
        })
    }

    /// Background work, also while another page is open.
    pub fn tick(&mut self) {
        if let Some(search) = &mut self.search
            && let Some(job) = &search.job
        {
            search.live = job.live();
            if let Some(result) = job.poll() {
                search.job = None;
                match result {
                    Ok(found) => search.found = Some(found),
                    Err(e) => self.message = Some((Status::Fail, e.into())),
                }
            }
        }
        if let Some((_, latest)) = self.latest() {
            let print = latest.iter().fold(latest.len(), |a, g| a.wrapping_mul(31).wrapping_add(Arc::as_ptr(g) as usize));
            if print != self.groups_print {
                let mut groups = latest.to_vec();
                groups.sort_by_key(|g| std::cmp::Reverse(g.extra()));
                self.group_of = groups.iter().enumerate().flat_map(|(i, g)| g.paths.iter().map(move |p| (p.clone(), i))).collect();
                self.groups = groups;
                self.groups_print = print;
                self.tidy_choice();
            }
        }
        if let Some(job) = &self.deleting
            && let Some(result) = job.poll()
        {
            self.deleting = None;
            self.asking = false;
            match result {
                Ok((asked, outcome)) => self.deleted(asked, outcome),
                Err(e) => self.message = Some((Status::Fail, e.into())),
            }
        }
    }

    fn deleted(&mut self, asked: Vec<(String, u64)>, outcome: Result<(), String>) {
        let (mut moved, mut freed, mut left) = (0, 0, 0);
        for (path, size) in asked {
            if std::path::Path::new(&path).exists() {
                left += 1;
            } else {
                self.chosen.remove(&path);
                self.gone.insert(path);
                moved += 1;
                freed += size;
            }
        }
        self.message = Some(match (moved, left) {
            (0, _) => (Status::Warn, outcome.err().unwrap_or_else(|| "Nothing was moved.".into())),
            (_, 0) => (
                Status::Pass,
                format!("Moved {} to the Recycle Bin and freed {}. You can put them back from there.", files_word(moved), size_text(freed)),
            ),
            _ => (
                Status::Warn,
                format!("Moved {}, but {} could not be moved. They may be open in another program.", files_word(moved), files_word(left)),
            ),
        });
    }

    fn big(&self) -> Vec<&BigFile> {
        let Some((big, _)) = self.latest() else { return Vec::new() };
        big.iter().filter(|b| !self.gone.contains(&b.path)).collect()
    }

    /// After a surer check, a chosen file may be in no set any more, or in one with all its other
    /// files chosen too. Such a file is unchosen, so that one copy is always kept.
    fn tidy_choice(&mut self) {
        let big: HashSet<String> = self.big().iter().map(|b| b.path.clone()).collect();
        let group_of = &self.group_of;
        self.chosen.retain(|p| group_of.contains_key(p) || big.contains(p));
        for g in &self.groups {
            let mut left = self.left_of(g);
            if left.len() > 1 && left.iter().all(|p| self.chosen.contains(*p)) {
                left.sort_by_key(|p| (p.len(), *p));
                self.chosen.remove(left[0]);
            }
        }
    }

    /// The paths of a set that are still there.
    fn left_of<'a>(&self, g: &'a Group) -> Vec<&'a String> {
        g.paths.iter().filter(|p| !self.gone.contains(*p)).collect()
    }

    fn size_of(&self, path: &str) -> u64 {
        match self.group_of.get(path) {
            Some(&g) => self.groups[g].size,
            None => self.big().iter().find(|b| b.path == path).map_or(0, |b| b.size),
        }
    }

    /// A copy may be chosen while another copy of it stays unchosen: one is always kept.
    fn may_choose(&self, path: &str) -> bool {
        if self.chosen.contains(path) {
            return true;
        }
        let Some(&g) = self.group_of.get(path) else { return true };
        self.left_of(&self.groups[g]).iter().any(|p| *p != path && !self.chosen.contains(*p))
    }

    /// Chooses every copy but one in each set: the one with the shortest path, where the
    /// original usually is.
    fn choose_extra_copies(&mut self) {
        for g in &self.groups {
            let mut left = self.left_of(g);
            if left.len() < 2 {
                continue;
            }
            left.sort_by_key(|p| (p.len(), *p));
            self.chosen.remove(left[0]);
            self.chosen.extend(left[1..].iter().map(|p| (*p).clone()));
        }
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx) {
        ui::title_with(
            ui,
            Some(Icon::AppSpace),
            "Free up space",
            "Finds the biggest files on a drive, and files that are on it more than once. It only reads, and lets other programs go first.",
        );
        if let Some((status, text)) = &self.message {
            ui::notice(ui, *status, text);
        }
        if self.search.is_none() {
            return self.choose(ui, cx);
        }
        if self.running() {
            ui.ctx().request_repaint_after(Duration::from_millis(150));
            self.progress(ui);
        } else {
            self.summary(ui, cx);
        }
        self.results(ui);
    }

    fn choose(&mut self, ui: &mut Ui, cx: &mut Cx) {
        ui.spacing_mut().item_spacing.y = 4.0;
        ui::section(ui, "Choose a drive");
        if self.volumes.is_empty() {
            small(ui, "No drive with files was found.");
        }
        let mut start = None;
        for v in &self.volumes {
            if drive_card(ui, v, cx.busy.is_none()) {
                start = Some(v.clone());
            }
        }
        if let Some(other) = cx.busy {
            small(ui, &format!("Waiting for {} to finish.", other.name()));
        }
        ui.add_space(4.0);
        small(ui, "Nothing is written to the drive. A file is only deleted when you choose it, and then it goes to the Recycle Bin.");

        ui::section(ui, "What to look for");
        let kinds: Vec<&str> = FIND.iter().map(|(n, _)| *n).collect();
        ui::choice(ui, &kinds, &mut self.find);
        ui.add_space(2.0);
        match FIND[self.find].1 {
            Find::Big => small(ui, "Lists every file and shows the biggest. No file is opened, so it takes seconds to a few minutes."),
            Find::Both => small(ui, "The biggest files show as soon as every file is listed. Repeated files take longer, as much as the way chosen below needs."),
            Find::Repeated => {}
        }
        if FIND[self.find].1 != Find::Big {
            ui::section(ui, "How to find repeated files");
            small(ui, "Each way reads more than the one before it: it takes longer, and a match is surer.");
            for (i, (title, note)) in WAYS.iter().enumerate() {
                if ui::option(ui, self.way == i, title, note).clicked() {
                    self.way = i;
                }
            }
            ui.add_space(4.0);
            let names: Vec<&str> = SMALLEST.iter().map(|(n, _)| *n).collect();
            ui::setting(
                ui,
                Some(Icon::Settings),
                "Smallest file to compare",
                "Copies of small files take little room, and comparing them takes longer.",
                260.0,
                |ui| ui::choice(ui, &names, &mut self.smallest),
            );
        }
        if let Some(v) = start {
            self.start(v);
        }
    }

    fn progress(&mut self, ui: &mut Ui) {
        let Some(search) = &self.search else { return };
        let (live, volume) = (&search.live, &search.volume);
        let mut stop = false;
        ui::panel(ui, |ui| {
            ui.horizontal(|ui| {
                ui::text(ui, &format!("Searching {}", drive_name(volume)), 18.0, true, ui::c().ink);
                ui.with_layout(ui::from_far(), |ui| stop = ui::secondary(ui, "Stop").clicked());
            });
            ui.add_space(2.0);
            let steps: Vec<Stage> = std::iter::once(Stage::Listing).chain(search.plan.iter().map(|&c| Stage::Check(c))).collect();
            let at = steps.iter().position(|s| *s == live.stage).unwrap_or(0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 18.0;
                for (i, stage) in steps.iter().enumerate() {
                    let name = match stage {
                        Stage::Listing => "Listing every file",
                        Stage::Check(c) => c.doing(),
                    };
                    if i == at {
                        ui::working(ui, name);
                    } else {
                        ui::step(ui, i < at, name);
                    }
                }
            });
            let used = volume.total.saturating_sub(volume.free).max(1);
            let files_done = live.compared as f32 / live.to_compare.max(1) as f32;
            let (fraction, mut line) = match live.stage {
                // The drive's used space is the yardstick: the listing has seen this much of it.
                Stage::Listing => (
                    (live.bytes as f32 / used as f32).min(0.99),
                    format!("{} of {} of used space looked through", size_text(live.bytes), size_text(used)),
                ),
                // A spinning disk first learns where each file lies, so that it can read them in that order.
                Stage::Check(_) if live.locating => (
                    live.located as f32 / live.to_compare.max(1) as f32,
                    format!("Finding where {} of {} files of the same size lie on the disk", count(live.located), count(live.to_compare)),
                ),
                Stage::Check(Check::Names) => (files_done, format!("{} files of the same size matched by name", count(live.compared))),
                Stage::Check(Check::Ends) => (
                    files_done,
                    format!("{} of {} files of the same size compared", count(live.compared), count(live.to_compare)),
                ),
                Stage::Check(Check::Spots) => {
                    (files_done, format!("{} of {} files that look alike checked", count(live.compared), count(live.to_compare)))
                }
                Stage::Check(Check::Bytes) => (
                    live.read as f32 / live.to_read.max(1) as f32,
                    format!("{} of {} read", size_text(live.read), size_text(live.to_read)),
                ),
            };
            // Time left, from how far it got in the time so far.
            if let (Stage::Check(_), false, Some(since)) = (live.stage, live.locating, live.since) {
                let spent = since.elapsed().as_secs_f32();
                if fraction > 0.01 && spent > 3.0 {
                    let left = spent * (1.0 - fraction) / fraction;
                    let left = if left < 60.0 { "Less than a minute left".to_owned() } else { format!("About {} left", duration(left)) };
                    line = format!("{line}. {left}");
                }
            }
            let id = ui.scope_id().with(("files-bar", at, live.locating));
            let shown = ui.ctx().animate_value_with_time(id, fraction, 0.25);
            ui::bar(ui, shown, ui::c().accent);
            ui::label(ui, &line);
            let extra: u64 = live.groups.iter().map(|g| g.extra()).sum();
            let mut rows = vec![("Files listed", format!("{} files, {}", count(live.files), size_text(live.bytes)))];
            if search.find != Find::Big && !live.groups.is_empty() {
                rows.push(("Repeated so far", format!("{} sets, {} in extra copies", count(live.groups.len() as u64), size_text(extra))));
            }
            ui::rows(ui, rows);
        });
        if stop && let Some(job) = &search.job {
            job.stop();
        }
    }

    fn summary(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let Some(search) = &self.search else { return };
        let Some(found) = &search.found else {
            if ui::secondary(ui, "Choose another drive").clicked() {
                self.search = None;
                self.enter();
            }
            return;
        };
        let name = drive_name(&search.volume);
        if found.stopped {
            ui::notice(ui, Status::Warn, "Stopped early. What was found up to then is below.");
        } else {
            let text = format!(
                "Searched {} in {}: {} in {} folders, {}.",
                name,
                duration(found.seconds),
                files_word(found.files as usize),
                count(found.folders),
                size_text(found.bytes)
            );
            ui::notice(ui, Status::Pass, &text);
        }
        let waiting = search.stepwise && !search.settled && !found.stopped;
        if let (true, Some(check), Some(next)) = (waiting, found.check, found.next.clone()) {
            let (go, stop) = step_panel(ui, check, &next);
            if go {
                return self.go_on();
            }
            if stop && let Some(search) = &mut self.search {
                search.settled = true;
            }
            return;
        }
        let mut notes = Vec::new();
        if let Some(check) = found.check
            && !found.groups.is_empty()
        {
            notes.push(sureness(check).to_owned());
        }
        if found.spinning && found.check.is_some_and(|c| c > Check::Names) {
            notes.push("This is a spinning disk, so files were read one at a time, in the order they lie on it.".to_owned());
        }
        if found.closed_folders > 0 {
            notes.push(format!("{} folders could not be opened.", count(found.closed_folders)));
        }
        if found.unread > 0 {
            notes.push(format!("{} were in use by another program, so they were not compared.", files_word(found.unread as usize)));
        }
        if found.cloud_files > 0 {
            notes.push(format!("{} online-only files were left alone, so nothing was downloaded.", count(found.cloud_files)));
        }
        for note in &notes {
            small(ui, note);
        }
        let (volume, closed) = (search.volume.clone(), found.closed_folders > 0);
        ui.horizontal(|ui| {
            if ui::secondary(ui, "Search again").clicked() {
                self.start(volume);
            }
            if ui::secondary(ui, "Choose another drive").clicked() {
                self.search = None;
                self.enter();
            }
            if closed && !cx.admin && ui::secondary(ui, "Restart as administrator").clicked() {
                cx.commands.push(Command::RestartAsAdmin);
            }
        });
    }

    fn results(&mut self, ui: &mut Ui) {
        ui.add_space(8.0);
        if let Some(search) = &self.search {
            let v = &search.volume;
            ui::label(ui, &format!("{} free of {}", size_text(v.free), size_text(v.total)));
            ui::bar(ui, v.full(), fullness_color(v));
            ui.add_space(4.0);
        }
        let big = self.big();
        let groups: Vec<usize> = (0..self.groups.len()).filter(|&g| self.left_of(&self.groups[g]).len() > 1).collect();
        let big_name = format!("Biggest files ({})", big.len());
        let repeated_name = format!("Repeated files ({})", groups.len());
        let big: Vec<BigFile> = big.into_iter().cloned().collect();
        let find = self.search.as_ref().map_or(Find::Both, |s| s.find);
        match find {
            Find::Both => {
                ui::choice(ui, &[&big_name, &repeated_name], &mut self.view);
            }
            Find::Big => {
                ui::section(ui, &big_name);
                self.view = 0;
            }
            Find::Repeated => {
                ui::section(ui, &repeated_name);
                self.view = 1;
            }
        }
        ui.add_space(2.0);
        ui.spacing_mut().item_spacing.y = 4.0;
        if self.view == 0 {
            self.big_list(ui, &big);
        } else {
            self.repeated_list(ui, &groups);
        }
    }

    fn row(&mut self, ui: &mut Ui, path: &str, size: u64, protected: bool) {
        let (name, folder) = split(path);
        let on = self.chosen.contains(path);
        let allowed = self.may_choose(path);
        let (tick, why_not) = if protected {
            (None, "Part of Windows or a program, so it is not deleted from here.")
        } else {
            (Some((on, allowed)), "Every other copy is chosen. One copy is always kept.")
        };
        let done = ui::file_row(ui, tick, name, folder, &size_text(size), why_not);
        if done.toggled && !on {
            self.chosen.insert(path.to_owned());
        } else if done.toggled {
            self.chosen.remove(path);
        }
        if done.show
            && let Err(e) = crate::explorer::reveal(path)
        {
            self.message = Some((Status::Fail, e));
        }
    }

    fn big_list(&mut self, ui: &mut Ui, big: &[BigFile]) {
        if big.is_empty() {
            let text = if self.running() {
                "The biggest files show here as soon as every file is listed."
            } else {
                "No files were found."
            };
            small(ui, text);
            return;
        }
        small(ui, "Tick the files you no longer need. A lock means the file belongs to Windows or a program.");
        for b in big.iter().take(self.shown_big) {
            self.row(ui, &b.path, b.size, b.protected);
        }
        if big.len() > self.shown_big && ui::secondary(ui, "Show more").clicked() {
            self.shown_big += PAGE;
        }
    }

    fn repeated_list(&mut self, ui: &mut Ui, groups: &[usize]) {
        if groups.is_empty() {
            if self.running() {
                small(ui, "Repeated files show here as soon as they are found.");
            } else {
                ui::notice(ui, Status::Pass, "No repeated files of this size were found.");
            }
            return;
        }
        let extra: u64 = groups.iter().map(|&g| self.groups[g].size * (self.left_of(&self.groups[g]).len() as u64 - 1)).sum();
        let title = format!("Extra copies take {}", size_text(extra));
        let choose = ui::setting(
            ui,
            Some(Icon::Files),
            &title,
            "Chooses every copy but one in each set. The one with the shortest path is kept.",
            190.0,
            |ui| ui::secondary(ui, "Choose extra copies").clicked(),
        );
        if choose {
            self.choose_extra_copies();
        }
        for &g in groups.iter().take(self.shown_groups) {
            let group = self.groups[g].clone();
            let mut left: Vec<String> = self.left_of(&group).into_iter().cloned().collect();
            // The copy that "Choose extra copies" keeps comes first.
            left.sort_by_key(|p| (p.len(), p.clone()));
            ui.add_space(8.0);
            let heading = format!("{} copies of {}, {} extra", left.len(), size_text(group.size), size_text(group.size * (left.len() as u64 - 1)));
            ui.horizontal(|ui| {
                ui::text(ui, &heading, 13.0, true, ui::c().muted);
                let color = if group.check == Check::Bytes { ui::status_color(Status::Pass) } else { ui::c().muted };
                ui::text(ui, tag(group.check), 13.0, false, color);
            });
            for path in &left {
                self.row(ui, path, group.size, false);
            }
        }
        if groups.len() > self.shown_groups && ui::secondary(ui, "Show more").clicked() {
            self.shown_groups += PAGE;
        }
    }

    // --- The bar at the bottom, while files are chosen ---

    pub fn has_bar(&self) -> bool {
        !self.chosen.is_empty() || self.deleting.is_some()
    }

    pub fn bar(&mut self, ui: &mut Ui) {
        let total: u64 = self.chosen.iter().map(|p| self.size_of(p)).sum();
        let n = self.chosen.len();
        ui.horizontal(|ui| {
            if self.deleting.is_some() {
                ui::working(ui, "Moving to the Recycle Bin");
                return;
            }
            if self.asking {
                let no_bin = self.search.as_ref().is_some_and(|s| s.volume.removable);
                // Copies found by a check short of every byte may not be copies.
                let unproven = self.chosen.iter().filter(|p| self.group_of.get(*p).is_some_and(|&g| self.groups[g].check < Check::Bytes)).count();
                let (what, likely) = (files_word(n), count(unproven as u64));
                let text = match (no_bin, unproven > 0) {
                    (true, false) => format!("Delete {} ({})? This drive has no Recycle Bin, so Windows asks once more before deleting them for good.", what, size_text(total)),
                    (true, true) => format!("Delete {} ({}) for good? This drive has no Recycle Bin, and {} of them are likely copies, not proven ones.", what, size_text(total), likely),
                    (false, false) => format!("Move {} ({}) to the Recycle Bin? You can put them back from there.", what, size_text(total)),
                    (false, true) => format!("Move {} ({}) to the Recycle Bin? {} of them are likely copies, not proven ones.", what, size_text(total), likely),
                };
                ui::label(ui, &text);
                ui.with_layout(ui::from_far(), |ui| {
                    if ui::secondary(ui, "Cancel").clicked() {
                        self.asking = false;
                    }
                    if ui::primary(ui, "Move to Recycle Bin").clicked() {
                        self.delete();
                    }
                });
                return;
            }
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
            ui::badge(ui, rect.center(), 18.0, Status::Pass);
            ui::label(ui, &format!("{} chosen, {}", files_word(n), size_text(total)));
            if ui::quiet(ui, None, "Clear", "").clicked() {
                self.chosen.clear();
            }
            ui.with_layout(ui::from_far(), |ui| {
                if ui::primary(ui, &format!("Move to Recycle Bin ({})", size_text(total))).clicked() {
                    self.asking = true;
                }
            });
        });
    }

    fn delete(&mut self) {
        self.asking = false;
        let asked: Vec<(String, u64)> = self.chosen.iter().map(|p| (p.clone(), self.size_of(p))).collect();
        self.message = None;
        self.deleting = Some(Job::start(move |_| {
            let paths: Vec<String> = asked.iter().map(|(p, _)| p.clone()).collect();
            let outcome = win::recycle(&paths);
            (asked, outcome)
        }));
    }
}

/// After a step of a step-by-step search: what it found means, what the next one would read, and
/// whether to go on. Returns which button was clicked.
fn step_panel(ui: &mut Ui, check: Check, next: &files::Next) -> (bool, bool) {
    let n = Check::ALL.iter().position(|c| *c == check).unwrap_or(0) + 1;
    ui::panel(ui, |ui| {
        ui::text(ui, &format!("Step {} of {} done: {}", n, Check::ALL.len(), check.name()), 18.0, true, ui::c().ink);
        ui.add_space(2.0);
        ui::label(ui, sureness(check));
        ui.add_space(6.0);
        let what = match next.check {
            Check::Names | Check::Ends => format!("Next, {}: reads the first and last 4 KB of {}.", next.check.name(), files_word(next.files as usize)),
            Check::Spots => format!("Next, {}: reads 16 pieces of each of {}, {} in all.", next.check.name(), files_word(next.files as usize), size_text(next.bytes)),
            Check::Bytes => format!("Next, {}: reads all of {}, {} in all.", next.check.name(), files_word(next.files as usize), size_text(next.bytes)),
        };
        ui::strong(ui, &what);
        let time = if next.seconds < 60.0 {
            "It should take less than a minute.".to_owned()
        } else {
            format!("It should take about {}.", duration(next.seconds))
        };
        small(ui, &time);
        small(ui, "You can tick files below and move them to the Recycle Bin now, before going on or after.");
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let go = ui::primary(ui, &format!("Go on: {}", next.check.name())).clicked();
            let stop = ui::secondary(ui, "Stop here").clicked();
            (go, stop)
        })
        .inner
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_copy_is_always_kept() {
        let mut f = Files::default();
        let g = Arc::new(Group { size: 10, paths: vec![r"C:\a\x".into(), r"C:\b\long\x".into(), r"C:\c\x".into()], check: Check::Bytes });
        f.groups = vec![g];
        f.group_of = f.groups[0].paths.iter().map(|p| (p.clone(), 0)).collect();
        f.choose_extra_copies();
        assert_eq!(f.chosen.len(), 2);
        assert!(!f.chosen.contains(r"C:\a\x"));
        assert!(!f.may_choose(r"C:\a\x"));
        f.chosen.remove(r"C:\c\x");
        assert!(f.may_choose(r"C:\a\x"));
    }

    #[test]
    #[ignore = "puts two small files in the Recycle Bin"]
    fn chosen_files_go_to_the_recycle_bin() {
        let folder = crate::scratch::Scratch::new("recycle");
        let paths: Vec<String> = (0..2)
            .map(|i| {
                let path = folder.join(format!("toolbox-recycle-{i}.txt"));
                std::fs::write(&path, "Power Explorer test file, safe to delete").unwrap();
                path.to_string_lossy().into_owned()
            })
            .collect();
        // From another thread, as the page does it.
        let asked = paths.clone();
        let outcome = Job::<(), _>::start(move |_| win::recycle(&asked)).wait().unwrap();
        assert_eq!(outcome, Ok(()));
        assert!(paths.iter().all(|p| !std::path::Path::new(p).exists()));
    }

    #[test]
    fn names_and_counts_read_well() {
        assert_eq!(split(r"C:\pagefile.sys"), ("pagefile.sys", r"C:\"));
        assert_eq!(split(r"C:\Users\me\a.iso"), ("a.iso", r"C:\Users\me"));
        assert_eq!(count(2968956), "2,968,956");
        assert_eq!(count(12), "12");
    }
}
