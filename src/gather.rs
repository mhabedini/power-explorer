//! All posts of a profile, as they come bit by bit while the extension scrolls through it. The browser starts this program
//! for each part. The first opens the small window, and the others are added there. Once the user has pressed Download, the
//! rest goes to the downloads by itself.

use crate::browser::{Page, Thing};
use crate::tray::Ask;
use crate::{catch, places};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::path::PathBuf;
use std::time::Duration;

/// What became of the small window.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Stand {
    /// It is open, and the user has not decided yet.
    #[default]
    Asks,
    /// Everything goes into this folder, and this group.
    Goes(PathBuf, String),
    /// It was closed.
    Closed,
}

/// What the parts have in common, kept in a small file.
#[derive(Default, Serialize, Deserialize)]
struct Gathered {
    stand: Stand,
    /// What the window has not taken yet.
    waiting: Vec<Thing>,
    ended: bool,
}

fn folder() -> PathBuf {
    crate::scratch::home("gathering").unwrap_or_else(|| places::data().join("gathering"))
}

fn place(run: &str) -> Option<PathBuf> {
    let fine = (8..=40).contains(&run.len()) && run.bytes().all(|b| b.is_ascii_alphanumeric());
    fine.then(|| folder().join(run))
}

/// One at a time, as the window and the browser may come at once. `None` when there is no such file and `act` has none
/// to begin with. What `act` leaves is kept, or the file is taken away.
fn with<T>(run: &str, act: impl FnOnce(&mut Option<Gathered>) -> T) -> Option<T> {
    let path = place(run)?;
    std::fs::create_dir_all(path.parent()?).ok()?;
    let guard = File::create(path.with_extension("lock")).ok()?;
    guard.lock().ok()?;
    let file = path.with_extension("json");
    let mut now = std::fs::read(&file).ok().and_then(|text| serde_json::from_slice(&text).ok());
    let done = act(&mut now);
    match &now {
        Some(now) => places::write_safely(&file, &serde_json::to_vec(now).ok()?).ok()?,
        None => {
            let _ = std::fs::remove_file(&file);
        }
    }
    Some(done)
}

/// Those that no end came to, as when the browser was closed.
fn sweep() {
    let Ok(all) = std::fs::read_dir(folder()) else { return };
    for file in all.flatten() {
        let old = file.metadata().and_then(|m| m.modified()).is_ok_and(|at| at.elapsed().is_ok_and(|e| e > Duration::from_secs(24 * 3600)));
        if old {
            let _ = std::fs::remove_file(file.path());
        }
    }
}

/// Takes a part from the browser. `false` when no more is wanted. `open` opens the small window with it.
pub fn take(page: Page, open: impl FnOnce(&Page) -> bool, give: impl FnOnce(&Ask) -> bool) -> bool {
    let (run, ended) = (page.run.clone(), !page.more);
    let mut page = Some(page);
    let stand = with(&run, |now| match now {
        None => {
            *now = Some(Gathered { ended, ..Default::default() });
            None
        }
        Some(g) => {
            g.ended |= ended;
            if g.stand == Stand::Asks {
                g.waiting.extend(page.take().into_iter().flat_map(|p| p.things));
            }
            let stand = g.stand.clone();
            if ended && stand != Stand::Asks {
                *now = None;
            }
            Some(stand)
        }
    });
    match (stand, page) {
        (None, _) => false,
        (Some(None), page) => {
            sweep();
            let done = page.is_some_and(|p| open(&p));
            if !done {
                with(&run, |now| *now = None);
            }
            done
        }
        (Some(Some(Stand::Goes(folder, group))), Some(page)) => {
            let all = catch::rest(page, &group);
            all.is_empty() || give(&Ask::Fetch(all, folder))
        }
        (Some(Some(stand)), _) => stand == Stand::Asks,
    }
}

