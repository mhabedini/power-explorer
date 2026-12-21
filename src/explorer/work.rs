//! The work on files. Windows does it, with its own window for how far it is, its questions about files
//! of the same name, its permissions and its Recycle Bin. We note what was done, to take it back.

use super::{What, folder_of, hand, id_of, items, last_name, lock, name_of};
use crate::i18n::tr;
use crate::tray;
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_DIRECTORY;
use windows::Win32::System::Com::{CLSCTX_ALL, CLSCTX_INPROC_SERVER, CoCreateInstance, IDataObject, IPersistFile};
use windows::Win32::System::Ole::{OleGetClipboard, OleSetClipboard};
use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;
use windows::Win32::UI::Shell::*;
use windows::core::{HRESULT, HSTRING, Interface, PCWSTR, Ref, Result, implement};

#[derive(Clone, Debug, PartialEq)]
pub enum Deed {
    Copy(Vec<What>, String),
    Move(Vec<What>, String),
    /// What was cut or copied, in any program.
    Paste(String),
    Shortcuts(Vec<What>, String),
    Bin(Vec<What>),
    /// Without the Recycle Bin. Windows asks first.
    Destroy(Vec<What>),
    Rename(Vec<(What, String)>),
    NewFolder(String, String),
    /// Each to a folder and name of its own, as they were before.
    Return(Vec<(What, String, String)>),
}

