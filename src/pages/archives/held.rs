//! Files that were taken out of an archive for a moment: to look at them, to open them, or to drag
//! them somewhere. They lie in a folder of ours, which goes again when the archive is closed.

use super::look::Look;
use super::tree::Node;
use crate::archives::queue::desk;
use crate::archives::settings::kept;
use crate::archives::unpack::Order;
use crate::archives::worker::{Outcome, Run, Task};
use crate::archives::{Answer, Keys, Question, Same, Trouble, names};
use crate::fluent;
use crate::{ui, win};
use eframe::egui::{self, ColorImage, Rect, ScrollArea, TextureHandle, TextureOptions, Ui, vec2};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Then {
    Open,
    /// Hands them to Windows, as long as the mouse is held down.
    Drag,
    /// Shows an archive that is in the archive.
    Inside,
}

struct Work {
    run: Run,
    then: Then,
    archive: PathBuf,
    items: Vec<u32>,
    files: Vec<PathBuf>,
    first: (String, String),
}

/// One that was opened with its program, and may come back changed.
#[derive(Clone)]
pub struct File {
    pub name: String,
    /// Its path in the archive.
    pub raw: String,
    pub file: PathBuf,
    archive: PathBuf,
    time: Option<SystemTime>,
    changed: bool,
}

/// What became of a piece of work.
#[derive(Default)]
pub struct Done {
    pub password: Option<String>,
    pub trouble: Option<Trouble>,
    pub inside: Option<PathBuf>,
    pub let_go: bool,
}

type Read = Arc<Mutex<Option<Result<Seen, &'static str>>>>;

enum Seen {
    Text(String),
    Picture(ColorImage),
}

enum View {
    /// Not begun yet, as the user may only pass by.
    Soon(Instant),
    Coming(Run, PathBuf),
    Reading(Read),
    Text(String),
    Picture(TextureHandle),
    Not(&'static str),
}

struct Preview {
    archive: PathBuf,
    raw: String,
    view: View,
}

#[derive(Default)]
pub struct Held {
    /// The preview is shown.
    pub side: bool,
    pub scroll_to: Option<usize>,
    /// They were not ready before the mouse was let go of.
    pub again: bool,
    work: Option<Work>,
    /// What was dragged last, so that the next time is at once.
    ready: Option<(PathBuf, Vec<u32>, Vec<PathBuf>)>,
    opened: Vec<File>,
    looked: Option<Instant>,
    preview: Option<Preview>,
    folders: Vec<PathBuf>,
    /// The mouse was let go of while Windows had it.
    just_given: bool,
}

/// A new folder of ours.
fn new_folder() -> PathBuf {
    static SWEPT: OnceLock<()> = OnceLock::new();
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let home = kept().aside();
    SWEPT.get_or_init(|| {
        let home = home.clone();
        std::thread::spawn(move || sweep(&home));
    });
    home.join(format!("{}-{}", std::process::id(), NEXT.fetch_add(1, Relaxed)))
}

/// Deletes what earlier windows left. Not at once, as something may be open still.
fn sweep(home: &Path) {
    const DAY: Duration = Duration::from_secs(24 * 3600);
    for entry in std::fs::read_dir(home).into_iter().flatten().flatten() {
        let old = entry.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|age| age > DAY));
        let ours = entry.file_name().to_string_lossy().split_once('-').is_some_and(|(id, n)| id.parse().is_ok_and(|id: u32| id != std::process::id()) && n.parse::<u32>().is_ok());
        if old && ours {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

fn mouse_is_down() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SWAPBUTTON};
    // The buttons may have changed places.
    unsafe { GetAsyncKeyState(if GetSystemMetrics(SM_SWAPBUTTON) != 0 { VK_RBUTTON.0 } else { VK_LBUTTON.0 } as i32) < 0 }
}

/// Where a file of the archive comes to lie, when `base` is the top.
fn place(folder: &Path, base: &str, raw: &str) -> Option<PathBuf> {
    let rest = raw.strip_prefix(base).unwrap_or(raw);
    Some(folder.join(names::clean(rest)?.0))
}

