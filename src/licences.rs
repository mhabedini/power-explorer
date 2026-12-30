//! Writes `third-party-licences.txt`: which work of others is compiled into the program and into its library for
//! File Explorer, and the licence texts that ask to go along. The setup brings it into every installation.
//!
//! All of it is read from the crates as Cargo keeps them on this computer, and from the installed Rust. The program
//! itself has none of this, only the tests. One of them makes the text again and compares.

use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::process::Command;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");
const TARGET: &str = "x86_64-pc-windows-msvc";
/// The program, and its library for File Explorer.
const MANIFESTS: [&str; 2] = ["Cargo.toml", "preview/Cargo.toml"];

/// Crates of Rust's own library that are in a program for Windows. It names many more, also those of its tests.
const IN_STD: [&str; 5] = ["cfg-if", "hashbrown", "libm", "rustc-demangle", "windows-link"];
/// Who wrote it, as its COPYRIGHT says.
const STD_BY: &str = "Copyright (c) The Rust Project Developers (see https://thanks.rust-lang.org)
Copyright (c) 2014 Alex Crichton
Copyright (c) 2019 The Crossbeam Project Developers
Copyright (c) 2003-2019 University of Illinois at Urbana-Champaign";

/// Licence files under a name that does not say so.
const ALSO: [(&str, &str); 1] = [("epaint_default_fonts", "fonts/Hack-Regular.txt")];

/// Crates without a licence file whose licence is not the Apache License: whose they are. The first two lines are from the
/// repositories of the crates, the third has none there either.
const WHOSE: [(&str, &str); 3] = [
    ("assert_cfg", "Copyright (c) 2022 Matias Rodriguez."),
    ("governor", "Copyright (c) 2023 Andreas Fuchs"),
    ("safer-bytes", "Copyright (c) the authors of safer-bytes (https://github.com/danieleades/safer-bytes)"),
];
/// Crates without a licence file that share their repository, and so its licence, with one that has it.
const SHARED: [(&str, &str); 1] = [("alloc-stdlib", "alloc-no-stdlib")];

const ZLIB: &str = "This software is provided 'as-is', without any express or implied warranty. In no event will the authors be held liable for any damages arising from the use of this software.

Permission is granted to anyone to use this software for any purpose, including commercial applications, and to alter it and redistribute it freely, subject to the following restrictions:

1. The origin of this software must not be misrepresented; you must not claim that you wrote the original software. If you use this software in a product, an acknowledgment in the product documentation would be appreciated but is not required.

2. Altered source versions must be plainly marked as such, and must not be misrepresented as being the original software.

3. This notice may not be removed or altered from any source distribution.";

struct Crate {
    name: String,
    version: String,
    licence: String,
    address: String,
    folder: PathBuf,
}

/// A licence text, and where it is from.
struct Text {
    from: String,
    text: String,
}

fn run(program: &str, words: &[&str]) -> String {
    let done = Command::new(program).args(words).current_dir(ROOT).output().unwrap_or_else(|e| panic!("{program}: {e}"));
    assert!(done.status.success(), "{program} {words:?}: {}", String::from_utf8_lossy(&done.stderr));
    String::from_utf8(done.stdout).unwrap()
}

/// What Cargo compiles into the program for Windows. Tools that only build or test it are left out, but not macros: they
/// write code into it.
fn crates(manifest: &str) -> Vec<Crate> {
    let cargo = std::env::var("CARGO").unwrap_or("cargo".into());
    let common = ["--offline", "--locked", "--manifest-path", manifest];
    let tree = |edges: &str| {
        let words = [&["tree"], &common[..], &["--target", TARGET, "-e", edges, "--prefix", "none", "-f", "{p}"]].concat();
        let named = |line: &str| line.split(' ').take(2).map(str::to_owned).collect::<Vec<_>>().join(" ");
        run(&cargo, &words).lines().filter(|l| !l.is_empty()).map(|l| (named(l), l.contains("(proc-macro)"))).collect::<Vec<_>>()
    };
    let words = [&["metadata"], &common[..], &["--filter-platform", TARGET, "--format-version", "1"]].concat();
    let (inside, with_macros, about) = std::thread::scope(|s| {
        let (a, b) = (s.spawn(|| tree("normal,no-proc-macro")), s.spawn(|| tree("normal")));
        let about: Value = serde_json::from_str(&run(&cargo, &words)).unwrap();
        (a.join().unwrap(), b.join().unwrap(), about)
    });
    let wanted: BTreeSet<String> = inside.into_iter().chain(with_macros.into_iter().filter(|(_, is_macro)| *is_macro)).map(|(name, _)| name).collect();
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    let all = about["packages"].as_array().unwrap().iter();
    // What has no source is our own.
    let found: Vec<Crate> = all
        .filter(|p| p["source"].is_string() && wanted.contains(&format!("{} v{}", text(&p["name"]), text(&p["version"]))))
        .map(|p| Crate {
            name: text(&p["name"]),
            version: text(&p["version"]),
            licence: text(&p["license"]).replace(" / ", " OR ").replace('/', " OR "),
            address: format!("https://crates.io/crates/{}/{}", text(&p["name"]), text(&p["version"])),
            folder: Path::new(p["manifest_path"].as_str().unwrap()).parent().unwrap().to_owned(),
        })
        .collect();
    assert_eq!(found.len() + 1, wanted.len(), "{manifest}: Cargo's two lists differ");
    found
}

