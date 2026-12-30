use super::*;
use crate::scratch::Scratch;
use std::io::{BufRead, BufReader};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

fn version(text: &str) -> Version {
    Version::read(text).unwrap()
}

#[test]
fn versions_come_in_order() {
    let all = ["0.1.0", "v0.1.1", "0.2.0-beta.1", "0.2.0", "0.10.0", "1.0.0"].map(version);
    assert!(all.is_sorted_by(|a, b| a < b));
    assert_eq!(version("v0.10.2").to_string(), "0.10.2");
    for wrong in ["", "v", "1.2", "1.2.3.4", "1.x.3", "nightly", "-1.0.0"] {
        assert_eq!(Version::read(wrong), None, "{wrong}");
    }
    assert!(Version::own() > version("0.0.1"));
}

#[test]
fn what_is_new_is_read_from_the_text() {
    let body = "Thanks to all!\r\n\r\n## New\r\n- **Updates.** Tells you of a [new version](https://example.com),\r\n  and installs it\r\n* With `Ctrl+K`\r\n\r\n\
        ### Better:\r\n- Faster\r\n\r\nNot in a list\r\n### Fixed\r\n- **Search**: right icons\r\n## What's Changed\r\n- by @somebody in https://github.com/x\r\n";
    let of = |kind, title: &str, text: &str| Change { kind, title: title.into(), text: text.into() };
    assert_eq!(
        changes(body),
        [
            of(Kind::New, "Updates", "Tells you of a new version, and installs it"),
            of(Kind::New, "", "With Ctrl+K"),
            of(Kind::Better, "", "Faster"),
            of(Kind::Fixed, "Search", "right icons"),
        ]
    );
    assert!(changes("").is_empty() && changes("Only words").is_empty());
    assert_eq!(plain("a [b and c"), "a [b and c");
    assert_eq!(plain(&"x".repeat(5000)).chars().count(), 400);
    assert_eq!(changes(&format!("# New\n{}", "- a\n".repeat(500))).len(), 80);
}

/// As the program shows it, `CHANGELOG.md` has something for this version, or its release would come without a word.
#[test]
fn this_version_says_what_is_new() {
    let all = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("CHANGELOG.md")).unwrap().replace("\r\n", "\n");
    let own = format!("\n## {}\n", env!("CARGO_PKG_VERSION"));
    let text = all.split_once(&own).expect("the version of Cargo.toml has a heading").1;
    let text = text.split("\n## ").next().unwrap();
    assert!(!changes(text).is_empty());
}

const SUM: &str = "5a145656d5067144001bfce6648767fd3254599aa736f1ffdb7fb907760b8ca1";

fn release(tag: &str, body: &str, more: &str) -> String {
    let link = format!("https://github.com/x/y/releases/download/{tag}/{SETUP}");
    format!(
        r###"{{"tag_name":"{tag}","body":{},"html_url":"https://github.com/x/y/releases/tag/{tag}","assets":[
            {{"name":"FirefoxExtension.zip","size":3,"digest":null,"browser_download_url":"https://github.com/x"}},
            {{"name":"{SETUP}","size":70,"digest":"sha256:{SUM}","browser_download_url":"{link}"}}]{more}}}"###,
        serde_json::to_string(body).unwrap()
    )
}

fn chosen(all: &[String], own: &str) -> Option<Next> {
    choose(serde_json::from_str(&format!("[{}]", all.join(","))).unwrap(), version(own), FROM)
}

