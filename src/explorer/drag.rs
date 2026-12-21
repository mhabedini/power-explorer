//! Files that are dragged into the window, and out of it. The window library knows neither where they
//! are nor what is to become of them, so this takes its place.

use super::place::Place;
use super::work::{self, Deed};
use super::{What, clip, folder_of, lock};
use crate::frame;
use crate::i18n::tr;
use eframe::egui::{self, Pos2, pos2};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use windows::Win32::Foundation::{HWND, POINT, POINTL};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IDataObject};
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::{MK_CONTROL, MK_RBUTTON, MK_SHIFT, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Shell::*;
use windows::core::{Ref, Result, implement};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum How {
    Copy,
    Move,
    Link,
}

/// What would take the files at the place under the mouse.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Target {
    #[default]
    Nothing,
    /// The page takes them as the window library gives them.
    Page,
    Folder(String),
}

/// What is over the window.
#[derive(Clone, Debug, PartialEq)]
pub struct Over {
    pub files: Arc<Vec<String>>,
    /// In points.
    pub at: Pos2,
}

/// The user asks for a menu by dragging with the right button.
#[derive(Clone, Debug, PartialEq)]
pub struct Question {
    pub files: Vec<String>,
    pub to: String,
    pub at: Pos2,
}

#[derive(Default)]
struct State {
    over: Option<Over>,
    target: Target,
    /// For a page: files that were let go.
    dropped: Vec<String>,
    question: Option<Question>,
    /// The number of the work that began with a drop.
    works: Vec<u64>,
    /// The mouse button was let go in Windows' hands.
    let_go: bool,
    left: bool,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static WAKE: OnceLock<egui::Context> = OnceLock::new();

fn with<R>(what: impl FnOnce(&mut State) -> R) -> R {
    what(lock(&STATE).get_or_insert_default())
}

fn wake() {
    if let Some(ctx) = WAKE.get() {
        ctx.request_repaint();
    }
}

/// What Windows does by itself: it moves on the same drive, and copies to another. Keys change it.
fn how(files: &[String], to: &str, control: bool, shift: bool) -> Option<How> {
    let drive = |p: &str| {
        let parts: Vec<&str> = p.trim_start_matches('\\').split('\\').collect();
        if p.starts_with(r"\\") { parts[..parts.len().min(2)].join("\\").to_lowercase() } else { parts[0].to_lowercase() }
    };
    let how = match (control, shift) {
        (true, true) => How::Link,
        (true, false) => How::Copy,
        (false, true) => How::Move,
        _ if files.iter().all(|f| drive(f) == drive(to)) => How::Move,
        _ => How::Copy,
    };
    if to == super::place::BIN {
        return Some(How::Move);
    }
    let same = |a: &str, b: &str| a.trim_end_matches('\\').eq_ignore_ascii_case(b.trim_end_matches('\\'));
    // Not into itself, nor below itself, nor to where it already is.
    let inside = files.iter().any(|f| same(f, to) || Path::new(&to.to_lowercase()).starts_with(f.to_lowercase()));
    let there = files.iter().all(|f| folder_of(f).is_some_and(|a| same(&a, to)));
    (!(inside && how != How::Link || there && how == How::Move)).then_some(how)
}

#[implement(IDropTarget)]
struct Gate {
    window: HWND,
    helper: Option<IDropTargetHelper>,
    data: RefCell<Option<IDataObject>>,
    files: RefCell<Arc<Vec<String>>>,
    right: Cell<bool>,
    said: RefCell<Option<(i32, String)>>,
}

/// Takes the place of the window library.
pub fn take_over(window: isize, ctx: &egui::Context) {
    let _ = WAKE.set(ctx.clone());
    let window = HWND(window as _);
    unsafe {
        let helper = CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER).ok();
        let gate: IDropTarget = Gate { window, helper, data: RefCell::default(), files: RefCell::default(), right: Cell::default(), said: RefCell::default() }.into();
        let _ = RevokeDragDrop(window);
        let _ = RegisterDragDrop(window, &gate);
    }
}

impl Gate {
    fn point(&self, at: &POINTL) -> Pos2 {
        let mut p = POINT { x: at.x, y: at.y };
        let _ = unsafe { ScreenToClient(self.window, &mut p) };
        let scale = WAKE.get().map_or(1.0, |c| c.pixels_per_point());
        pos2(p.x as f32 / scale, p.y as f32 / scale)
    }

    /// Notes where they are, and says what would happen.
    fn aim(&self, keys: MODIFIERKEYS_FLAGS, at: &POINTL, allowed: DROPEFFECT) -> (Target, Option<How>) {
        let files = self.files.borrow().clone();
        let over = Over { files: files.clone(), at: self.point(at) };
        let target = with(|s| {
            s.over = Some(over);
            s.target.clone()
        });
        wake();
        let how = match &target {
            Target::Nothing => None,
            Target::Page => (!files.is_empty()).then_some(How::Copy),
            Target::Folder(_) if files.is_empty() => Some(How::Copy),
            Target::Folder(to) => how(&files, to, keys.contains(MK_CONTROL), keys.contains(MK_SHIFT)),
        };
        // Some programs allow only a copy.
        let how = how.map(|h| if h == How::Move && !allowed.contains(DROPEFFECT_MOVE) { How::Copy } else { h });
        (target, how)
    }