// --- Texts ---

/// Only the letters and digits, to find the same text in another layout.
fn key(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
        } else if !out.ends_with(' ') {
            out.push(' ');
        }
    }
    out.trim().replace("https ", "http ")
}

/// A line that names whose a work is, not one of a licence that speaks of copyright.
fn is_copyright(line: &str) -> bool {
    let line = line.to_ascii_lowercase();
    let first = line.trim_start_matches(['*', '-', '/', ' ']).strip_prefix("copyright");
    first.is_some_and(|rest| ![" notice", " holder", " and ", " owner"].iter().any(|w| rest.starts_with(w))) || line.contains("copyright (c) ")
}

/// A licence text as whose it is and the words of the licence, which are the same for many.
fn split(text: &str) -> (String, String) {
    let lines: Vec<&str> = text.lines().collect();
    let whole = || (String::new(), text.to_owned());
    // Its agreement begins before the words that others begin with.
    if key(text).contains("unicode license v3") {
        return whole();
    }
    let at = |words: &str| lines.iter().position(|l| key(l).starts_with(words));
    let is_title = |l: &str| {
        let key = key(l);
        let name = key.trim_start_matches("the ");
        key.is_empty() || ["mit license", "mit license mit", "isc license", "isc license isc", "zlib license", "apache license", "version 2 0 january 2004", "http www apache org licenses", "http www apache org licenses license 2 0"].contains(&name)
            || name.starts_with("bsd ") && name.len() < 40
    };
    let whose = |lines: &[&str]| tidy(&lines.iter().filter(|l| !is_title(l)).copied().collect::<Vec<_>>().join("\n"));
    if let (Some(start), Some(end)) = (at("terms and conditions for use reproduction"), at("end of terms and conditions")) {
        // Behind it stands how to use it. Some filled in their name there, and that is kept.
        let (names, rest): (Vec<&str>, Vec<&str>) = lines[end + 1..].iter().partition(|l| is_copyright(l));
        let names: Vec<&str> = names.into_iter().filter(|l| !l.contains("yyyy")).collect();
        let before = whose(&lines[..start]);
        if start > end || !APPENDIX.contains(&key(&rest.join("\n"))) || before.lines().count() > 6 {
            return whole();
        }
        let whose = [before, whose(&names)].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n");
        return (whose, format!("Apache License\nVersion 2.0, January 2004\nhttp://www.apache.org/licenses/\n\n{}", lines[start..=end].join("\n")));
    }
    match lines.iter().position(|l| begins(l) || l.trim_start().to_ascii_lowercase().starts_with("this software is provided 'as-is'")) {
        Some(start) if whose(&lines[..start]).lines().count() <= 15 => (whose(&lines[..start]), lines[start..].join("\n")),
        _ => whole(),
    }
}

/// What stands behind the terms of the Apache License, without its line for the name.
const APPENDIX: &str = "appendix how to apply the apache license to your work to apply the apache license to your work attach the following \
boilerplate notice with the fields enclosed by brackets replaced with your own identifying information don t include the brackets the text \
should be enclosed in the appropriate comment syntax for the file format we also recommend that a file or class name and description of \
purpose be included on the same printed page as the copyright notice for easier identification within third party archives licensed under \
the apache license version 2 0 the license you may not use this file except in compliance with the license you may obtain a copy of the \
license at http www apache org licenses license 2 0 unless required by applicable law or agreed to in writing software distributed under \
the license is distributed on an as is basis without warranties or conditions of any kind either express or implied see the license for \
the specific language governing permissions and limitations under the license";