#[test]
fn the_newest_finished_version_is_offered() {
    let all = [
        release("v0.2.0", "## New\n- two", ""),
        release("v0.4.0", "", r#","draft":true"#),
        release("v0.4.0-beta.1", "", r#","prerelease":true"#),
        release("v0.3.0", "## New\n- three\n## Fixed\n- a crash", ""),
        release("nightly", "", ""),
        release("v0.1.0", "## New\n- one", ""),
    ];
    let next = chosen(&all, "0.1.0").unwrap();
    assert_eq!((next.version.as_str(), next.size, next.sha256.as_str()), ("0.3.0", 70, SUM));
    assert_eq!(next.of(Kind::New).map(|c| c.text.as_str()).collect::<Vec<_>>(), ["three", "two"], "all that is new since the own version");
    assert_eq!(next.of(Kind::Fixed).count(), 1);
    assert!(next.page.ends_with("/tag/v0.3.0") && next.link.contains("/download/v0.3.0/"));
    assert_eq!(chosen(&all, "0.2.0").unwrap().changes.len(), 2);
    assert_eq!(chosen(&all, "0.3.0"), None);
    assert_eq!(chosen(&[], "0.3.0"), None);
    assert_eq!(chosen(&all, "0.3.0-beta.2").unwrap().version, "0.3.0", "a beta gets the finished one");
}

#[test]
fn only_a_whole_setup_from_github_counts() {
    let good = release("v0.3.0", "", "");
    for (from, to) in [
        ("https://github.com/x/y/releases/download", "http://github.com/x/y/releases/download"),
        ("https://github.com/x/y/releases/download", "https://github.com.example.com/x"),
        (SETUP, "Another.exe"),
        (SUM, "5a14"),
        ("sha256:", "md5:"),
        ("\"size\":70", "\"size\":0"),
    ] {
        let bad = good.replace(from, to);
        assert_ne!(bad, good);
        assert_eq!(chosen(std::slice::from_ref(&bad), "0.1.0"), None, "{from} as {to}");
        // One before it that has its setup is offered in its place.
        assert_eq!(chosen(&[bad, release("v0.2.0", "", "")], "0.1.0").unwrap().version, "0.2.0");
    }
}

#[test]
fn what_is_remembered_fits_the_version_that_runs() {
    let next = chosen(&[release("v0.3.0", "## New\n- three", "")], "0.1.0");
    let kept = Kept { next, ran: "0.1.0".into(), ..Default::default() };
    let same = kept.clone().at(version("0.1.0"));
    assert!(same.next.is_some() && !same.fresh);
    // The first start of the new version tells what is new, until that was seen.
    let new = kept.clone().at(version("0.3.0"));
    assert!(new.fresh && new.next.is_some() && new.ran == "0.3.0");
    assert!(new.clone().at(version("0.3.0")).fresh);
    let newer = new.at(version("0.4.0"));
    assert!(!newer.fresh && newer.next.is_none());
    // Someone took another version by hand.
    let between = kept.clone().at(version("0.2.0"));
    assert!(!between.fresh && between.next.is_some());
    assert_eq!(Kept::default().at(version("0.3.0")), Kept { ran: "0.3.0".into(), ..Default::default() });

    let kept = Kept { asked: 1_000_000, ..Default::default() };
    assert!(!kept.is_due(1_000_000 + DAY - 1) && kept.is_due(1_000_000 + DAY) && kept.is_due(1_000_000 - DAY));
    assert!(!Kept { look: false, ..kept }.is_due(9_000_000));
    assert_eq!(serde_json::from_str::<Kept>("{}").unwrap(), Kept::default(), "it looks unless told not to");
}

/// Gives each path its answer: the code, and the bytes. More bytes may be announced than come.
fn serve(answer: impl Fn(&str) -> (u16, Vec<u8>, usize) + Send + 'static) -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let asked = Arc::new(AtomicUsize::new(0));
    let count = asked.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut lines = BufReader::new(stream.try_clone().unwrap()).lines().map_while(Result::ok);
            let first = lines.next().unwrap_or_default();
            lines.by_ref().take_while(|l| !l.is_empty()).for_each(drop);
            count.fetch_add(1, Relaxed);
            let (code, bytes, said) = answer(first.split(' ').nth(1).unwrap_or_default());
            let _ = write!(stream, "HTTP/1.1 {code} X\r\nContent-Length: {said}\r\nConnection: close\r\n\r\n");
            let _ = stream.write_all(&bytes);
        }
    });
    (address, asked)
}

#[test]
fn github_is_asked_and_understood() {
    let (address, _) = serve(|path| match path {
        "/list" => (200, format!("[{}]", release("v9.0.0", "## New\n- nine", "")).into_bytes()),
        "/empty" => (200, b"[]".to_vec()),
        "/odd" => (200, b"<html>".to_vec()),
        "/busy" => (403, Vec::new()),
        _ => (404, Vec::new()),
    }
    .into_answer());
    let ask = |path: &str| ask(&format!("{address}{path}"), FROM, version("0.1.0"));
    assert_eq!(ask("/list").unwrap().unwrap().version, "9.0.0");
    assert_eq!(ask("/empty"), Ok(None));
    assert!(ask("/odd").unwrap_err().starts_with("GitHub does not answer"));
    assert!(ask("/busy").unwrap_err().contains("too many requests"));
    assert!(ask("/none").unwrap_err().contains("no version"));
    let nobody = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    assert!(super::ask(&format!("http://{nobody}/"), FROM, version("0.1.0")).unwrap_err().contains("could not be reached"));
}

trait Answer {
    fn into_answer(self) -> (u16, Vec<u8>, usize);
}

impl Answer for (u16, Vec<u8>) {
    fn into_answer(self) -> (u16, Vec<u8>, usize) {
        let length = self.1.len();
        (self.0, self.1, length)
    }
}