fn order(archive: &Path, to: &Path, items: Vec<u32>, base: &str, password: Option<String>) -> Task {
    let keys = Keys { given: password, saved: kept().passwords() };
    Task::Unpack(Order { archive: archive.into(), to: to.into(), items: Some(items), base: base.into(), own_folder: false, same: Same::Replace, keep_damaged: false, keys })
}

impl Held {
    #[allow(clippy::too_many_arguments)]
    pub fn fetch(&mut self, ctx: &egui::Context, archive: &Path, items: Vec<u32>, base: &str, picked: &[Node], password: Option<String>, then: Then) {
        self.again = false;
        let Some(first) = picked.first() else { return };
        let known = self.ready.as_ref().filter(|(a, i, files)| a == archive && *i == items && files.iter().all(|f| f.exists()));
        if let Some((_, _, files)) = known.filter(|_| then == Then::Drag) {
            if let Some(window) = win::owner() {
                crate::island::drop::give(window, files);
                self.just_given = true;
            }
            return;
        }
        // One that is open already is shown again, with what the user did to it.
        if then == Then::Open
            && let Some(file) = self.opened.iter().find(|f| f.archive == archive && f.raw == first.raw && f.file.exists())
        {
            return start(file.file.clone());
        }
        let folder = new_folder();
        let files: Vec<PathBuf> = picked.iter().filter_map(|n| place(&folder, base, &n.raw)).collect();
        let wake = ctx.clone();
        let run = Run::start(&order(archive, &folder, items.clone(), base, password), move || wake.request_repaint());
        self.folders.push(folder);
        self.work = Some(Work { run, then, archive: archive.into(), items, files, first: (first.name.clone(), first.raw.clone()) });
    }

    pub fn stop(&mut self) {
        self.work = None;
    }

    /// How far the work is, once it takes long enough to be said.
    pub fn share(&self) -> Option<f32> {
        let live = self.work.as_ref()?.run.live();
        Some(if live.all > 0 { (live.done as f64 / live.all as f64) as f32 } else { 0.0 })
    }

    pub fn question(&self) -> Option<Question> {
        self.work.as_ref()?.run.live().question
    }

    pub fn answer(&self, answer: Answer) {
        if let Some(work) = &self.work {
            work.run.answer(answer);
        }
    }

    /// Goes on with what is ready.
    pub fn look(&mut self, ctx: &egui::Context, archive: Option<&Path>) -> Option<Done> {
        self.mind_opened(archive);
        if std::mem::take(&mut self.just_given) {
            return Some(Done { let_go: true, ..Done::default() });
        }
        let outcome = self.work.as_ref()?.run.live().outcome?;
        let work = self.work.take()?;
        ctx.request_repaint();
        let report = match outcome {
            Ok(Outcome::Report(report)) => report,
            Ok(_) | Err(Trouble::Stopped | Trouble::NeedsPassword) => return None,
            Err(trouble) => return Some(Done { trouble: Some(trouble), ..Done::default() }),
        };
        let mut done = Done { password: report.password, trouble: report.bad.first().map(|(_, t)| t.clone()), ..Done::default() };
        let files: Vec<PathBuf> = work.files.into_iter().filter(|f| f.exists()).collect();
        let Some(file) = files.first().cloned() else {
            done.trouble.get_or_insert(Trouble::Gone);
            return Some(done);
        };
        if done.trouble.is_some() {
            return Some(done);
        }
        match work.then {
            Then::Open => {
                let time = time_of(&file);
                self.opened.push(File { name: work.first.0, raw: work.first.1, file: file.clone(), archive: work.archive, time, changed: false });
                start(file);
            }
            Then::Inside => done.inside = Some(file),
            Then::Drag => {
                self.ready = Some((work.archive, work.items, files.clone()));
                match win::owner().filter(|_| mouse_is_down()) {
                    Some(window) => {
                        crate::island::drop::give(window, &files);
                        done.let_go = true;
                    }
                    None => self.again = true,
                }
            }
        }
        Some(done)
    }

    /// Notices when a file was saved by its program.
    fn mind_opened(&mut self, archive: Option<&Path>) {
        if self.opened.is_empty() || self.looked.is_some_and(|l| l.elapsed() < Duration::from_secs(1)) {
            return;
        }
        self.looked = Some(Instant::now());
        for file in self.opened.iter_mut().filter(|f| Some(f.archive.as_path()) == archive) {
            let time = time_of(&file.file);
            if time.is_some() && time != file.time {
                (file.time, file.changed) = (time, true);
            }
        }
    }