/// The licences in a text, by the names that crates use for them. The program is under the GPL 3, and by the list of the
/// Free Software Foundation (gnu.org/licenses/license-list.html) all of these may be in such a program. The last two are
/// for fonts, which keep them beside it. Another licence is not known here, so a crate that has only that makes the tests
/// fail until somebody looked.
fn kinds(text: &str) -> BTreeSet<&'static str> {
    let key = key(text);
    let has = |words: &str| key.contains(words);
    let mut found = BTreeSet::new();
    let mut add = |is: bool, name| is.then(|| found.insert(name));
    let mit = has("permission is hereby granted free of charge to any person obtaining a copy of this software");
    add(mit && has("the above copyright notice"), "MIT");
    add(mit && !has("the above copyright notice"), "MIT-0");
    add(has("apache license version 2 0 january 2004") && has("grant of patent license"), "Apache-2.0");
    let bsd = has("redistribution and use in source and binary forms");
    let third = has("endorse or promote");
    add(bsd, "BSD-2-Clause");
    add(bsd && third, "BSD-3-Clause");
    let isc = has("distribute this software for any purpose with or without fee is hereby granted");
    add(isc && has("granted provided that the above copyright notice"), "ISC");
    add(isc && !has("granted provided"), "0BSD");
    add(has("altered source versions must be plainly marked as such"), "Zlib");
    add(has("unicode license v3"), "Unicode-3.0");
    add(has("mozilla public license version 2 0"), "MPL-2.0");
    add(has("boost software license version 1 0"), "BSL-1.0");
    add(has("cc0 1 0 universal"), "CC0-1.0");
    add(has("this is free and unencumbered software"), "Unlicense");
    add(has("sil open font license version 1 1"), "OFL-1.1");
    add(has("ubuntu font licence version 1 0"), "Ubuntu-font-1.0");
    found
}

/// Whether these texts are enough for a licence such as `(MIT OR Apache-2.0) AND Unicode-3.0`.
fn enough(licence: &str, have: &BTreeSet<&str>) -> bool {
    fn either(words: &mut std::iter::Peekable<std::vec::IntoIter<String>>, have: &BTreeSet<&str>) -> bool {
        let mut any = false;
        loop {
            let mut all = true;
            loop {
                all &= match words.next().as_deref() {
                    Some("(") => {
                        let inner = either(words, have);
                        words.next();
                        inner
                    }
                    name => name.is_some_and(|n| have.contains(n)),
                };
                if words.next_if(|w| w == "AND").is_none() {
                    break;
                }
            }
            any |= all;
            if words.next_if(|w| w == "OR").is_none() {
                return any;
            }
        }
    }
    let words = licence.replace('(', " ( ").replace(')', " ) ");
    let words: Vec<String> = words.split_whitespace().map(str::to_owned).collect();
    either(&mut words.into_iter().peekable(), have)
}

/// All files below, without those that only test or show a crate.
fn files(folder: &Path, found: &mut Vec<PathBuf>) {
    const NOT: [&str; 11] = ["tests", "test", "testing", "benches", "benchmarks", "examples", "fuzz", "fuzzing", "docs", "webui", "target"];
    let mut all: Vec<_> = std::fs::read_dir(folder).unwrap().flatten().collect();
    all.sort_by_key(|e| e.file_name());
    for entry in all {
        if !entry.file_type().unwrap().is_dir() {
            if entry.file_name() != "build.rs" {
                found.push(entry.path());
            }
        } else if !NOT.contains(&&*entry.file_name().to_string_lossy()) {
            files(&entry.path(), found);
        }
    }
}

fn is_licence(name: &str) -> bool {
    const NAMES: [&str; 10] = ["license", "licence", "copying", "copyright", "notice", "unlicense", "patents", "authors", "ofl.", "ufl."];
    let name = name.to_ascii_lowercase();
    !name.ends_with(".rs") && (NAMES.iter().any(|n| name.starts_with(n)) || name.contains("license") || name.contains("licence"))
}