    /// "Move to Documents", beside the mouse.
    fn say(&self, target: &Target, how: Option<How>) {
        let Target::Folder(to) = target else { return self.say_words(DROPIMAGE_INVALID, "", "") };
        let name = if to == super::place::BIN { Place::bin().name() } else { Place::Folder(to.clone()).name() };
        match how {
            None => self.say_words(DROPIMAGE_NONE, "", ""),
            Some(How::Copy) => self.say_words(DROPIMAGE_COPY, "Copy to %1", &name),
            Some(How::Move) => self.say_words(DROPIMAGE_MOVE, "Move to %1", &name),
            Some(How::Link) => self.say_words(DROPIMAGE_LINK, "Create shortcut in %1", &name),
        }
    }

    fn say_words(&self, picture: DROPIMAGETYPE, words: &str, name: &str) {
        let now = (picture.0, format!("{words}{name}"));
        if self.said.borrow().as_ref() == Some(&now) {
            return;
        }
        let mut about = DROPDESCRIPTION { r#type: picture, ..Default::default() };
        let filled = |text: &str| {
            let mut to = [0u16; 260];
            to.iter_mut().zip(text.encode_utf16().take(259)).for_each(|(t, c)| *t = c);
            to
        };
        if !words.is_empty() {
            (about.szMessage, about.szInsert) = (filled(&tr(words)), filled(name));
        }
        if let Some(data) = &*self.data.borrow() {
            let bytes = unsafe { std::slice::from_raw_parts((&raw const about).cast::<u8>(), size_of::<DROPDESCRIPTION>()) };
            let _ = clip::add(data, clip::format(CFSTR_DROPDESCRIPTION), bytes);
        }
        *self.said.borrow_mut() = Some(now);
    }
}

fn effect(how: Option<How>) -> DROPEFFECT {
    match how {
        None => DROPEFFECT_NONE,
        Some(How::Copy) => DROPEFFECT_COPY,
        Some(How::Move) => DROPEFFECT_MOVE,
        Some(How::Link) => DROPEFFECT_LINK,
    }
}

#[allow(non_snake_case)]
impl IDropTarget_Impl for Gate_Impl {
    fn DragEnter(&self, data: Ref<IDataObject>, keys: MODIFIERKEYS_FLAGS, at: &POINTL, shown: *mut DROPEFFECT) -> Result<()> {
        let data = data.cloned();
        *self.files.borrow_mut() = Arc::new(data.as_ref().map(clip::files_in).unwrap_or_default());
        *self.data.borrow_mut() = data.clone();
        *self.said.borrow_mut() = None;
        self.right.set(keys.contains(MK_RBUTTON));
        // The place under the mouse is not drawn yet.
        with(|s| s.target = Target::Nothing);
        unsafe {
            let (target, how) = self.aim(keys, at, *shown);
            *shown = effect(how);
            self.say(&target, how);
            if let Some(helper) = &self.helper {
                let _ = helper.DragEnter(self.window, data.as_ref(), &POINT { x: at.x, y: at.y }, *shown);
            }
        }
        Ok(())
    }

    fn DragOver(&self, keys: MODIFIERKEYS_FLAGS, at: &POINTL, shown: *mut DROPEFFECT) -> Result<()> {
        unsafe {
            let (target, how) = self.aim(keys, at, *shown);
            *shown = effect(how);
            self.say(&target, how);
            if let Some(helper) = &self.helper {
                let _ = helper.DragOver(&POINT { x: at.x, y: at.y }, *shown);
            }
        }
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        self.say(&Target::Nothing, None);
        *self.data.borrow_mut() = None;
        with(|s| (s.over, s.target, s.left) = (None, Target::Nothing, true));
        wake();
        if let Some(helper) = &self.helper {
            let _ = unsafe { helper.DragLeave() };
        }
        Ok(())
    }