    pub fn changed(&self) -> Option<File> {
        self.opened.iter().find(|f| f.changed).cloned()
    }

    pub fn forget_change(&mut self) {
        if let Some(file) = self.opened.iter_mut().find(|f| f.changed) {
            file.changed = false;
        }
    }

    pub fn owns(&self, path: &Path) -> bool {
        path.starts_with(kept().aside())
    }

    /// The archive is closed.
    pub fn clear(&mut self) {
        (self.work, self.ready, self.preview, self.again) = (None, None, None, false);
        // What was changed and not put back stays for a day.
        let keep: Vec<PathBuf> = self.opened.iter().filter(|f| f.changed).map(|f| f.file.clone()).collect();
        self.opened.clear();
        let folders = std::mem::take(&mut self.folders);
        // One of them may just be on its way into the archive, or be the archive that opens now.
        if desk().has_open() > 0 || folders.is_empty() {
            return;
        }
        let folders: Vec<PathBuf> = folders.into_iter().filter(|f| !keep.iter().any(|k| k.starts_with(f))).collect();
        std::thread::spawn(move || {
            for folder in folders {
                let _ = std::fs::remove_dir_all(folder);
            }
        });
    }

    /// The archive that opens next lies in one of the folders.
    pub fn spare(&mut self, path: &Path) {
        self.folders.retain(|f| !path.starts_with(f));
    }

    // --- The preview ---