fn read(file: &Path) -> String {
    String::from_utf8_lossy(&std::fs::read(file).unwrap_or_else(|e| panic!("{}: {e}", file.display()))).replace("\r\n", "\n").replace('\r', "\n")
}

/// The licence files of a crate, and the notices of others at the top of its source files.
fn texts(c: &Crate) -> Vec<Text> {
    let mut all = Vec::new();
    files(&c.folder, &mut all);
    let inside = |file: &Path| file.strip_prefix(&c.folder).unwrap().to_string_lossy().replace('\\', "/");
    let (named, others): (Vec<_>, Vec<_>) =
        all.into_iter().partition(|f| is_licence(&f.file_name().unwrap().to_string_lossy()) || ALSO.contains(&(&*c.name, &*inside(f))));
    let mut found: Vec<Text> = named
        .iter()
        // Packed for the program, and read by `two_face` below.
        .filter(|f| f.extension().is_none_or(|e| e != "bin"))
        .map(|f| Text { from: inside(f), text: read(f) })
        // Some offer it beside another licence, which is the one we take.
        .filter(|t| !key(&t.text).starts_with("gnu general public license"))
        .collect();
    if c.name == "two-face" {
        let listing = two_face::acknowledgement::listing();
        let all = listing.for_syntaxes().iter().chain(listing.for_themes());
        found.extend(all.map(|l| Text { from: l.rel_path.to_string_lossy().replace('\\', "/"), text: l.text.replace("\r\n", "\n") }));
    }
    // Microsoft's are written by a tool, are very many, and have none.
    if !c.name.starts_with("windows") {
        let own = found.iter().map(|t| key(&t.text)).collect::<Vec<_>>().join(" ");
        found.extend(notices(&others, &own, inside));
    }
    found
}

/// Notices in comments that the licence files of the crate do not have. The same words by several people become one text.
fn notices(sources: &[PathBuf], own: &str, inside: impl Fn(&Path) -> String) -> Vec<Text> {
    const KINDS: [&str; 7] = ["rs", "c", "h", "inl", "s", "asm", "txt"];
    let mut found: BTreeMap<String, (BTreeSet<String>, String, String)> = BTreeMap::new();
    for file in sources {
        let kind = file.extension().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
        if !KINDS.contains(&&*kind) {
            continue;
        }
        let text = read(file);
        if !text.lines().any(begins) {
            continue;
        }
        // In other files these signs are code.
        let signs: &[&str] = if matches!(&*kind, "txt" | "s" | "asm") { &["//", "#", ";"] } else { &["//"] };
        for block in comments(&text, signs).into_iter().filter(|b| b.iter().any(|l| begins(l))) {
            let (whose, words): (Vec<&String>, Vec<&String>) = notice(&block).iter().partition(|l| is_copyright(l));
            let words = tidy(&words.into_iter().cloned().collect::<Vec<_>>().join("\n"));
            let name = |line: &str| key(line).split(' ').filter(|w| !w.starts_with(|c: char| c.is_ascii_digit()) && !["copyright", "c", "all", "rights", "reserved"].contains(w)).collect::<Vec<_>>().join(" ");
            if own.contains(&key(&words)) && whose.iter().all(|w| own.contains(&name(w))) {
                continue;
            }
            let entry = found.entry(key(&words)).or_insert_with(|| (BTreeSet::new(), words, inside(file)));
            entry.0.extend(whose.into_iter().map(|w| w.trim().to_owned()));
        }
    }
    let whole = |(whose, words, from): (BTreeSet<String>, String, String)| Text { from, text: whose.into_iter().chain([String::new(), words]).collect::<Vec<_>>().join("\n") };
    found.into_values().map(whole).collect()
}

/// Whether a line is the first of a licence.
fn begins(line: &str) -> bool {
    const WORDS: [&str; 5] = ["Permission is hereby granted", "Redistribution and use in source", "Permission to use, copy, modify", "Mozilla Public License", "is freely granted"];
    WORDS.iter().any(|w| line.contains(w))
}

