//! What the bar shows for what is typed: which things, in which order, under which headings.

use crate::i18n::tr;
use crate::search::sums::{self, Answer};
use crate::search::text::{Query, folded};
use crate::search::things::{App, DEEDS, Do, Known, Look, Past};
use crate::search::{File, State};
use std::path::Path;

#[derive(Clone, Debug, PartialEq)]
pub enum Thing {
    Known(Known),
    Do(Do),
    Answer(Answer),
    /// Look these words up on the web.
    Web(String),
}

impl Thing {
    /// The path of a file or folder.
    pub fn path(&self) -> Option<String> {
        match self {
            Thing::Known(Known::File { folder, name, is_folder }) => {
                Some(File { name: name.clone(), folder: folder.clone(), is_folder: *is_folder, score: 0 }.path())
            }
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub thing: Thing,
    /// In the language of the program already.
    pub name: String,
    /// Where it is, or what it is.
    pub note: String,
    pub look: Option<Look>,
    /// Stands in until its icon is there.
    pub glyph: char,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Results {
    pub typed: String,
    pub groups: Vec<(String, Vec<Row>)>,
    /// How the service is. `None` when it does not answer.
    pub state: Option<State>,
}

impl Results {
    pub fn rows(&self) -> impl Iterator<Item = &Row> {
        self.groups.iter().flat_map(|g| &g.1)
    }

    pub fn len(&self) -> usize {
        self.groups.iter().map(|g| g.1.len()).sum()
    }
}

/// How many files are listed at most.
pub const FILES: usize = 40;

fn known_row(what: Known) -> Row {
    let (note, look, glyph) = match &what {
        Known::App { id, .. } => (tr("App"), Look::App(id.clone()), '\u{ECAA}'),
        Known::File { folder, is_folder: true, .. } => (folder.clone(), Look::Folder, '\u{E8B7}'),
        Known::File { folder, name, .. } => {
            let end = Path::new(name).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            (folder.clone(), Look::Ending(end), crate::downloads::Kind::of(name).glyph())
        }
    };
    Row { name: what.name().to_owned(), note, look: Some(look), glyph, thing: Thing::Known(what) }
}

fn deed_row(d: &crate::search::things::Deed) -> Row {
    let note = if matches!(d.what, Do::Ours(_)) { "Power Explorer".to_owned() } else { tr("Action") };
    Row { thing: Thing::Do(d.what), name: tr(d.name), note, look: None, glyph: d.glyph }
}

/// "vs" for "Visual Studio".
fn is_initials(name: &str, typed: &str) -> bool {
    let mut letters = name.split(|c: char| !c.is_alphanumeric()).filter_map(|w| w.chars().next());
    typed.chars().count() > 1 && typed.chars().all(|c| letters.next() == Some(c))
}

/// Puts together what was found. `files` come from the service, the best first.
pub fn build(typed: &str, files: &[File], apps: &[App], past: &Past, state: Option<State>, now: u64) -> Results {
    let mut groups: Vec<(String, Vec<Row>)> = Vec::new();
    let mut add = |title: &str, rows: Vec<Row>| {
        if !rows.is_empty() {
            groups.push((tr(title), rows));
        }
    };
    let query = Query::new(typed);
    if typed.trim().is_empty() {
        add("Recent", past.recent(7).into_iter().map(known_row).collect());
        if past.recent(1).is_empty() {
            add("Power Explorer", DEEDS.iter().filter(|d| matches!(d.what, Do::Ours(_))).map(deed_row).collect());
        }
        return Results { typed: typed.to_owned(), groups, state };
    }
    if let Some(answer) = sums::answer(typed) {
        let row = Row { name: answer.shown.clone(), note: typed.trim().to_owned(), look: None, glyph: '\u{E8EF}', thing: Thing::Answer(answer) };
        add("Answer", vec![row]);
    }

    // Lower is better everywhere.
    let mut all: Vec<(i64, Row)> = Vec::new();
    let whole = folded(typed.trim());
    for app in apps {
        let name = folded(&app.name);
        let Some(score) = query.score(&name).or_else(|| is_initials(&name, &whole).then_some(120)) else { continue };
        let known = Known::App { id: app.id.clone(), name: app.name.clone() };
        all.push((score as i64 - 60 - past.bonus(&known, now) as i64, known_row(known)));
    }
    for d in &DEEDS {
        let (name, also) = (folded(d.name), folded(d.also));
        let shown = folded(&tr(d.name));
        let score = query.score(&shown).or_else(|| query.score(&name)).or_else(|| {
            let fits = query.words.iter().all(|w| also.split(' ').chain(name.split(' ')).any(|a| a.starts_with(w.as_str())));
            fits.then_some(150)
        });
        // One letter would bring up half of them.
        if let Some(score) = score.filter(|_| whole.chars().count() > 1) {
            all.push((score as i64 + 20, deed_row(d)));
        }
    }
    let mut seen = std::collections::HashSet::new();
    for (score, known) in past.matching(&query) {
        // An app that was removed is not offered again.
        if matches!(known, Known::File { .. }) {
            seen.insert(known.clone());
            all.push((score as i64 - 20 - past.bonus(&known, now) as i64, known_row(known)));
        }
    }
    for f in files {
        let known = Known::File { folder: f.folder.clone(), name: f.name.clone(), is_folder: f.is_folder };
        if !seen.contains(&known) {
            all.push((f.score as i64, known_row(known)));
        }
    }
    all.sort_by_key(|(score, _)| *score);
    // The same letters as the last time mean the same thing.
    if let Some(chosen) = past.chosen_for(typed)
        && let Some(at) = all.iter().position(|(_, r)| r.thing == Thing::Known(chosen.clone()))
    {
        let first = all.remove(at);
        all.insert(0, first);
    }
    let mut rows = all.into_iter().map(|(_, r)| r);
    add("Best match", rows.next().into_iter().collect());
    let (mut own, mut deeds, mut found) = (Vec::new(), Vec::new(), Vec::new());
    for row in rows {
        match row.thing {
            Thing::Known(Known::App { .. }) if own.len() < 4 => own.push(row),
            Thing::Do(_) if deeds.len() < 3 => deeds.push(row),
            Thing::Known(Known::File { .. }) if found.len() < FILES => found.push(row),
            _ => {}
        }
    }
    add("Apps", own);
    add("Actions", deeds);
    add("Files", found);
    let few = !groups.iter().any(|g| matches!(g.1[0].thing, Thing::Answer(_))) && groups.iter().map(|g| g.1.len()).sum::<usize>() < 4;
    if few && !query.is_empty() {
        let words = typed.trim().to_owned();
        let row = Row { name: words.clone(), note: tr("Opens your browser"), look: None, glyph: '\u{E774}', thing: Thing::Web(words) };
        groups.push((tr(if groups.is_empty() { "Nothing here has that name. Search the web?" } else { "Search the web" }), vec![row]));
    }
    Results { typed: typed.to_owned(), groups, state }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, score: u32) -> File {
        File { name: name.into(), folder: r"D:\Films".into(), is_folder: false, score }
    }

    fn app(name: &str) -> App {
        App { name: name.into(), id: format!("id.{name}") }
    }

    fn shape(r: &Results) -> Vec<String> {
        r.groups.iter().map(|(t, rows)| format!("{t}: {}", rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>().join(", "))).collect()
    }

    #[test]
    fn things_are_put_in_order() {
        let apps = [app("Paint"), app("Visual Studio Code"), app("Print Tool")];
        let files = [file("paint colours.txt", 30), file("house paint.pdf", 125)];
        let mut past = Past::default();
        let look = |typed: &str, past: &Past| shape(&build(typed, &files, &apps, past, None, 1000));
        assert_eq!(look("paint", &past), ["Best match: Paint", "Files: paint colours.txt, house paint.pdf", "Search the web: paint"]);
        assert_eq!(build("vsc", &[], &apps, &past, None, 0).rows().next().unwrap().name, "Visual Studio Code");
        // What was chosen for these letters is first the next time, and is not listed twice.
        let known = Known::File { folder: r"D:\Films".into(), name: "house paint.pdf".into(), is_folder: false };
        past.note("paint", &known, 900);
        assert_eq!(look("paint", &past), ["Best match: house paint.pdf", "Apps: Paint", "Files: paint colours.txt", "Search the web: paint"]);
        assert_eq!(look("", &past), ["Recent: house paint.pdf"]);
    }

    #[test]
    fn sums_deeds_and_dead_ends() {
        let past = Past::default();
        let look = |typed: &str| shape(&build(typed, &[], &[], &past, None, 0));
        assert_eq!(look("2+3")[0], "Answer: 5");
        assert_eq!(look("shut")[0], "Best match: Shut down the computer");
        assert_eq!(look("reboot")[0], "Best match: Restart the computer");
        assert_eq!(look("خاموش")[0], "Best match: Shut down the computer");
        assert_eq!(look("zzqx"), ["Nothing here has that name. Search the web?: zzqx"]);
        assert!(look("s").len() == 1);
        // Before anything was opened, it is not empty either.
        assert!(look("")[0].starts_with("Power Explorer: Files, Music player"), "{}", look("")[0]);
        assert_eq!(look("wallp")[0], "Best match: Wallpapers");
        assert_eq!(look("unpack")[0], "Best match: Archives");
        // Each of our apps has its own word, and with it its own icon.
        let ours: Vec<_> = DEEDS.iter().filter_map(|d| if let Do::Ours(word) = d.what { Some(crate::pages::Nav::of(word).app_icon()) } else { None }).collect();
        let icons: std::collections::HashSet<_> = ours.iter().collect();
        assert_eq!(icons.len(), ours.len());
        assert!(Do::ShutDown.is_grave() && !Do::Lock.is_grave());
    }
}
