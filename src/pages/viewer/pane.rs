//! The views in the pane of Windows' own File Explorer. The library `preview/` lies in the process of Windows there and starts this
//! program without a window. The file, the mouse and the keys come through one pipe, and through the other go pictures of
//! what is to be seen. All of it runs with the few rights that Windows gives to a preview.

use super::{parts, sheets::Sheets, stage::Stage, texts::Texts};
use crate::i18n;
use crate::media::screen;
use crate::prefs::{Language, Prefs};
use crate::ui;
use crate::viewer::{Trouble, is_paper, is_picture, is_written, worker};
use crate::win;
use eframe::egui::{self, Color32, Context, CursorIcon, Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, PointerButton, Pos2, RawInput, Rect, TouchPhase, Ui, Vec2, pos2, vec2};
use eframe::egui_wgpu::{RenderState, Renderer, RendererOptions, ScreenDescriptor};
use eframe::wgpu;
use std::fs::File;
use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

#[path = "../../../preview/src/words.rs"]
mod words;
use words::{end, from, held, to};

pub use words::WORD;

/// Without a file for so long, it ends.
const IDLE: Duration = Duration::from_secs(60);
/// Not more pictures than a screen shows.
const EACH: Duration = Duration::from_millis(15);
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8Unorm;

enum News {
    Said(u8, Vec<u8>),
    /// Something wants to be painted then.
    Wake(Instant),
    Gone,
}

/// The whole life of such a process: one file after the other.
pub fn serve() {
    use windows::Win32::System::Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SetErrorMode};
    win::keep_own_pipes();
    // When it falls, no window tells of it.
    unsafe { SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX) };
    run(std::io::stdin(), std::io::stdout());
}

fn run(input: impl Read + Send + 'static, output: impl Write) {
    let (tell, news) = channel();
    let wake = tell.clone();
    std::thread::spawn(move || {
        const MOST: usize = 4 << 20;
        let mut input = BufReader::with_capacity(1 << 20, input);
        while let Ok((kind, body)) = words::next(&mut input, MOST) {
            if tell.send(News::Said(kind, body)).is_err() {
                return;
            }
        }
        let _ = tell.send(News::Gone);
    });
    // Both take a moment, and the file is on its way meanwhile.
    worker::prepare();
    let Some(mut gpu) = screen::alone(Default::default()) else { return };
    gpu.renderer = std::sync::Arc::new(egui::mutex::RwLock::new(Renderer::new(&gpu.device, FORMAT, RendererOptions::default())));
    super::shape::with(&gpu);
    let ctx = Context::default();
    ctx.set_request_repaint_callback(move |info| _ = wake.send(News::Wake(Instant::now() + info.delay.min(IDLE))));
    let pane = Pane {
        ctx,
        canvas: Canvas { gpu, now: None },
        output,
        views: Views::default(),
        given: None,
        number: 0,
        size: [0, 0],
        scale: 1.0,
        ground: None,
        look: None,
        events: Vec::new(),
        focused: false,
        pointer: Pos2::ZERO,
        begun: Instant::now(),
        next: None,
        last: None,
        waits: false,
        told: (0, false),
    };
    pane.live(&news);
}

// --- The file ---

/// A copy of the file, as Explorer gives only what is in it and not where it lies. Windows deletes it when it is closed,
/// also when this process falls.
struct Given {
    file: Option<File>,
    path: PathBuf,
    /// How it ended, once it did.
    ended: Option<i32>,
}

impl Given {
    fn new(number: i32, name: &str) -> std::io::Result<Self> {
        use std::os::windows::fs::OpenOptionsExt;
        const TEMPORARY: u32 = 0x100;
        const DELETE_ON_CLOSE: u32 = 0x0400_0000;
        let folder = home().join(format!("{} {number}", std::process::id()));
        std::fs::create_dir_all(&folder)?;
        let path = folder.join(safe(name));
        let file = File::options().read(true).write(true).create_new(true).attributes(TEMPORARY).custom_flags(DELETE_ON_CLOSE).open(&path)?;
        Ok(Self { file: Some(file), path, ended: None })
    }

    fn add(&mut self, bytes: &[u8]) {
        if self.ended.is_none() && self.file.as_mut().is_some_and(|f| f.write_all(bytes).is_err()) {
            self.ended = Some(end::UNREADABLE);
        }
    }
}