/// The part of a comment from its copyright to the end of the licence.
fn notice(block: &[String]) -> &[String] {
    let licence = block.iter().position(|l| begins(l)).unwrap();
    let start = block[..licence].iter().position(|l| l.to_ascii_lowercase().contains("copyright")).unwrap_or(licence);
    // Behind it come notes on the code, or the notice of somebody else.
    const LAST: [&str; 5] = ["is preserved", "such damage", "dealings in the software", "the software", "performance of this software"];
    let end = (licence..block.len()).find(|&i| {
        let ends = LAST.iter().any(|w| key(&block[i]).ends_with(w)) && block[i].trim_end().ends_with('.');
        ends && !block[i + 1..].iter().any(|l| is_copyright(l) || begins(l))
    });
    &block[start..end.map_or(block.len(), |i| i + 1)]
}

/// The comments of a source file, each as its lines without the signs. Beside `/* */`, a line with one of `signs` is one.
fn comments(text: &str, signs: &[&str]) -> Vec<Vec<String>> {
    let (mut all, mut now, mut open) = (Vec::new(), Vec::new(), false);
    for line in text.lines() {
        let line = line.trim();
        let begins_long = !open && line.starts_with("/*");
        let is_comment = open || begins_long || signs.iter().any(|s| line.starts_with(s));
        if !is_comment || begins_long {
            all.push(std::mem::take(&mut now));
        }
        if is_comment {
            let long = open || begins_long;
            open = long && !line.contains("*/");
            let bare = if long { line.trim_start_matches("/*").trim_end_matches("*/").trim_start_matches('*').trim_start_matches(" //") } else { line.trim_start_matches(['/', '!', '#', ';']) };
            now.push(bare.to_owned());
        }
    }
    all.push(now);
    all.retain(|b| !b.is_empty());
    all
}

/// Without empty lines around it and a margin that all lines have, and with long lines broken.
fn tidy(text: &str) -> String {
    const WIDE: usize = 110;
    let lines: Vec<String> = text.lines().map(|l| l.replace('\t', "    ").replace(['\u{c}', '\u{feff}'], "").trim_end().to_owned()).collect();
    let margin = lines.iter().filter(|l| !l.is_empty()).map(|l| l.len() - l.trim_start_matches(' ').len()).min().unwrap_or(0);
    let mut out: Vec<String> = Vec::new();
    for line in lines {
        let line = line.get(margin..).unwrap_or_default();
        if line.is_empty() && out.last().is_none_or(|l| l.is_empty()) {
            continue;
        }
        let indent = " ".repeat(line.len() - line.trim_start_matches(' ').len());
        let mut now = String::new();
        for word in line.trim_start_matches(' ').split(' ') {
            if !now.is_empty() && indent.len() + now.chars().count() + word.chars().count() >= WIDE {
                out.push(format!("{indent}{now}"));
                now.clear();
            } else if !now.is_empty() {
                now.push(' ');
            }
            now.push_str(word);
        }
        out.push(format!("{indent}{now}").trim_end().to_owned());
    }
    while out.last().is_some_and(|l| l.is_empty()) {
        out.pop();
    }
    out.join("\n")
}

// --- Rust's own library ---

fn rust_folder() -> PathBuf {
    Path::new(run("rustc", &["--print", "sysroot"]).trim()).join("share/doc/rust")
}

/// The licences of the crates in it, from the page that comes with Rust.
fn in_std(page: &str) -> Vec<(String, String, Vec<Text>)> {
    let plain = |t: &str| t.replace("&#60;", "<").replace("&#62;", ">").replace("&#34;", "\"").replace("&#39;", "'").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&amp;", "&");
    let between = |t: &str, from: &str, to: &str| t.split_once(from).and_then(|(_, t)| t.split_once(to)).map(|(t, _)| plain(t));
    let mut found: BTreeMap<&str, (String, String, Vec<Text>)> = BTreeMap::new();
    for part in page.split("<h3>").skip(1) {
        let title = part.split("</h3>").next().unwrap().trim_start_matches(|c: char| !c.is_ascii_alphanumeric());
        // The newest is the last. The version is left out, so that not every new Rust changes our text.
        let Some(name) = IN_STD.into_iter().find(|n| title.strip_prefix(n).and_then(|r| r.strip_prefix('-')).is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit()))) else { continue };
        let texts = part.split("<summary><code>").skip(1);
        let texts = texts.map(|t| Text { from: plain(t.split("</code>").next().unwrap()), text: between(t, "<pre>", "</pre>").unwrap() }).collect();
        found.insert(name, (name.to_owned(), between(part, "License:</b>", "</p>").unwrap().trim().replace('/', " OR "), texts));
    }
    assert!(found.len() == IN_STD.len(), "Rust's page about its library has only {:?}", found.keys());
    found.into_values().collect()
}