    fn Drop(&self, data: Ref<IDataObject>, keys: MODIFIERKEYS_FLAGS, at: &POINTL, shown: *mut DROPEFFECT) -> Result<()> {
        let (target, how) = unsafe { self.aim(keys, at, *shown) };
        *self.data.borrow_mut() = None;
        let files = self.files.take();
        let point = self.point(at);
        with(|s| (s.over, s.target, s.left) = (None, Target::Nothing, true));
        unsafe {
            // Whoever gave them would delete what was moved. Windows does that for us, so it hears of
            // no move.
            let told = if how == Some(How::Move) { DROPEFFECT_NONE } else { effect(how) };
            if let Some(helper) = &self.helper {
                let _ = helper.Drop(data.as_ref(), &POINT { x: at.x, y: at.y }, told);
            }
            match (target, how) {
                (Target::Page, Some(_)) => with(|s| s.dropped.extend(files.iter().cloned())),
                (Target::Folder(to), _) if self.right.get() && !files.is_empty() => {
                    with(|s| s.question = Some(Question { files: files.to_vec(), to, at: point }));
                    *shown = DROPEFFECT_NONE;
                    wake();
                    return Ok(());
                }
                (Target::Folder(to), Some(how)) if !files.is_empty() => {
                    let number = work::start(deed(&files, &to, how));
                    with(|s| s.works.push(number));
                }
                // Something that is no file yet, as from a mail. The folder of Windows knows how.
                (Target::Folder(to), Some(_)) => {
                    let own: Result<IDropTarget> = What::file(to).item().and_then(|i| i.BindToHandler(None, &BHID_SFUIObject));
                    if let (Ok(own), Some(data)) = (own, data.as_ref()) {
                        let mut effect = DROPEFFECT_COPY;
                        let _ = own.DragEnter(data, keys, *at, &mut effect);
                        let _ = own.Drop(data, keys, *at, &mut effect);
                    }
                }
                _ => {}
            }
            *shown = told;
        }
        wake();
        Ok(())
    }
}

pub fn deed(files: &[String], to: &str, how: How) -> Deed {
    let all: Vec<What> = files.iter().map(What::file).collect();
    match how {
        _ if to == super::place::BIN => Deed::Bin(all),
        How::Copy => Deed::Copy(all, to.into()),
        How::Move => Deed::Move(all, to.into()),
        How::Link => Deed::Shortcuts(all, to.into()),
    }
}

// --- For the window ---

pub fn over() -> Option<Over> {
    with(|s| s.over.clone())
}

/// Each picture says what is under the mouse.
pub fn set_target(target: Target) {
    with(|s| s.target = target);
}

pub fn question() -> Option<Question> {
    with(|s| s.question.take())
}

/// The numbers of the work that drops began.
pub fn works() -> Vec<u64> {
    with(|s| std::mem::take(&mut s.works))
}

#[derive(Debug)]
struct Given(PathBuf);

impl egui::DroppedFile for Given {
    fn path(&self) -> &Path {
        &self.0
    }
    fn bytes(&self) -> std::result::Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

/// Tells the window library where the mouse is, which it does not hear during a drag.
pub fn feed(input: &mut egui::RawInput, last: Option<Pos2>) {
    let (over, page, dropped, let_go, left) = with(|s| (s.over.clone(), s.target == Target::Page, std::mem::take(&mut s.dropped), std::mem::take(&mut s.let_go), std::mem::take(&mut s.left)));
    if let_go {
        let pos = last.unwrap_or_default();
        for button in [egui::PointerButton::Primary, egui::PointerButton::Secondary] {
            input.events.push(egui::Event::PointerButton { pos, button, pressed: false, modifiers: Default::default() });
        }
        input.events.push(egui::Event::PointerGone);
    }
    if left {
        input.events.push(egui::Event::PointerGone);
    }
    if let Some(over) = over {
        input.events.push(egui::Event::PointerMoved(over.at));
        if page {
            input.hovered_files = over.files.iter().map(|f| egui::HoveredFile { path: Some(f.into()), ..Default::default() }).collect();
        }
    }
    input.dropped_files.extend(dropped.into_iter().map(|f| Arc::new(Given(f.into())) as egui::DroppedFileHandle));
}

/// Lets the user drag these to wherever they want them, also to another program. Windows has the mouse
/// until they are let go, but the window goes on drawing.
pub fn start(all: Vec<What>, window: isize) {
    with(|s| s.let_go = true);
    frame::later(move || {
        if let Ok(data) = clip::data_of(&all) {
            let _ = unsafe { SHDoDragDrop(Some(HWND(window as _)), &data, None, DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK) };
        }
        with(|s| s.let_go = true);
        wake();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_on_a_drive_and_copies_to_another() {
        let f = |files: &[&str], to: &str, control, shift| how(&files.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>(), to, control, shift);
        assert_eq!(f(&[r"C:\a\x.txt"], r"C:\b", false, false), Some(How::Move));
        assert_eq!(f(&[r"C:\a\x.txt"], r"D:\b", false, false), Some(How::Copy));
        assert_eq!(f(&[r"C:\a\x.txt"], r"C:\b", true, false), Some(How::Copy));
        assert_eq!(f(&[r"C:\a\x.txt"], r"D:\b", false, true), Some(How::Move));
        assert_eq!(f(&[r"C:\a\x.txt"], r"C:\b", true, true), Some(How::Link));
        assert_eq!(f(&[r"\\pc\one\x"], r"\\pc\two", false, false), Some(How::Copy));
        // Where it is already, or into itself.
        assert_eq!(f(&[r"C:\a\x.txt"], r"C:\a\", false, false), None);
        assert_eq!(f(&[r"C:\a\x.txt"], r"C:\a", true, false), Some(How::Copy));
        assert_eq!(f(&[r"C:\a"], r"C:\A\b", false, false), None);
        assert_eq!(f(&[r"C:\a"], r"C:\ab", false, false), Some(How::Move));
    }
}