impl Deed {
    /// For "Undo …".
    fn name(&self) -> &'static str {
        match self {
            Self::Copy(..) => "Copy",
            Self::Move(..) | Self::Return(_) => "Move",
            Self::Paste(_) => "Paste",
            Self::Shortcuts(..) => "Create shortcuts",
            Self::Bin(_) | Self::Destroy(_) => "Delete",
            Self::Rename(_) => "Rename",
            Self::NewFolder(..) => "New folder",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    Fresh,
    Undo,
    Redo,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Done {
    /// The files and folders that are there now.
    pub made: Vec<String>,
    pub trouble: Option<String>,
}

#[derive(Default)]
struct Book {
    done: Vec<(u64, Done)>,
    /// By the number of the work, as a short one can end before one that began earlier.
    undo: Vec<(u64, &'static str, Deed)>,
    redo: Vec<(u64, &'static str, Deed)>,
}

static BOOK: Mutex<Book> = Mutex::new(Book { done: Vec::new(), undo: Vec::new(), redo: Vec::new() });
static NEXT: AtomicU64 = AtomicU64::new(1);
static OPEN: AtomicUsize = AtomicUsize::new(0);
const MOST: usize = 50;

/// Starts it, on a thread of its own. The number is for [`done`].
pub fn start(deed: Deed) -> u64 {
    go(deed, Way::Fresh, "")
}

fn go(deed: Deed, way: Way, name: &'static str) -> u64 {
    let id = NEXT.fetch_add(1, Relaxed);
    let name = if way == Way::Fresh { deed.name() } else { name };
    OPEN.fetch_add(1, Relaxed);
    hand::apart(move || end(id, deed, way, name));
    id
}

fn end(id: u64, deed: Deed, way: Way, name: &'static str) {
    let (done, back) = perform(&deed);
    {
        let mut book = lock(&BOOK);
        if let Some(back) = back {
            let to = if way == Way::Undo { &mut book.redo } else { &mut book.undo };
            let at = to.partition_point(|t| t.0 < id);
            to.insert(at, (id, name, back));
            if to.len() > MOST {
                to.remove(0);
            }
            if way == Way::Fresh {
                book.redo.clear();
            }
        }
    }
    finish(id, done);
}

fn finish(id: u64, done: Done) {
    let mut book = lock(&BOOK);
    // Of a tab that was closed nobody asks any more.
    if book.done.len() > MOST {
        book.done.remove(0);
    }
    book.done.push((id, done));
    drop(book);
    OPEN.fetch_sub(1, Relaxed);
    tray::wake();
}

/// What became of it, once.
pub fn done(id: u64) -> Option<Done> {
    let mut book = lock(&BOOK);
    let at = book.done.iter().position(|(i, _)| *i == id)?;
    Some(book.done.remove(at).1)
}

/// There is one list of what can be taken back, so the tests that use it wait for each other. At the
/// end what they put in the Recycle Bin is taken out.
#[cfg(test)]
pub fn alone() -> impl Drop {
    struct Alone(#[allow(dead_code)] std::sync::MutexGuard<'static, ()>);
    impl Drop for Alone {
        fn drop(&mut self) {
            let mark = format!(" {}\\", std::process::id());
            let drive = std::env::temp_dir().components().next().map(|d| Path::new(&d).join("\\$Recycle.Bin")).unwrap();
            // Windows lets a user see only the bin of their own.
            let bins = std::fs::read_dir(drive).into_iter().flatten().flatten().filter_map(|b| std::fs::read_dir(b.path()).ok());
            for note in bins.flatten().flatten() {
                let name = note.file_name().to_string_lossy().into_owned();
                let Some(rest) = name.strip_prefix("$I") else { continue };
                let text = std::fs::read(note.path()).unwrap_or_default();
                let from: Vec<u16> = text.get(28..).unwrap_or_default().chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                let from = crate::win::from_wide(&from);
                if from.contains("\\toolbox explorer ") && from.contains(&mark) {
                    let kept = note.path().with_file_name(format!("$R{rest}"));
                    let _ = if kept.is_dir() { std::fs::remove_dir_all(&kept) } else { std::fs::remove_file(&kept) };
                    let _ = std::fs::remove_file(note.path());
                }
            }
        }
    }
    static ALONE: Mutex<()> = Mutex::new(());
    Alone(super::lock(&ALONE))
}

pub fn is_busy() -> bool {
    OPEN.load(Relaxed) > 0
}

/// What could be taken back, and done again.
pub fn can() -> [Option<&'static str>; 2] {
    let book = lock(&BOOK);
    [book.undo.last().map(|u| u.1), book.redo.last().map(|r| r.1)]
}

pub fn undo() -> Option<u64> {
    once_more(Way::Undo)
}

pub fn redo() -> Option<u64> {
    once_more(Way::Redo)
}

/// The list shows a file gone a moment before Windows is through with it. Whoever is quick would take
/// back what came before, so it waits for that moment, but not for a long copy.
fn once_more(way: Way) -> Option<u64> {
    const MOMENT: Duration = Duration::from_millis(1500);
    let last = move || {
        let mut book = lock(&BOOK);
        if way == Way::Undo { book.undo.pop() } else { book.redo.pop() }
    };
    if !is_busy() {
        let (_, name, deed) = last()?;
        return Some(go(deed, way, name));
    }
    let id = NEXT.fetch_add(1, Relaxed);
    let begun = Instant::now();
    OPEN.fetch_add(1, Relaxed);
    hand::apart(move || {
        while OPEN.load(Relaxed) > 1 && begun.elapsed() < MOMENT {
            std::thread::sleep(Duration::from_millis(10));
        }
        match last() {
            Some((_, name, deed)) => end(id, deed, way, name),
            None => finish(id, Done::default()),
        }
    });
    Some(id)
}

// --- Notes of what was done ---

#[derive(Clone, Debug, PartialEq)]
enum Note {
    /// What is there now, and what it was made from.
    Copied(What),
    Moved(What, String),
    Renamed(What, String),
    /// Where it lies in the Recycle Bin, and where it was.
    Binned(What, String),
    Made(What),
}

#[implement(IFileOperationProgressSink)]
struct Clerk {
    notes: Rc<RefCell<Vec<Note>>>,
    /// Only what is put right here is noted, and not what lies in the folders that come along.
    into: Option<String>,
}

fn path_of(item: &Ref<IShellItem>) -> Option<String> {
    item.as_ref().and_then(|i| name_of(i, SIGDN_DESKTOPABSOLUTEPARSING))
}

fn what_of(item: &Ref<IShellItem>) -> Option<What> {
    let item = item.as_ref()?;
    let path = name_of(item, SIGDN_DESKTOPABSOLUTEPARSING)?;
    let plain = super::place::is_path(&path) && !path.to_lowercase().contains("$recycle.bin");
    Some(What { path, id: if plain { None } else { id_of(item) } })
}

impl Clerk_Impl {
    fn is_top(&self, folder: &Ref<IShellItem>) -> bool {
        match (&self.into, path_of(folder)) {
            (Some(into), Some(folder)) => into.trim_end_matches('\\').eq_ignore_ascii_case(folder.trim_end_matches('\\')),
            _ => true,
        }
    }

    fn note(&self, note: Option<Note>) {
        if let Some(note) = note {
            self.notes.borrow_mut().push(note);
        }
    }
}

#[allow(non_snake_case)]
impl IFileOperationProgressSink_Impl for Clerk_Impl {
    fn StartOperations(&self) -> Result<()> {
        Ok(())
    }
    fn FinishOperations(&self, _: HRESULT) -> Result<()> {
        Ok(())
    }
    fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostRenameItem(&self, _: u32, item: Ref<IShellItem>, _: &PCWSTR, how: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        if how.is_ok() {
            self.note(what_of(&new).zip(path_of(&item)).map(|(new, old)| Note::Renamed(new, last_name(&old).to_owned())));
        }
        Ok(())
    }
    fn PreMoveItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostMoveItem(&self, _: u32, item: Ref<IShellItem>, folder: Ref<IShellItem>, _: &PCWSTR, how: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        if how.is_ok() && self.is_top(&folder) {
            self.note(what_of(&new).zip(path_of(&item)).map(|(new, old)| Note::Moved(new, old)));
        }
        Ok(())
    }
    fn PreCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostCopyItem(&self, _: u32, _: Ref<IShellItem>, folder: Ref<IShellItem>, _: &PCWSTR, how: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        if how.is_ok() && self.is_top(&folder) {
            self.note(what_of(&new).map(Note::Copied));
        }
        Ok(())
    }
    fn PreDeleteItem(&self, _: u32, _: Ref<IShellItem>) -> Result<()> {
        Ok(())
    }
    fn PostDeleteItem(&self, _: u32, item: Ref<IShellItem>, how: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        if how.is_ok() {
            self.note(what_of(&new).zip(path_of(&item)).map(|(bin, old)| Note::Binned(bin, old)));
        }
        Ok(())
    }
    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: &PCWSTR, _: u32, how: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        if how.is_ok() {
            self.note(what_of(&new).map(Note::Made));
        }
        Ok(())
    }
    fn UpdateProgress(&self, _: u32, _: u32) -> Result<()> {
        Ok(())
    }
    fn ResetTimer(&self) -> Result<()> {
        Ok(())
    }
    fn PauseTimer(&self) -> Result<()> {
        Ok(())
    }
    fn ResumeTimer(&self) -> Result<()> {
        Ok(())
    }
}

/// The deed that takes back what was noted.
fn back(notes: &[Note]) -> Option<Deed> {
    let mut gone = Vec::new();
    let mut home = Vec::new();
    let mut names = Vec::new();
    for note in notes {
        match note {
            Note::Copied(new) | Note::Made(new) => gone.push(new.clone()),
            Note::Moved(new, old) | Note::Binned(new, old) => home.push((new.clone(), folder_of(old)?, last_name(old).to_owned())),
            Note::Renamed(new, old) => names.push((new.clone(), old.clone())),
        }
    }
    match () {
        _ if !home.is_empty() => Some(Deed::Return(home)),
        _ if !names.is_empty() => Some(Deed::Rename(names)),
        _ if !gone.is_empty() => Some(Deed::Bin(gone)),
        _ => None,
    }
}

// --- Doing it ---

/// The user stopped it, or said no.
fn is_stop(e: &windows::core::Error) -> bool {
    [0x8027_0000u32, 0x8007_04C7].contains(&(e.code().0 as u32))
}

fn perform(deed: &Deed) -> (Done, Option<Deed>) {
    let notes = Rc::new(RefCell::new(Vec::new()));
    let done = work(deed, &notes);
    let notes = notes.borrow();
    let made = notes
        .iter()
        .filter_map(|n| match n {
            Note::Copied(new) | Note::Moved(new, _) | Note::Renamed(new, _) | Note::Made(new) => Some(new.path.clone()),
            Note::Binned(..) => None,
        })
        .collect();
    (Done { made, trouble: done.err().filter(|e| !is_stop(e)).map(|e| e.message()) }, back(&notes))
}

fn folder(path: &str) -> Result<IShellItem> {
    What::file(path).item()
}

fn work(deed: &Deed, notes: &Rc<RefCell<Vec<Note>>>) -> Result<()> {
    if let Deed::Shortcuts(all, to) = deed {
        for what in all {
            let made = shortcut(what, to)?;
            notes.borrow_mut().push(Note::Made(What::file(made)));
        }
        return Ok(());
    }
    // The files were copied before the question could be asked.
    let pasted = match deed {
        Deed::Paste(_) => Some(Pasted::read()?),
        _ => None,
    };
    let into = match deed {
        Deed::Copy(_, to) | Deed::Move(_, to) | Deed::Paste(to) => Some(to.clone()),
        _ => None,
    };
    unsafe {
        let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        let mut flags = FOF_NOCONFIRMMKDIR | FOFX_SHOWELEVATIONPROMPT;
        let same = |all: &[What], to: &str| all.iter().any(|w| folder_of(&w.path).is_some_and(|f| f.trim_end_matches('\\').eq_ignore_ascii_case(to.trim_end_matches('\\'))));
        match deed {
            Deed::Destroy(_) => {}
            Deed::Bin(_) => flags |= FOF_ALLOWUNDO | FOFX_RECYCLEONDELETE | FOF_WANTNUKEWARNING | FOF_NOCONFIRMATION,
            // Beside the first it gets another name.
            Deed::Copy(all, to) if same(all, to) => flags |= FOF_ALLOWUNDO | FOF_RENAMEONCOLLISION | FOFX_PRESERVEFILEEXTENSIONS,
            Deed::Paste(to) if pasted.as_ref().is_some_and(|p| !p.cut && same(&p.files, to)) => flags |= FOF_ALLOWUNDO | FOF_RENAMEONCOLLISION | FOFX_PRESERVEFILEEXTENSIONS,
            Deed::NewFolder(..) => flags |= FOF_ALLOWUNDO | FOF_RENAMEONCOLLISION | FOFX_PRESERVEFILEEXTENSIONS,
            _ => flags |= FOF_ALLOWUNDO,
        }
        if cfg!(test) {
            flags |= FOF_NO_UI;
        }
        op.SetOperationFlags(flags)?;
        if let Some(window) = tray::handle() {
            let _ = op.SetOwnerWindow(HWND(window as _));
        }
        let clerk: IFileOperationProgressSink = Clerk { notes: notes.clone(), into }.into();
        let known = op.Advise(&clerk)?;
        match deed {
            Deed::Copy(all, to) => op.CopyItems(&items(all)?, &folder(to)?)?,
            Deed::Move(all, to) if same(all, to) => return Ok(()),
            Deed::Move(all, to) => op.MoveItems(&items(all)?, &folder(to)?)?,
            Deed::Paste(to) => {
                let Some(pasted) = &pasted else { return Ok(()) };
                match pasted.cut {
                    true if same(&pasted.files, to) => return Ok(()),
                    true => op.MoveItems(&pasted.data, &folder(to)?)?,
                    false => op.CopyItems(&pasted.data, &folder(to)?)?,
                }
            }
            Deed::Bin(all) | Deed::Destroy(all) => op.DeleteItems(&items(all)?)?,
            Deed::Rename(all) => {
                for (what, name) in all {
                    op.RenameItem(&what.item()?, &HSTRING::from(name.as_str()), None)?;
                }
            }
            Deed::NewFolder(to, name) => op.NewItem(&folder(to)?, FILE_ATTRIBUTE_DIRECTORY.0, &HSTRING::from(name.as_str()), None, None)?,
            Deed::Return(all) => {
                for (what, to, name) in all {
                    op.MoveItem(&what.item()?, &folder(to)?, &HSTRING::from(name.as_str()), None)?;
                }
            }
            Deed::Shortcuts(..) => {}
        }
        let done = op.PerformOperations();
        let _ = op.Unadvise(known);
        if let Some(pasted) = pasted.filter(|p| p.cut && done.is_ok() && !op.GetAnyOperationsAborted().is_ok_and(|a| a.as_bool())) {
            pasted.settle();
        }
        done
    }
}

/// What lies ready to be pasted.
struct Pasted {
    data: IDataObject,
    files: Vec<What>,
    cut: bool,
    turn: u32,
}

impl Pasted {
    fn read() -> Result<Self> {
        let turn = unsafe { GetClipboardSequenceNumber() };
        let data = unsafe { OleGetClipboard() }?;
        let files = super::clip::files_in(&data).into_iter().map(What::file).collect();
        Ok(Self { cut: super::clip::is_cut(&data), data, files, turn })
    }

    /// What was cut can be pasted once.
    fn settle(self) {
        if unsafe { GetClipboardSequenceNumber() } == self.turn {
            let _ = unsafe { OleSetClipboard(None) };
        }
    }
}

fn shortcut(to: &What, folder: &str) -> Result<String> {
    let name = tr(&format!("{} - Shortcut", crate::i18n::whole(last_name(&to.path).trim_end_matches([':', '\\']))));
    // Marks for the direction of writing are not part of a name.
    let name: String = name.chars().filter(|c| !matches!(c, '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}')).collect();
    let mut file = Path::new(folder).join(format!("{name}.lnk"));
    let mut n = 2;
    while file.exists() {
        file = Path::new(folder).join(format!("{name} ({n}).lnk"));
        n += 1;
    }
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let list = SHGetIDListFromObject(&to.item()?)?;
        let set = link.SetIDList(list);
        ILFree(Some(list));
        set?;
        if let Some(from) = folder_of(&to.path) {
            let _ = link.SetWorkingDirectory(&HSTRING::from(from));
        }
        link.cast::<IPersistFile>()?.Save(&HSTRING::from(file.as_os_str()), true)?;
    }
    Ok(file.to_string_lossy().into_owned())
}

/// Where a shortcut leads, without looking for what has moved.
pub fn target(link: &str) -> Option<String> {
    crate::win::with_shell(|| unsafe {
        let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        shell.cast::<IPersistFile>().ok()?.Load(&HSTRING::from(link), Default::default()).ok()?;
        let mut path = [0u16; 1024];
        shell.GetPath(&mut path, std::ptr::null_mut(), 0).ok()?;
        Some(crate::win::from_wide(&path)).filter(|p| !p.is_empty())
    })
}

/// Whether Windows takes it as a name, and else why not.
pub fn wrong_name(name: &str) -> Option<&'static str> {
    let stem = name.split('.').next().unwrap_or_default().trim().to_uppercase();
    let numbered = |of: &str| stem.strip_prefix(of).is_some_and(|n| n.len() == 1 && n.chars().all(|c| ('1'..='9').contains(&c)));
    match () {
        _ if name.trim().is_empty() => Some("Type a name."),
        _ if name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']) || name.chars().any(char::is_control) => Some("A name cannot have any of these signs: \\ / : * ? \" < > |"),
        _ if name.ends_with(['.', ' ']) => Some("A name cannot end with a dot or a space."),
        _ if ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str()) || numbered("COM") || numbered("LPT") => Some("Windows keeps this name for itself."),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    fn wait(id: u64) -> Done {
        let since = Instant::now();
        loop {
            if let Some(done) = done(id) {
                return done;
            }
            assert!(since.elapsed() < Duration::from_secs(30), "it hangs");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// One after another, as there is only one list of what can be taken back.
    #[test]
    fn work_is_done_and_taken_back() {
        let _alone = alone();
        let folder = Scratch::new("explorer work");
        let path = |p: &str| folder.join(p).to_string_lossy().into_owned();
        let what = |p: &str| vec![What::file(path(p))];
        let is = |p: &str| folder.join(p).exists();
        std::fs::create_dir(folder.join("to")).unwrap();
        std::fs::create_dir(folder.join("many")).unwrap();
        std::fs::write(folder.join(r"many\in.txt"), "in").unwrap();
        std::fs::write(folder.join("a.txt"), "a").unwrap();

        // A folder with something in it is one thing.
        let done = wait(start(Deed::Copy([what("a.txt"), what("many")].concat(), path("to"))));
        assert_eq!(done.trouble, None);
        assert_eq!(done.made.len(), 2, "{:?}", done.made);
        assert!(is(r"to\a.txt") && is(r"to\many\in.txt") && is("a.txt"));
        assert_eq!(can()[0], Some("Copy"));
        wait(undo().unwrap());
        assert!(!is(r"to\a.txt") && !is(r"to\many") && is("a.txt"));
        wait(redo().unwrap());
        assert!(is(r"to\a.txt") && is(r"to\many\in.txt"));
        wait(undo().unwrap());

        // Beside itself it gets another name.
        let done = wait(start(Deed::Copy(what("a.txt"), path(""))));
        assert!(done.made.len() == 1 && done.made[0].ends_with(".txt") && done.made[0] != path("a.txt"), "{:?}", done.made);
        wait(undo().unwrap());

        wait(start(Deed::Move(what("a.txt"), path("to"))));
        assert!(!is("a.txt") && is(r"to\a.txt"));
        wait(undo().unwrap());
        assert!(is("a.txt") && !is(r"to\a.txt"));

        let done = wait(start(Deed::Rename(vec![(What::file(path("a.txt")), "b.txt".into())])));
        assert_eq!(done.made, [path("b.txt")]);
        wait(undo().unwrap());
        assert!(is("a.txt") && !is("b.txt"));

        // Into the Recycle Bin and out again.
        wait(start(Deed::Bin([what("a.txt"), what("many")].concat())));
        assert!(!is("a.txt") && !is("many"));
        wait(undo().unwrap());
        assert!(is("a.txt") && is(r"many\in.txt"));

        let made = wait(start(Deed::NewFolder(path(""), "New folder".into()))).made;
        let again = wait(start(Deed::NewFolder(path(""), "New folder".into()))).made;
        assert!(is("New folder") && made != again && Path::new(&again[0]).is_dir());
        let link = wait(start(Deed::Shortcuts(what("a.txt"), path("to")))).made;
        assert!(link[0].ends_with(".lnk") && Path::new(&link[0]).exists());
        assert_eq!(target(&link[0]), Some(path("a.txt")));

        wait(start(Deed::Destroy(what("to"))));
        assert!(!is("to"));
        assert!(wait(start(Deed::Copy(what("not there"), path("many")))).trouble.is_some());
    }

    #[test]
    fn names_that_windows_does_not_take() {
        for bad in ["", "  ", "a/b", "a:b", "a.", "nul", "Com1.txt", "a\tb"] {
            assert!(wrong_name(bad).is_some(), "{bad}");
        }
        for good in ["a", "a.b", "com10", "نامه.txt", ".git", "a (1)"] {
            assert_eq!(wrong_name(good), None, "{good}");
        }
    }
}