// --- The whole ---

/// Something in the program, and its texts by their numbers.
struct Part {
    title: String,
    licence: String,
    address: String,
    texts: Vec<usize>,
}

/// The words of a licence, and whose work is under it: each copyright with what it is for.
struct Words {
    text: String,
    whose: Vec<(String, Vec<String>)>,
}

#[derive(Default)]
struct Book {
    parts: Vec<Part>,
    texts: Vec<Words>,
    known: HashMap<String, usize>,
}

impl Book {
    fn add(&mut self, title: &str, licence: &str, address: &str, texts: &[Text]) {
        let mut numbers = Vec::new();
        for t in texts.iter().filter(|t| !t.text.trim().is_empty()) {
            let (whose, text) = split(&t.text);
            let at = *self.known.entry(key(&text)).or_insert_with(|| {
                self.texts.push(Words { text: tidy(&text), whose: Vec::new() });
                self.texts.len() - 1
            });
            if !numbers.contains(&at) {
                numbers.push(at);
            }
            let all = &mut self.texts[at].whose;
            let own = all.iter().position(|(w, _)| key(w) == key(&whose)).unwrap_or_else(|| {
                all.push((whose, Vec::new()));
                all.len() - 1
            });
            if !all[own].1.iter().any(|u| u == title) {
                all[own].1.push(title.to_owned());
            }
        }
        self.parts.push(Part { title: title.into(), licence: licence.into(), address: address.into(), texts: numbers });
    }
}

/// The whole text, and what a person has to look at before it may be used.
fn write() -> (String, Vec<String>) {
    let rust = rust_folder();
    let of_rust = |name: &str| read(&rust.join("licenses").join(name));
    let (apache, mit) = (of_rust("Apache-2.0.txt"), of_rust("MIT.txt"));
    let mit_by = |whose: &str| mit.replace("Copyright (c) <year> <copyright holders>", whose);
    assert!(mit_by("") != mit);

    let mut all: BTreeMap<(String, String), Crate> = BTreeMap::new();
    let lists: Vec<Vec<Crate>> = std::thread::scope(|s| MANIFESTS.map(|m| s.spawn(move || crates(m))).into_iter().map(|t| t.join().unwrap()).collect());
    all.extend(lists.into_iter().flatten().map(|c| ((c.name.clone(), c.version.clone()), c)));
    let all: Vec<Crate> = all.into_values().collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut read_texts: BTreeMap<usize, Vec<Text>> = BTreeMap::new();
    std::thread::scope(|s| {
        let work = || {
            let mut mine = Vec::new();
            while let Some((i, c)) = Some(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)).and_then(|i| Some((i, all.get(i)?))) {
                mine.push((i, texts(c)));
            }
            mine
        };
        let threads: Vec<_> = (0..std::thread::available_parallelism().map_or(4, |n| n.get().min(8))).map(|_| s.spawn(work)).collect();
        read_texts.extend(threads.into_iter().flat_map(|t| t.join().unwrap()));
    });

    let (mut book, mut without, mut wrong, mut mozilla) = (Book::default(), Vec::new(), Vec::new(), Vec::new());
    let shared: HashMap<&str, usize> = SHARED.iter().filter_map(|(_, from)| Some((*from, all.iter().position(|c| c.name == *from)?))).collect();
    for (i, c) in all.iter().enumerate() {
        let title = format!("{} {}", c.name, c.version);
        let mut stand_in = None;
        let own = &read_texts[&i];
        let kinds_in = |texts: &[Text]| texts.iter().flat_map(|t| kinds(&t.text)).collect::<BTreeSet<_>>();
        if !enough(&c.licence, &kinds_in(own)) {
            let whose = WHOSE.iter().find(|(name, _)| *name == c.name).map(|(_, whose)| *whose);
            let from = SHARED.iter().find(|(name, _)| *name == c.name).and_then(|(_, from)| shared.get(from));
            let (text, why) = match (from, whose, &*c.licence) {
                (Some(&at), ..) => (read_texts[&at][0].text.clone(), format!("the text of {}, from the same repository", all[at].name)),
                (_, Some(whose), "MIT") => (mit_by(whose), "the usual text of the MIT License".into()),
                (_, Some(whose), "Zlib") => (format!("{whose}\n\n{ZLIB}"), "the usual text of the zlib License".into()),
                _ => (apache.clone(), "the Apache License 2.0".into()),
            };
            stand_in = Some(Text { from: "it came without the text".into(), text });
            without.push(format!("{title} ({}): {why}", c.licence));
        }
        let texts: Vec<Text> = own.iter().map(|t| Text { from: t.from.clone(), text: t.text.clone() }).chain(stand_in).collect();
        if !enough(&c.licence, &kinds_in(&texts)) {
            wrong.push(format!("{title} is under {}, but has only {:?}. See WHOSE and SHARED in src/licences.rs", c.licence, kinds_in(&texts)));
        }
        if (c.licence.contains("MPL") || c.licence.contains("GPL")) && !c.licence.contains(" OR ") {
            mozilla.push(format!("{title}: {}", c.address));
            if c.licence != "MPL-2.0" {
                wrong.push(format!("{title} is under {}: look whether the program may have it", c.licence));
            }
        }
        book.add(&title, &c.licence, &c.address, &texts);
    }

    let std_texts = [
        ("MIT", mit_by(STD_BY)),
        ("Apache-2.0", apache),
        ("LLVM-exception", of_rust("LLVM-exception.txt")),
        ("Unicode-3.0", of_rust("Unicode-3.0.txt")),
    ];
    let std_texts = std_texts.map(|(from, text)| Text { from: from.into(), text });
    book.add("Rust's standard library", "MIT OR Apache-2.0, and parts of it Apache-2.0 WITH LLVM-exception or Unicode-3.0", "https://github.com/rust-lang/rust", &std_texts);
    for (name, licence, texts) in in_std(&read(&rust.join("COPYRIGHT-library.html"))) {
        book.add(&format!("{name} (in Rust's standard library)"), &licence, &format!("https://crates.io/crates/{name}"), &texts);
    }
    let font = Text { from: "OFL.txt".into(), text: read(&Path::new(ROOT).join("assets/fonts/OFL.txt")) };
    book.add("Vazirmatn, the Farsi font", "OFL-1.1", "https://github.com/rastikerdar/vazirmatn", &[font]);
    for p in book.parts.iter().filter(|p| p.texts.is_empty()) {
        wrong.push(format!("{} has no text at all", p.title));
    }
    (print(&book, &without, &mozilla), wrong)
}