/// For the window: what came since it last asked, and whether that was the end.
pub fn news(run: &str) -> (Vec<Thing>, bool) {
    // Most times there is nothing, and then nothing is written.
    let now = place(run).and_then(|p| std::fs::read(p.with_extension("json")).ok()).and_then(|t| serde_json::from_slice::<Gathered>(&t).ok());
    match now {
        Some(g) if g.waiting.is_empty() => (Vec::new(), g.ended),
        _ => with(run, |now| now.as_mut().map(|g| (std::mem::take(&mut g.waiting), g.ended))).flatten().unwrap_or((Vec::new(), true)),
    }
}

/// The user has decided. Gives what came in the last moment.
pub fn decide(run: &str, stand: Stand) -> Vec<Thing> {
    with(run, |now| {
        let mut g = now.take()?;
        let left = std::mem::take(&mut g.waiting);
        g.stand = stand;
        // After the end nobody asks any more.
        *now = (!g.ended).then_some(g);
        Some(left)
    })
    .flatten()
    .unwrap_or_default()
}

/// The window is gone. When nothing was decided, no more is wanted.
pub fn leave(run: &str) {
    with(run, |now| {
        if let Some(g) = now
            && g.stand == Stand::Asks
        {
            (g.stand, g.waiting) = (Stand::Closed, Vec::new());
            if g.ended {
                *now = None;
            }
        }
    });
}

/// The most that comes in one message.
pub const PART: usize = 1000;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tray::Handed;

    fn part(run: &str, codes: &[&str], more: bool) -> Page {
        let post = serde_json::json!({ "user": { "username": "a.friend" }, "caption": { "text": "Day" }, "image_versions2": { "candidates": [{ "url": "https://scontent-x.cdninstagram.com/v/1.jpg", "width": 1080, "height": 1080 }] } });
        let things = codes.iter().map(|c| Thing { what: Handed { link: format!("https://www.instagram.com/p/{c}/"), post: Some(post.clone()), ..Default::default() }, ..Default::default() }).collect();
        Page { title: "a.friend".into(), profile: true, run: run.into(), more, things }
    }

    fn quiet(_: &Ask) -> bool {
        panic!("nothing may be downloaded yet")
    }

    #[test]
    fn posts_that_come_later_follow_the_first() {
        let run = format!("test{}", std::process::id());
        assert!(take(part(&run, &["GATHER1"], true), |p| p.things.len() == 1, quiet), "the first opens the window");
        let shut = |_: &Page| panic!("there is a window already");
        assert!(take(part(&run, &["GATHER2", "GATHER3"], true), shut, quiet));
        assert_eq!((news(&run).0.len(), news(&run)), (2, (Vec::new(), false)));
        assert!(take(part(&run, &["GATHER4"], true), shut, quiet));
        let folder = PathBuf::from(r"C:\films\a.friend");
        assert_eq!(decide(&run, Stand::Goes(folder.clone(), "a.friend".into())).len(), 1, "what the window had not seen yet");
        leave(&run);
        let mut got = None;
        assert!(take(part(&run, &["GATHER5", "GATHER6"], true), shut, |ask| {
            got = Some(ask.clone());
            true
        }));
        let Some(Ask::Fetch(all, to)) = got else { panic!("nothing came") };
        assert_eq!((all.len(), to), (2, folder));
        assert!(all.iter().all(|h| h.group == "a.friend" && h.post.is_some() && h.name.ends_with(".jpg")) && all[0].name != all[1].name, "{all:?}");
        assert!(take(part(&run, &[], false), shut, quiet));
        assert!(!place(&run).unwrap().with_extension("json").exists());
        let _ = std::fs::remove_file(place(&run).unwrap().with_extension("lock"));
    }

    #[test]
    fn a_closed_window_wants_no_more() {
        let run = format!("shut{}", std::process::id());
        assert!(take(part(&run, &["GATHER1"], true), |_| true, quiet));
        leave(&run);
        assert!(!take(part(&run, &["GATHER2"], true), |_| true, quiet));
        assert!(!take(part(&run, &[], false), |_| true, quiet));
        assert!(!place(&run).unwrap().with_extension("json").exists());
        let _ = std::fs::remove_file(place(&run).unwrap().with_extension("lock"));
        assert!(place("../../x.y.zzzz").is_none() && !take(part("a b", &["GATHER1"], true), |_| true, quiet));
    }
}