#[test]
fn a_setup_arrives_whole_or_not_at_all() {
    let folder = Scratch::new("update");
    let (exe, setup) = (folder.join("program.exe"), folder.join("setup.exe"));
    std::fs::write(&exe, "the program").unwrap();
    crate::payload::join(&exe, &[("a.dll".to_owned(), (0..300_000u32).map(|n| (n * n >> 3) as u8).collect())], &setup).unwrap();
    let good = std::fs::read(&setup).unwrap();
    let sum = sums::of(&setup, Sum::Sha256, |_| true).unwrap();
    let mut changed = good.clone();
    changed[3] ^= 1;
    let plain = folder.join("plain.exe");
    std::fs::write(&plain, "another program").unwrap();
    let plain_sum = sums::of(&plain, Sum::Sha256, |_| true).unwrap();
    let size = good.len();
    let (address, asked) = serve(move |path| match path {
        "/good" => (200, good.clone(), size),
        "/changed" => (200, changed.clone(), size),
        "/short" => (200, good[..size / 2].to_vec(), size),
        "/long" => (200, [good.clone(), good.clone()].concat(), size * 2),
        "/plain" => (200, b"another program".to_vec(), 15),
        _ => (404, Vec::new(), 0),
    });
    let next = |path: &str| Next {
        version: "0.3.0".into(),
        changes: Vec::new(),
        page: PAGE.into(),
        size: size as u64,
        link: format!("{address}{path}"),
        sha256: sum.clone(),
    };
    let to = folder.join("update");
    let nothing_left = || std::fs::read_dir(&to).unwrap().count() == 0;
    for bad in ["/changed", "/short", "/long", "/none"] {
        let why = fetch(&next(bad), &to, |_| true).map(drop).unwrap_err();
        assert!(why.contains("Try again") && nothing_left(), "{bad}: {why}");
    }
    assert_eq!(fetch(&next("/good"), &to, |_| false).map(drop), Err(String::new()), "stopped by the user");
    assert!(nothing_left());
    // The right bytes, but not a setup.
    let not_ours = Next { size: 15, sha256: plain_sum, ..next("/plain") };
    assert!(fetch(&not_ours, &to, |_| true).is_err() && nothing_left());

    let most = AtomicUsize::new(0);
    let (file, held) = fetch(&next("/good"), &to, |n| most.fetch_max(n as usize, Relaxed) < usize::MAX).unwrap();
    assert_eq!((file.file_name().unwrap().to_str().unwrap(), most.load(Relaxed)), ("PowerExplorerSetup-0.3.0.exe", size));
    // While it is held it can be read, but nobody can put something else in its place.
    assert_eq!(std::fs::read(&file).unwrap().len(), size);
    assert!(std::fs::write(&file, "bad").is_err() && std::fs::remove_file(&file).is_err());
    assert!(std::fs::rename(&file, folder.join("away.exe")).is_err() && std::fs::rename(&exe, &file).is_err());
    drop(held);
    // It is not downloaded twice, but one that was changed since is.
    let before = asked.load(Relaxed);
    drop(fetch(&next("/good"), &to, |_| true).unwrap());
    assert_eq!(asked.load(Relaxed), before);
    std::fs::write(&file, vec![0; size]).unwrap();
    drop(fetch(&next("/good"), &to, |_| true).unwrap());
    assert_eq!(asked.load(Relaxed), before + 1);

    clean(&to, version("0.2.0"));
    assert!(file.exists(), "it is still to be installed");
    clean(&to, version("0.3.0"));
    assert!(!to.exists());
}

/// `cargo test asks_the_real_github -- --ignored --nocapture`: the list of a project with releases is understood, and what
/// our own says today.
#[test]
#[ignore]
fn asks_the_real_github() {
    let other = "https://api.github.com/repos/BurntSushi/ripgrep/releases?per_page=30";
    assert_eq!(ask(other, FROM, version("0.0.1")), Ok(None), "it has no setup of ours");
    println!("{:?}", ask(LIST, FROM, version("0.0.1")));
}

/// `TOOLBOX_UPDATES=<address of a list> cargo test the_whole_way_to_the_setup -- --ignored`, by itself: asks for the list, and
/// downloads what is new, up to the moment where the setup would start.
#[test]
#[ignore]
fn the_whole_way_to_the_setup() {
    let home = Scratch::new("update way");
    places::keep_apart(&home);
    let until = |done: &dyn Fn(&Stage) -> bool| {
        let since = Instant::now();
        while !with(|s| done(&s.stage)) {
            assert!(since.elapsed() < Duration::from_secs(60), "it stays at {:?}", with(|s| s.stage.clone()));
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    look(true);
    until(&|s| *s != Stage::Asking);
    let next = with(|s| s.kept.next.clone()).expect("a newer version");
    assert!(next.of(Kind::New).count() > 0 && with(|s| s.stage == Stage::Rest));
    // Stopped by the user, nothing is left; then all of it.
    go();
    until(&|s| matches!(s, Stage::Loading(n) if *n > 0));
    stop();
    until(&|s| *s == Stage::Rest);
    assert_eq!(std::fs::read_dir(folder()).unwrap().count(), 0);
    go();
    until(&|s| *s == Stage::Installing);
    let setup = folder().join(format!("PowerExplorerSetup-{}.exe", next.version));
    assert!(is_whole(&setup, &next) && std::fs::remove_file(&setup).is_err(), "it is held");
    until(&|s| *s == Stage::Rest);
}