fn print(book: &Book, without: &[String], mozilla: &[String]) -> String {
    // What most of them have comes first.
    let mut order: Vec<usize> = (0..book.texts.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(book.texts[i].whose.iter().map(|(_, users)| users.len()).sum::<usize>()));
    let mut number = vec![0; order.len()];
    order.iter().enumerate().for_each(|(n, &i)| number[i] = n + 1);

    let line = "=".repeat(110);
    let indented = |lines: &[String]| lines.iter().map(|l| format!("    {l}\n")).collect::<String>();
    let mut out = format!(
        "The work of others in Power Explorer, and its licences
{line}

Power Explorer is made with the free work of many people. Thank you!

  Part 1  What is in the program, and under which licence
  Part 2  What came without a licence text
  Part 3  The licence texts. Each says who uses it

FFmpeg and 7-Zip are not in this list. They are files of their own in the folders \"ffmpeg\" and \"7zip\" beside this
one, each with its licence.

Where a licence says \"A OR B\", either of the two may be chosen. Both texts are here when both came along.

This software is based in part on the work of the Independent JPEG Group.

The Mozilla Public License 2.0 holds for these, which are used unchanged. Their source code is there for everyone:

{}

{line}
Part 1  What is in the program
{line}

",
        indented(mozilla).trim_end()
    );
    for p in &book.parts {
        let mut texts: Vec<usize> = p.texts.iter().map(|&t| number[t]).collect();
        texts.sort();
        let texts: Vec<String> = texts.iter().map(usize::to_string).collect();
        out += &format!("{}\n{}\n", p.title, tidy_under(&format!("{}. {}. Text {}", p.licence, p.address, texts.join(", "))));
    }
    out += &format!(
        "
{line}
Part 2  What came without a licence text
{line}

These name their licence, but the package has no file with its text. The text that belongs to it is in part 3 all
the same. Here is where it was taken from:

{}
{line}
Part 3  The licence texts
{line}
",
        indented(without)
    );
    for (n, &i) in order.iter().enumerate() {
        let Words { text, whose } = &book.texts[i];
        let mut names = kinds(text);
        if names.contains("BSD-3-Clause") {
            names.remove("BSD-2-Clause");
        }
        let names = names.into_iter().collect::<Vec<_>>().join(", ");
        out += &format!("\n{line}\n{}\n{line}\n\n", if names.is_empty() { format!("Text {}", n + 1) } else { format!("Text {}: {names}", n + 1) });
        for (whose, users) in whose {
            let whose = if whose.is_empty() { String::new() } else { format!("{whose}\n") };
            out += &format!("{whose}{}\n\n", tidy_under(&format!("for {}", users.join(", "))));
        }
        out += &format!("{}\n\n{text}\n", "-".repeat(110));
    }
    out
}