impl Drop for Given {
    fn drop(&mut self) {
        self.file.take();
        if let Some(folder) = self.path.parent() {
            // A process that still reads it may hold it for a moment. `sweep` takes the folder then.
            let _ = std::fs::remove_dir(folder);
        }
    }
}

/// Where a process with so few rights may write.
fn home() -> PathBuf {
    use windows::Win32::UI::Shell::FOLDERID_LocalAppDataLow;
    #[cfg(test)]
    if let Some(folder) = crate::scratch::home("viewer pane") {
        return folder;
    }
    win::known_folder(&FOLDERID_LocalAppDataLow).unwrap_or_else(std::env::temp_dir).join("Windows Toolbox").join("Preview")
}

/// Takes away what was left behind, as when the power went.
fn sweep() {
    const NEW: Duration = Duration::from_secs(60);
    const OLD: Duration = Duration::from_secs(24 * 3600);
    for entry in std::fs::read_dir(home()).into_iter().flatten().flatten() {
        let age = entry.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).unwrap_or_default();
        // Another preview may be about to put its file there.
        if age < NEW {
            continue;
        }
        // An empty one is of no use to anybody, and one with something in it stays.
        if std::fs::remove_dir(entry.path()).is_err() && age > OLD {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Takes away all copies, when the preview is turned off.
pub fn forget() {
    let _ = std::fs::remove_dir_all(home());
    // Only goes when it is empty.
    let _ = home().parent().map(std::fs::remove_dir);
}

/// A name that is only a name, whoever gave it. Its ending stays, as that tells what it is.
fn safe(name: &str) -> String {
    const MOST: usize = 80;
    let name = name.rsplit(['\\', '/']).next().unwrap_or_default();
    let name: String = name.chars().map(|c| if c.is_control() || "<>:\"|?*".contains(c) { '_' } else { c }).collect();
    let name = name.trim_matches([' ', '.']);
    let letters: Vec<char> = name.chars().collect();
    // A name such as "con.txt" would be a device.
    format!("f {}", letters[letters.len().saturating_sub(MOST)..].iter().collect::<String>())
}

// --- What is seen ---

#[derive(Default)]
struct Views {
    picture: Stage,
    pages: Sheets,
    texts: Texts,
    /// Why there is nothing.
    trouble: Option<&'static str>,
    is_open: bool,
}

impl Views {
    fn open(&mut self, file: &Path) {
        let name = super::name_of(file);
        self.is_open = true;
        if is_paper(&name) {
            self.pages.stays = true;
            self.pages.open(file, 0);
        } else if is_picture(&name) {
            self.picture.open(file, 0);
        } else {
            self.texts.stays = true;
            self.texts.open(file, 0);
        }
    }

    fn is_typing(&self, ctx: &Context) -> bool {
        self.pages.is_typing(ctx) || self.texts.is_typing(ctx)
    }

    fn keys(&mut self, ctx: &Context) {
        if self.is_typing(ctx) || egui::Popup::is_any_open(ctx) || self.pages.keys(ctx, true) || self.texts.keys(ctx, true) {
            return;
        }
        if self.picture.file().is_none() {
            return;
        }
        const NONE: Modifiers = Modifiers::NONE;
        const CTRL: Modifiers = Modifiers::COMMAND;
        let any = |keys: &[(Modifiers, Key)]| ctx.input_mut(|i| keys.iter().any(|(m, k)| i.consume_key(*m, *k)));
        let page = self.picture.head().map_or(0, |h| h.page);
        match () {
            _ if any(&[(NONE, Key::Plus), (NONE, Key::Equals), (Modifiers::SHIFT, Key::Plus), (CTRL, Key::Plus), (CTRL, Key::Equals)]) => self.picture.zoom_by(1.25),
            _ if any(&[(NONE, Key::Minus), (CTRL, Key::Minus)]) => self.picture.zoom_by(0.8),
            _ if any(&[(NONE, Key::Num0), (CTRL, Key::Num0)]) => self.picture.fit(),
            _ if any(&[(NONE, Key::Num1)]) => self.picture.whole(),
            _ if any(&[(NONE, Key::PageDown)]) => self.picture.page(page + 1),
            _ if any(&[(NONE, Key::PageUp)]) => self.picture.page(page.wrapping_sub(1)),
            _ if any(&[(Modifiers::SHIFT, Key::R)]) => self.picture.turn(false),
            _ if any(&[(NONE, Key::R)]) => self.picture.turn(true),
            _ if any(&[(NONE, Key::Space)]) => self.picture.paused = !self.picture.paused,
            _ => {}
        }
    }

    fn show(&mut self, ui: &mut Ui, rect: Rect, name: &str, since: Instant) {
        // It was no text after all.
        if self.texts.trouble() == Some(&Trouble::Unknown) && !is_written(name) {
            let file = self.texts.file().map(Path::to_owned);
            self.texts.close();
            if let Some(file) = file {
                self.picture.open(&file, 0);
            }
        }
        // There is nothing beside it that a link could lead to.
        self.texts.leads_to.take();
        if self.trouble.is_some() || !self.is_open {
            return parts::not_yet(ui, rect, self.trouble, Some(since));
        }
        if self.pages.file().is_some() {
            self.pages.show(ui, rect, Duration::ZERO);
        } else if self.texts.file().is_some() {
            self.texts.show(ui, rect, Duration::ZERO);
        } else {
            self.picture.show(ui, rect, Duration::ZERO);
        }
    }
}

struct Pane<W> {
    ctx: Context,
    canvas: Canvas,
    output: W,
    views: Views,
    given: Option<(Given, Instant)>,
    /// That of the file, by which Explorer knows which one a picture is of.
    number: i32,
    size: [u32; 2],
    scale: f32,
    /// What Explorer has behind it.
    ground: Option<Color32>,
    /// Dark, and in Farsi.
    look: Option<(bool, bool)>,
    events: Vec<Event>,
    focused: bool,
    pointer: Pos2,
    begun: Instant,
    next: Option<Instant>,
    last: Option<Instant>,
    /// The last picture was not painted yet.
    waits: bool,
    /// The pointer and whether something is typed, as Explorer knows it.
    told: (i32, bool),
}

impl<W: Write> Pane<W> {
    fn live(mut self, news: &Receiver<News>) {
        let mut idle = Instant::now();
        sweep();
        loop {
            let now = Instant::now();
            let wait = match (&self.given, self.next) {
                (None, _) if idle.elapsed() > IDLE => return,
                (None, _) => IDLE,
                (Some(_), Some(next)) if self.may_paint() => next.max(self.last.map_or(now, |l| l + EACH)).saturating_duration_since(now),
                _ => IDLE,
            };
            match news.recv_timeout(wait) {
                Ok(first) => {
                    for one in std::iter::once(first).chain(news.try_iter()) {
                        match one {
                            News::Gone => return,
                            News::Wake(at) => self.next = Some(self.next.map_or(at, |n| n.min(at))),
                            News::Said(kind, body) => {
                                self.hear(kind, &body);
                                idle = now;
                            }
                        }
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            let now = Instant::now();
            let is_time = self.next.is_some_and(|n| n <= now) && self.last.is_none_or(|l| l + EACH <= now);
            if self.given.is_some() && self.may_paint() && is_time && self.frame().is_none() {
                return;
            }
        }
    }

    fn may_paint(&self) -> bool {
        !self.waits && self.size.iter().all(|n| *n > 0)
    }

    fn hear(&mut self, kind: u8, body: &[u8]) {
        let numbers = |n: usize| body.chunks_exact(4).nth(n).map_or(0, |b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        let at = |pane: &Self| pos2(numbers(0) as f32, numbers(1) as f32) / pane.scale;
        match kind {
            to::FILE => {
                self.close();
                let Some(([number], name)) = words::numbers::<1>(body) else { return };
                self.number = number;
                self.dress(true);
                match Given::new(number, &String::from_utf8_lossy(name)) {
                    Ok(given) => self.given = Some((given, Instant::now())),
                    Err(_) => {
                        self.given = Some((Given { file: None, path: PathBuf::new(), ended: Some(end::UNREADABLE) }, Instant::now()));
                        self.views.trouble = Some(UNREADABLE);
                    }
                }
            }
            to::BYTES => {
                if let Some((given, _)) = &mut self.given {
                    given.add(body);
                }
                // Nothing of it is to be seen yet.
                return;
            }
            to::END => {
                let Some((given, _)) = &mut self.given else { return };
                let how = *given.ended.get_or_insert(numbers(0));
                match how {
                    end::WHOLE => self.views.open(&given.path),
                    end::TOO_LARGE => self.views.trouble = Some("This file is too large for a preview here. Open it to see it."),
                    _ => self.views.trouble = Some(UNREADABLE),
                }
            }
            to::CLOSE => self.close(),
            to::SIZE => {
                let most = self.canvas.most();
                self.size = [numbers(0), numbers(1)].map(|n| (n.max(0) as u32).min(most));
                self.scale = (numbers(2) as f32 / 96.0).clamp(0.5, 8.0);
            }
            to::GROUND => {
                self.ground = Some(Color32::from_rgb(numbers(0) as u8, numbers(1) as u8, numbers(2) as u8));
                self.dress(false);
            }
            to::MOVE => {
                self.pointer = at(self);
                self.events.extend([Event::ModifiersChanged(modifiers(numbers(2))), Event::PointerMoved(self.pointer)]);
            }
            to::BUTTON => {
                self.pointer = at(self);
                let modifiers = modifiers(numbers(2));
                let button = [PointerButton::Primary, PointerButton::Secondary, PointerButton::Middle][numbers(3).clamp(0, 2) as usize];
                let pressed = Event::PointerButton { pos: self.pointer, button, pressed: numbers(4) != 0, modifiers };
                self.events.extend([Event::ModifiersChanged(modifiers), Event::PointerMoved(self.pointer), pressed]);
            }
            to::LEAVE => self.events.push(Event::PointerGone),
            to::WHEEL => {
                let modifiers = modifiers(numbers(2));
                let delta = vec2(numbers(0) as f32, numbers(1) as f32) / 120.0;
                self.events.extend([Event::ModifiersChanged(modifiers), Event::MouseWheel { unit: MouseWheelUnit::Line, delta, phase: TouchPhase::Move, source: MouseWheelSource::Wheel, modifiers }]);
            }
            to::KEY => self.key(numbers(0), numbers(1) != 0, numbers(2) != 0, modifiers(numbers(3))),
            to::LETTER => self.events.extend(char::from_u32(numbers(0) as u32).map(|c| Event::Text(c.into()))),
            to::FOCUS => {
                self.focused = numbers(0) != 0;
                self.events.push(Event::WindowFocused(self.focused));
            }
            to::PAINTED => {
                self.waits = false;
                // It is no reason for another one.
                return;
            }
            _ => return,
        }
        self.next = Some(Instant::now());
    }

    fn close(&mut self) {
        // What reads the file first.
        self.views = Views::default();
        self.given = None;
        (self.waits, self.next, self.told) = (false, None, (0, false));
        self.events.clear();
        self.ctx.memory_mut(|m| if let Some(id) = m.focused() { m.surrender_focus(id) });
        egui::Popup::close_all(&self.ctx);
    }

    /// The colours of Explorer, and the language of the program, which may have been changed since the last file.
    fn dress(&mut self, anew: bool) {
        if anew {
            i18n::set_farsi(Prefs::load().language == Language::Farsi);
        }
        let dark = self.ground.map_or_else(win::prefers_dark, |g| g.intensity() < 0.5);
        let look = Some((dark, i18n::farsi()));
        if self.look != look {
            self.look = look;
            ui::install(&self.ctx, dark);
        }
    }

    fn key(&mut self, number: i32, pressed: bool, repeat: bool, modifiers: Modifiers) {
        self.events.push(Event::ModifiersChanged(modifiers));
        let Some(key) = key_of(number) else { return };
        // A key that is held does not pile up while a picture takes long.
        if pressed && repeat && self.events.iter().any(|e| matches!(e, Event::Key { key: k, pressed: true, .. } if *k == key)) {
            return;
        }
        if pressed && modifiers.command {
            match key {
                Key::C | Key::Insert => return self.events.push(Event::Copy),
                Key::X => return self.events.push(Event::Cut),
                // Only into a field, and only when the user asks for it.
                Key::V if self.views.is_typing(&self.ctx) => return self.events.extend(win::copied_text().map(Event::Paste)),
                _ => {}
            }
        }
        self.events.push(Event::Key { key, physical_key: None, pressed, repeat, modifiers });
    }

    /// What has happened, up to the first key that was pressed. The views do one thing for each picture, and would forget the others:
    /// of "choose all" and "copy" in quick succession, the copy. A field takes all letters at once.
    fn events(&mut self) -> Vec<Event> {
        let is_press = |e: &Event| matches!(e, Event::Key { pressed: true, .. } | Event::Copy | Event::Cut | Event::Paste(_));
        let first = self.events.iter().position(is_press).filter(|_| !self.views.is_typing(&self.ctx));
        let later = first.map_or_else(Vec::new, |n| self.events.split_off(n + 1));
        if !later.is_empty() {
            self.next = Some(Instant::now());
        }
        std::mem::replace(&mut self.events, later)
    }

    /// Paints what is to be seen now and sends it. `None` when nobody is there any more.
    fn frame(&mut self) -> Option<()> {
        let now = Instant::now();
        (self.last, self.next) = (Some(now), None);
        let name = self.given.as_ref().map(|(g, _)| super::name_of(&g.path)).unwrap_or_default();
        let since = self.given.as_ref().map_or(now, |g| g.1);
        let [w, h] = self.size.map(|n| n as f32 / self.scale);
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(w, h))),
            max_texture_side: Some(self.canvas.most() as usize),
            time: Some(self.begun.elapsed().as_secs_f64()),
            events: self.events(),
            focused: self.focused,
            ..Default::default()
        };
        input.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(self.scale);
        let (views, ground) = (&mut self.views, self.ground.unwrap_or(ui::c().card));
        let out = self.ctx.run_ui(input, |ui| {
            views.keys(ui.ctx());
            let rect = ui.ctx().content_rect();
            ui.painter().rect_filled(rect, 0.0, ground);
            views.show(ui, rect.shrink2(Vec2::splat(4.0)), &name, since);
        });
        if let Some(delay) = out.viewport_output.values().map(|v| v.repaint_delay).min().filter(|d| *d < IDLE) {
            let at = now + delay;
            self.next = Some(self.next.map_or(at, |n: Instant| n.min(at)));
        }
        for one in out.platform_output.commands {
            if let egui::OutputCommand::CopyText(text) = one {
                self.say(from::COPY, &[], text.as_bytes())?;
            }
        }
        let told = (pointer(out.platform_output.cursor_icon), self.views.is_typing(&self.ctx));
        if told.0 != self.told.0 {
            self.say(from::POINTER, &[told.0], &[])?;
        }
        if told.1 != self.told.1 {
            self.say(from::TYPING, &[told.1.into()], &[])?;
        }
        self.told = told;
        let shapes = self.ctx.tessellate(out.shapes, out.pixels_per_point);
        let points = self.canvas.paint(self.size, out.pixels_per_point, &shapes, &out.textures_delta)?;
        self.waits = true;
        self.say(from::PICTURE, &[self.number, self.size[0] as i32, self.size[1] as i32], &points)
    }

    fn say(&mut self, kind: u8, numbers: &[i32], rest: &[u8]) -> Option<()> {
        words::send(&mut self.output, &words::message(kind, numbers, rest)).ok()
    }
}

const UNREADABLE: &str = "This file could not be read.";

fn modifiers(keys: i32) -> Modifiers {
    let ctrl = keys & held::CTRL != 0;
    Modifiers { alt: keys & held::ALT != 0, ctrl, shift: keys & held::SHIFT != 0, mac_cmd: false, command: ctrl }
}

/// A key by its number in Windows.
fn key_of(number: i32) -> Option<Key> {
    const LETTERS: [Key; 26] = {
        use Key::*;
        [A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z]
    };
    const DIGITS: [Key; 10] = [Key::Num0, Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9];
    Some(match number {
        0x41..=0x5A => LETTERS[number as usize - 0x41],
        0x30..=0x39 => DIGITS[number as usize - 0x30],
        0x60..=0x69 => DIGITS[number as usize - 0x60],
        0x08 => Key::Backspace,
        0x0D => Key::Enter,
        0x1B => Key::Escape,
        0x20 => Key::Space,
        0x21 => Key::PageUp,
        0x22 => Key::PageDown,
        0x23 => Key::End,
        0x24 => Key::Home,
        0x25 => Key::ArrowLeft,
        0x26 => Key::ArrowUp,
        0x27 => Key::ArrowRight,
        0x28 => Key::ArrowDown,
        0x2D => Key::Insert,
        0x2E => Key::Delete,
        0x72 => Key::F3,
        0x6B | 0xBB => Key::Plus,
        0x6D | 0xBD => Key::Minus,
        _ => return None,
    })
}

/// The number that Windows has for how the pointer looks.
fn pointer(icon: CursorIcon) -> i32 {
    match icon {
        CursorIcon::Text | CursorIcon::VerticalText => 32513,
        CursorIcon::Wait | CursorIcon::Progress => 32514,
        CursorIcon::Crosshair => 32515,
        CursorIcon::ResizeHorizontal | CursorIcon::ResizeColumn | CursorIcon::ResizeEast | CursorIcon::ResizeWest => 32644,
        CursorIcon::ResizeVertical | CursorIcon::ResizeRow | CursorIcon::ResizeNorth | CursorIcon::ResizeSouth => 32645,
        CursorIcon::Grab | CursorIcon::Grabbing | CursorIcon::Move | CursorIcon::AllScroll => 32646,
        CursorIcon::NotAllowed | CursorIcon::NoDrop => 32648,
        CursorIcon::PointingHand => 32649,
        _ => 32512,
    }
}

// --- Painting without a window ---

struct Canvas {
    gpu: RenderState,
    now: Option<Made>,
}

struct Made {
    size: [u32; 2],
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    buffer: wgpu::Buffer,
    /// The bytes of a row, with some at its end that nobody needs.
    pitch: u32,
}

impl Canvas {
    fn most(&self) -> u32 {
        self.gpu.device.limits().max_texture_dimension_2d.min(words::MOST_SIDE)
    }

    fn made(&mut self, size: [u32; 2]) -> &Made {
        let device = &self.gpu.device;
        self.now.take_if(|m| m.size != size);
        self.now.get_or_insert_with(|| {
            let [width, height] = size;
            let pitch = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("pane"),
                size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let usage = wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ;
            let buffer = device.create_buffer(&wgpu::BufferDescriptor { label: Some("pane"), size: u64::from(pitch) * u64::from(height), usage, mapped_at_creation: false });
            Made { size, view: texture.create_view(&Default::default()), texture, buffer, pitch }
        })
    }

    fn paint(&mut self, size: [u32; 2], scale: f32, shapes: &[egui::ClippedPrimitive], textures: &egui::TexturesDelta) -> Option<Vec<u8>> {
        self.made(size);
        let (gpu, made) = (&self.gpu, self.now.as_ref()?);
        let screen = ScreenDescriptor { size_in_pixels: size, pixels_per_point: scale };
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let mut renderer = gpu.renderer.write();
        for (id, changes) in &textures.set {
            for change in changes {
                renderer.update_texture(&gpu.device, &gpu.queue, *id, change);
            }
        }
        let before = renderer.update_buffers(&gpu.device, &gpu.queue, &mut encoder, shapes, &screen);
        {
            let mut pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("pane"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &made.view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                    })],
                    ..Default::default()
                })
                .forget_lifetime();
            renderer.render(&mut pass, shapes, &screen);
        }
        let layout = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(made.pitch), rows_per_image: None };
        encoder.copy_texture_to_buffer(made.texture.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &made.buffer, layout }, made.texture.size());
        gpu.queue.submit(before.into_iter().chain([encoder.finish()]));
        for id in &textures.free {
            renderer.free_texture(id);
        }
        drop(renderer);
        let slice = made.buffer.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| ());
        gpu.device.poll(wgpu::PollType::Wait { submission_index: None, timeout: Some(Duration::from_secs(5)) }).ok()?;
        let row = size[0] as usize * 4;
        let mut points = Vec::with_capacity(row * size[1] as usize);
        {
            let bytes = slice.get_mapped_range().ok()?;
            for one in bytes.chunks_exact(made.pitch as usize) {
                points.extend_from_slice(&one[..row]);
            }
        }
        made.buffer.unmap();
        Some(points)
    }
}

#[cfg(test)]
mod tests;