    #[allow(clippy::too_many_arguments)]
    pub fn preview(&mut self, ui: &mut Ui, rect: Rect, node: &Node, look: Look, index: u32, archive: &Path, base: &str, password: Option<String>) {
        const PICTURE: u64 = 64 << 20;
        const TEXT: u64 = 8 << 20;
        // What has no known ending may be a text, too.
        const UNKNOWN: u64 = 256 << 10;
        // Of a PDF or a comic the first page, and of a book its cover.
        let is_seen = look == Look::Picture || crate::viewer::is_paper(&node.name) || crate::viewer::is_novel(&node.name) || crate::viewer::is_font(&node.name) || crate::viewer::is_model(&node.name);
        let p = ui::c();
        if !self.preview.as_ref().is_some_and(|v| v.archive == archive && v.raw == node.raw) {
            let most = match look {
                _ if is_seen => PICTURE,

                Look::Text => TEXT,
                Look::Else(crate::downloads::Kind::Other) => UNKNOWN,
                Look::Else(_) | Look::Picture => 0,
            };
            let view = match () {
                _ if node.size == 0 => View::Not("The file is empty."),
                _ if most == 0 || node.size > most && most == UNKNOWN => View::Not(""),
                _ if node.size > most => View::Not("It is too large to be shown here."),
                _ => View::Soon(Instant::now()),
            };
            self.preview = Some(Preview { archive: archive.into(), raw: node.raw.clone(), view });
        }
        let Some(preview) = &mut self.preview else { return };
        let ctx = ui.ctx().clone();
        match &mut preview.view {
            View::Soon(since) => {
                const WAIT: Duration = Duration::from_millis(180);
                if since.elapsed() >= WAIT {
                    let folder = new_folder();
                    let file = place(&folder, base, &node.raw).unwrap_or_default();
                    let wake = ctx.clone();
                    let run = Run::start(&order(archive, &folder, vec![index], base, password), move || wake.request_repaint());
                    self.folders.push(folder);
                    preview.view = View::Coming(run, file);
                }
                ctx.request_repaint_after(WAIT);
            }
            View::Coming(run, file) => {
                let live = run.live();
                if live.question.is_some() {
                    preview.view = View::Not("Open it to see it.");
                } else if let Some(outcome) = live.outcome {
                    preview.view = match outcome {
                        Ok(Outcome::Report(r)) if r.bad.is_empty() => View::Reading(read(&ctx, file.clone(), is_seen)),
                        _ => View::Not("It could not be unpacked."),
                    };
                    ctx.request_repaint();
                }
            }
            View::Reading(read) => {
                let seen = read.lock().unwrap_or_else(|e| e.into_inner()).take();
                match seen {
                    Some(Ok(Seen::Text(text))) => preview.view = View::Text(text),
                    Some(Ok(Seen::Picture(image))) => preview.view = View::Picture(ctx.load_texture("archive preview", image, TextureOptions::LINEAR)),
                    Some(Err(why)) => preview.view = View::Not(why),
                    None => {}
                }
            }
            _ => {}
        }
        match &preview.view {
            View::Soon(_) => {}
            View::Coming(..) | View::Reading(_) => ui::spinner_at(ui, rect.center(), 26.0),
            View::Not(why) => {
                ui::glyph(ui, rect.center() - vec2(0.0, 18.0), look.glyph(), 44.0, p.muted);
                ui::centered(ui, rect.center() + vec2(0.0, 26.0), why, 12.5, false, p.muted);
            }
            View::Picture(texture) => {
                let size = texture.resolution_vec2();
                let scale = (rect.width() / size.x).min(rect.height() / size.y).min(1.0);
                let at = Rect::from_center_size(rect.center(), size * scale);
                ui.painter().image(texture.id(), at, Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
            }
            View::Text(text) => {
                ui.painter().rect_filled(rect, 5.0, p.ground);
                fluent::within(ui, rect.shrink(8.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                    ScrollArea::both().id_salt(("preview", &node.raw)).auto_shrink(false).show(ui, |ui| {
                        ui.add(egui::Label::new(egui::RichText::new(text).size(12.5).color(p.ink)).selectable(true).wrap_mode(egui::TextWrapMode::Extend));
                    });
                });
            }
        }
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        self.clear();
    }
}

fn time_of(file: &Path) -> Option<SystemTime> {
    std::fs::metadata(file).ok()?.modified().ok()
}

fn start(file: PathBuf) {
    std::thread::spawn(move || win::shell_open(&file.to_string_lossy()));
}

/// Reads a file for the preview, in a thread.
fn read(ctx: &egui::Context, file: PathBuf, picture: bool) -> Read {
    const SHOWN: usize = 64 << 10;
    let given: Read = Arc::default();
    let (there, ctx) = (given.clone(), ctx.clone());
    std::thread::spawn(move || {
        let seen = if picture {
            crate::viewer::worker::once(&crate::viewer::worker::Wish { file, page: None, most: 520 }, false).map(|r| Seen::Picture(r.1)).map_err(|why| why.text())
        } else {
            let bytes = std::fs::read(&file).unwrap_or_default();
            text_of(&bytes[..bytes.len().min(SHOWN)]).map(Seen::Text).ok_or("")
        };
        *there.lock().unwrap_or_else(|e| e.into_inner()) = Some(seen);
        ctx.request_repaint();
    });
    given
}

/// `None` when it is no text.
pub fn text_of(bytes: &[u8]) -> Option<String> {
    let wide = |of: fn([u8; 2]) -> u16| String::from_utf16_lossy(&bytes[2..].chunks_exact(2).map(|c| of([c[0], c[1]])).collect::<Vec<_>>());
    if bytes.starts_with(&[0xFF, 0xFE]) {
        return Some(wide(u16::from_le_bytes));
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        return Some(wide(u16::from_be_bytes));
    }
    if bytes.contains(&0) {
        return None;
    }
    // The end may cut a letter in two.
    let whole = match std::str::from_utf8(bytes) {
        Err(e) if e.error_len().is_none() => &bytes[..e.valid_up_to()],
        _ => bytes,
    };
    Some(crate::media::subs::read(whole).trim_start_matches('\u{FEFF}').replace('\t', "    ").replace('\r', ""))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_are_read() {
        assert_eq!(text_of("سلام دنیا".as_bytes()).as_deref(), Some("سلام دنیا"));
        assert_eq!(text_of(&"سلام".as_bytes()[..5]).as_deref(), Some("سل"));
        assert_eq!(text_of(b"\xFF\xFEh\0i\0").as_deref(), Some("hi"));
        assert_eq!(text_of(b"MZ\0\0"), None);
    }

    #[test]
    fn places_stay_in_the_folder() {
        let folder = Path::new("C:\\x");
        assert_eq!(place(folder, "a", r"a\b.txt"), Some(folder.join("b.txt")));
        assert_eq!(place(folder, "", r"..\..\b.txt"), Some(folder.join("b.txt")));
    }
}