/// A long line, broken and moved in.
fn tidy_under(text: &str) -> String {
    tidy(text).lines().map(|l| format!("    {l}")).collect::<Vec<_>>().join("\n")
}

const FILE: &str = crate::payload::OTHERS;
const AGAIN: &str = "cargo test --profile quick writes_the_licences -- --ignored";

/// Fails when a crate came, went or changed since the text was written.
#[test]
fn the_licences_are_those_of_today() {
    let (fresh, wrong) = write();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    let kept = read(&Path::new(ROOT).join(FILE));
    let changed = fresh.lines().zip(kept.lines()).find(|(a, b)| a != b);
    assert!(fresh == kept, "{FILE} is out of date. Make it again with: {AGAIN}\nThe first line that differs, new and old: {changed:#?}");
}

/// `cargo test --profile quick writes_the_licences -- --ignored`: after a dependency came, went or changed.
#[test]
#[ignore]
fn writes_the_licences() {
    let (fresh, wrong) = write();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    std::fs::write(Path::new(ROOT).join(FILE), fresh).unwrap();
}

/// The licence of the program itself, as `build.rs` put it beside the program that is tested.
pub fn own() -> String {
    let test = std::env::current_exe().unwrap();
    let beside = test.ancestors().map(|f| f.join(crate::payload::OWN)).find(|f| f.is_file());
    read(&beside.expect("our licence beside the program"))
}

#[test]
fn our_own_licence_goes_along() {
    let (own, gpl, readme) = (own(), read(&Path::new(ROOT).join("LICENSE")), read(&Path::new(ROOT).join("README.md")));
    assert!(own.ends_with(&gpl) && key(&gpl).starts_with("gnu general public license version 3"));
    let quoted: Vec<&str> = readme.lines().filter_map(|l| l.strip_prefix("> ")).skip_while(|l| !l.starts_with("Additional permission")).collect();
    let permission = key(&quoted.join("\n"));
    assert!(permission.contains("7 zip") && key(&own).contains(&permission), "README.md and src/main.rs allow different things: {permission}");
}

#[test]
fn licences_are_read_as_they_are_meant() {
    let have = BTreeSet::from(["MIT", "Unicode-3.0"]);
    for (licence, is) in [
        ("MIT", true),
        ("Apache-2.0", false),
        ("Apache-2.0 OR MIT", true),
        ("Apache-2.0 AND MIT", false),
        ("(MIT OR Apache-2.0) AND Unicode-3.0", true),
        ("(MIT OR Apache-2.0) AND OFL-1.1 AND Unicode-3.0", false),
        ("ISC AND (MIT OR ISC) OR Unicode-3.0", true),
        ("", false),
    ] {
        assert_eq!(enough(licence, &have), is, "{licence}");
    }
    let source = "// Notes.\n\nfn a() {}\n/* About.\n * Copyright (c) 1 A\n *\n * Permission is hereby granted\n * of the Software.\n *\n * It sorts.\n */\n// More.\n";
    let all = comments(source, &["//"]);
    assert_eq!(all.len(), 2, "{all:?}");
    assert_eq!(notice(&all[1]), [" Copyright (c) 1 A", "", " Permission is hereby granted", " of the Software."]);
    assert_eq!(tidy("\n\n    a\n\n\n      b\n\n"), "a\n\n  b");
    let (whose, words) = split("The MIT License (MIT)\n\nCopyright (c) 1 A\n\nPermission is hereby granted, free\nof charge");
    assert_eq!((&*whose, &*key(&words)), ("Copyright (c) 1 A", "permission is hereby granted free of charge"));
}
