//! Files as Word and PowerPoint wrote them before 2007, made here by hand, and those that Windows itself brings.

use super::tests::told;
use super::*;
use crate::viewer::page::{Side, What};
use std::io::{Cursor, Write};

fn container(parts: &[(&str, &[u8])]) -> Vec<u8> {
    let mut file = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
    for (name, bytes) in parts {
        file.create_stream(name).unwrap().write_all(bytes).unwrap();
    }
    file.flush().unwrap();
    file.into_inner().into_inner()
}

fn page(bytes: Vec<u8>, name: &str) -> (Page, About) {
    match open(bytes, name, None) {
        Ok(Office::Page(page, _, about)) => (page, about),
        Ok(_) => panic!("{name} is something else"),
        Err(e) => panic!("{name}: {e:?}"),
    }
}

fn wide(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

fn order(n: u16, said: &[u8]) -> Vec<u8> {
    [&n.to_le_bytes()[..], said].concat()
}

/// Letters that look the same: each with the orders for them.
type Runs = Vec<(&'static str, Vec<u8>)>;

fn style(known: u16, based: u16, says: &[&[u8]]) -> Vec<u8> {
    let mut one = Vec::new();
    for n in [known, 1 | based << 4, says.len() as u16, 0, 0, 1] {
        one.extend(n.to_le_bytes());
    }
    one.extend(wide("\u{1}x\0"));
    for part in says {
        one.extend((part.len() as u16).to_le_bytes());
        one.extend(*part);
        one.resize(one.len().next_multiple_of(2), 0);
    }
    [&(one.len() as u16).to_le_bytes()[..], &one].concat()
}

fn level(kind: u8, text: &[u16]) -> Vec<u8> {
    let mut out = vec![0; 28];
    (out[0], out[4]) = (1, kind);
    out.extend((text.len() as u16).to_le_bytes());
    out.extend(text.iter().flat_map(|c| c.to_le_bytes()));
    out
}

pub fn doc() -> Vec<u8> {
    let cells = |edges: &[i16], joined: &[u16]| {
        let mut said = vec![joined.len() as u8];
        said.extend(edges.iter().flat_map(|e| e.to_le_bytes()));
        for how in joined {
            said.extend((how << 5).to_le_bytes());
            said.extend([0; 18]);
        }
        let mut all = [order(0x2416, &[1]), order(0x2417, &[1])].concat();
        all.extend(order(0xD608, &(said.len() as u16 + 1).to_le_bytes()));
        all.extend(said);
        all
    };
    let none = Vec::new;
    let item = |step: u8| [order(0x260A, &[step]), order(0x460B, &[1, 0])].concat();
    let cell = || order(0x2416, &[1]);
    let paras: Vec<(u16, Vec<u8>, Runs)> = vec![
        (1, none(), vec![("The river report\r", none())]),
        (0, none(), vec![
            ("It is ", none()), ("strong", order(0x0835, &[1])), (" and ", none()), ("leaning", order(0x0836, &[1])), (" secret", order(0x083C, &[1])),
            (", with \u{13} HYPERLINK \"https://example.org/\" \u{14}a link\u{15} and a note", none()), ("\u{2}", none()), (".\r", none()),
        ]),
        (2, none(), vec![("A part\r", none())]),
        (0, item(0), vec![("one\r", none())]),
        (0, item(1), vec![("inner\r", none())]),
        (0, item(0), vec![("two\r", none())]),
        (0, cell(), vec![("Name\u{7}", none())]),
        (0, cell(), vec![("Number\u{7}", none())]),
        (0, cells(&[0, 1000, 3000], &[0, 0]), vec![("\u{7}", none())]),
        (0, cell(), vec![("Both\r", none())]),
        (0, cell(), vec![("lines\u{7}", none())]),
        (0, cells(&[0, 3000], &[0]), vec![("\u{7}", none())]),
        (0, order(0x2403, &[1]), vec![("رود بلند است\u{B}زیر\r", none())]),
        (0, none(), vec![("Red", order(0x6870, &[255, 0, 0, 0])), (" café\r", none())]),
        // The notes, and the end that all of them have.
        (0, none(), vec![("\u{2} Said below.\r", none())]),
        (0, none(), vec![("\r", none())]),
    ];

    let mut main = vec![0u8; 0x600];
    let mut table = Vec::new();
    let (mut pieces, mut says) = (vec![0u32], Vec::new());
    let (mut runs, mut lies) = (Vec::new(), Vec::new());
    let mut at = 0u32;
    let mut starts = Vec::new();
    for (style, orders, all) in &paras {
        starts.push(at);
        let text: String = all.iter().map(|r| r.0).collect();
        let few = text.is_ascii();
        let from = main.len() as u32;
        for (text, orders) in all {
            let from = main.len() as u32;
            if few { main.extend(text.bytes()) } else { main.extend(wide(text)) }
            runs.push((from, main.len() as u32, orders.clone()));
            at += text.encode_utf16().count() as u32;
        }
        pieces.push(at);
        says.extend([0u8; 2]);
        says.extend(if few { from * 2 | 0x4000_0000 } else { from }.to_le_bytes());
        says.extend([0u8; 2]);
        lies.push((from, main.len() as u32, [&style.to_le_bytes()[..], orders].concat()));
    }
    let numbers = |all: &[u32]| all.iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<u8>>();
    let mut leaves = |all: &[(u32, u32, Vec<u8>)], size: usize| {
        let (mut from, mut which) = (Vec::new(), Vec::new());
        for some in all.chunks(6) {
            main.resize(main.len().next_multiple_of(512), 0);
            from.push(some[0].0);
            which.push(main.len() as u32 / 512);
            let mut leaf = vec![0u8; 512];
            let mut end = 510;
            for (n, one) in some.iter().enumerate() {
                leaf[n * 4..][..4].copy_from_slice(&one.0.to_le_bytes());
                leaf[n * 4 + 4..][..4].copy_from_slice(&one.1.to_le_bytes());
                if one.2.is_empty() {
                    continue;
                }
                let mut said = one.2.clone();
                if size == 13 {
                    said.resize(said.len().next_multiple_of(2), 0);
                    said.splice(0..0, [0, said.len() as u8 / 2]);
                } else {
                    said.insert(0, said.len() as u8);
                }
                end = (end - said.len()) & !1;
                leaf[end..][..said.len()].copy_from_slice(&said);
                leaf[(some.len() + 1) * 4 + n * size] = (end / 2) as u8;
            }
            leaf[511] = some.len() as u8;
            main.extend(leaf);
        }
        from.push(all.last().unwrap().1);
        [numbers(&from), numbers(&which)].concat()
    };
    let (runs, lies) = (leaves(&runs, 1), leaves(&lies, 13));

    let mut put = |n: usize, bytes: &[u8]| {
        let at = 0x9A + n * 8;
        main[at..at + 4].copy_from_slice(&(table.len() as u32).to_le_bytes());
        main[at + 4..at + 8].copy_from_slice(&(bytes.len() as u32).to_le_bytes());
        table.extend(bytes);
    };
    let part = [numbers(&pieces), says].concat();
    put(33, &[&[1, 2, 0, 9, 9, 2][..], &(part.len() as u32).to_le_bytes(), &part].concat());
    let styles = [
        style(0, 0xFFF, &[&[0, 0], &order(0x4A43, &[22, 0])]),
        style(1, 0, &[&[1, 0], &order(0x0835, &[1])]),
        style(0xFFE, 1, &[&[&[2, 0][..], &order(0x2640, &[1])].concat(), &[]]),
    ].concat();
    put(1, &[&[4, 0, 3, 0, 12, 0][..], &styles].concat());
    put(12, &runs);
    put(13, &lies);
    let note = starts[1] + "It is strong and leaning secret, with \u{13} HYPERLINK \"https://example.org/\" \u{14}a link\u{15} and a note".chars().count() as u32;
    put(2, &[numbers(&[note, starts[14]]), vec![1, 0]].concat());
    let foot = starts[15] - starts[14];
    put(3, &numbers(&[0, foot, foot + 1]));
    // One list: numbers, and letters with both numbers below them. The names of its steps come behind it.
    let mut head = vec![1, 0, 7, 0, 0, 0];
    head.resize(30, 0);
    put(73, &head);
    for n in 0..9 {
        table.extend(match n { 0 => level(0, &[0, 0x2E]), 1 => level(4, &[0, 0x2E, 1, 0x29]), _ => level(23, &[0xF0B7]) });
    }
    let mut used = vec![1, 0, 0, 0, 7, 0, 0, 0];
    used.resize(20, 0);
    let mut put = |n: usize, bytes: &[u8]| {
        let at = 0x9A + n * 8;
        main[at..at + 4].copy_from_slice(&(table.len() as u32).to_le_bytes());
        main[at + 4..at + 8].copy_from_slice(&(bytes.len() as u32).to_le_bytes());
        table.extend(bytes);
    };
    put(74, &used);
    for (at, n) in [(0, 0xA5EC), (2, 193), (10, 0x0200)] {
        main[at..at + 2].copy_from_slice(&u16::to_le_bytes(n));
    }
    main[0x4C..0x50].copy_from_slice(&starts[14].to_le_bytes());
    main[0x50..0x54].copy_from_slice(&(foot + 1).to_le_bytes());
    container(&[("WordDocument", &main), ("1Table", &table)])
}

/// One of its records.
fn record(kind: u16, which: u16, body: &[u8]) -> Vec<u8> {
    let first = which << 4 | if [0x03E8, 0x03EE, 0x03F0, 0x0FF0, 0x040C, 0xF002, 0xF003, 0xF004, 0xF011, 0xF00D, 0x0409, 0x0FD7, 0x0FF2].contains(&kind) { 15 } else { 0 };
    [&first.to_le_bytes()[..], &kind.to_le_bytes(), &(body.len() as u32).to_le_bytes(), body].concat()
}

fn numbers(all: &[u32]) -> Vec<u8> {
    all.iter().flat_map(|n| n.to_le_bytes()).collect()
}

pub fn ppt(locked: bool) -> Vec<u8> {
    let head = |kind: u32| record(0x0F9F, 0, &numbers(&[kind]));
    let frame = |inside: Vec<u8>, place: Option<u8>| {
        let about = place.map(|p| record(0xF011, 0, &record(0x0BC3, 0, &[0, 0, 0, 0, p, 0, 0, 0]))).unwrap_or_default();
        record(0xF004, 0, &[about, record(0xF00D, 0, &inside)].concat())
    };
    let drawn = |frames: Vec<u8>| record(0x040C, 0, &record(0xF002, 0, &record(0xF003, 0, &frames)));
    let points = "Water\rMuch of it\u{B}flows\rNo dot";
    let long = points.encode_utf16().count() as u32;
    // Three paragraphs: a dot, a step further in, and none. "Water" is strong and red.
    let mut looks = Vec::new();
    for (count, step, dot) in [(6u32, 0u16, 1u16), (17, 1, 1), (long + 1 - 23, 0, 0)] {
        looks.extend(count.to_le_bytes());
        looks.extend(step.to_le_bytes());
        looks.extend(0x801u32.to_le_bytes());
        looks.extend(dot.to_le_bytes());
        looks.extend([0, 0]);
    }
    looks.extend(numbers(&[5, 0x0004_0001]));
    looks.extend([1, 0, 255, 0, 0, 0xFE]);
    looks.extend(numbers(&[long - 4, 0]));
    let link = [record(0x0FF2, 0, &record(0x0FF3, 0, &numbers(&[0, 9, 0, 0]))), record(0x0FDF, 0, &numbers(&[6, 10]))].concat();
    let first = [
        record(0x03EF, 0, &numbers(&[0, 0, 0, 0, 300, 0])),
        drawn([
            frame(record(0x0F9E, 0, &numbers(&[1])), None),
            frame(record(0x0F9E, 0, &numbers(&[0])), None),
            frame([head(4), record(0x0FA0, 0, &wide("کنار"))].concat(), None),
            frame([head(4), record(0x0FA8, 0, b"*")].concat(), Some(8)),
        ].concat()),
    ].concat();
    let second = [record(0x03F9, 0, &[&[0; 10][..], &[4, 0, 0, 0]].concat()), drawn(frame([head(6), record(0x0FA8, 0, b"The \xE9nd")].concat(), None))].concat();
    let notes = drawn(frame([head(2), record(0x0FA8, 0, b"Speak slowly")].concat(), Some(12)));
    let listed = |at: u32, id: u32| record(0x03F3, 0, &numbers(&[at, 0, 0, id, 0]));
    let main = [
        record(0x0409, 0, &record(0x0FD7, 0, &[record(0x0FD3, 0, &numbers(&[9])), record(0x0FBA, 0, &wide("a")), record(0x0FBA, 1, &wide("https://example.org/"))].concat())),
        record(0x0FF0, 0, &[listed(2, 256), head(0), record(0x0FA8, 0, b"The river"), head(1), record(0x0FA8, 0, &points.bytes().collect::<Vec<_>>()), record(0x0FA1, 0, &looks), link, listed(3, 257)].concat()),
        record(0x0FF0, 2, &listed(4, 300)),
    ].concat();
    let mut data = Vec::new();
    // An older version of the first slide, that is not to be seen.
    let old = data.len() as u32;
    data.extend(record(0x03EE, 0, &drawn(frame([head(0), record(0x0FA8, 0, b"Before")].concat(), None))));
    let places: Vec<u32> = [(0x03E8, main), (0x03EE, first), (0x03EE, second), (0x03F0, notes)].into_iter().map(|(kind, body)| {
        let at = data.len() as u32;
        data.extend(record(kind, 0, &body));
        at
    }).collect();
    let list = data.len() as u32;
    data.extend(record(0x1772, 0, &numbers(&[1 | 4 << 20, places[0], old, places[2], places[3]])));
    let edit = data.len() as u32;
    data.extend(record(0x0FF5, 0, &numbers(&[256, 0, 0, list, 1, 5, 0])));
    let list = data.len() as u32;
    data.extend(record(0x1772, 0, &numbers(&[2 | 1 << 20, places[1]])));
    let last = data.len() as u32;
    data.extend(record(0x0FF5, 0, &numbers(&[256, 0, edit, list, 1, 5, 0])));
    let user = record(0x0FF6, 0, &numbers(&[20, if locked { 0xF3D1_C4DF } else { 0xE391_C05F }, last]));
    container(&[("Current User", &user), ("PowerPoint Document", &data)])
}

#[test]
fn old_letters_are_read() {
    let (page, about) = page(doc(), "a.doc");
    assert_eq!((about.sort, about.format.as_str()), (Sort::Words, "DOC"));
    assert_eq!(told(&page), [
        "# The river report",
        "It is strong and leaning, with a link and a note1.",
        "## A part",
        "1. one", "  1.a) inner", "2. two",
        "Name|Number / Both\nlines|",
        "رود بلند است\nزیر",
        "Red café",
        "---",
        "[1] Said below.",
    ].map(|t| t.to_owned()));
    let What::Words(words) = &page.blocks[1].what else { panic!() };
    let of = |text: &str| {
        let at = words.text[..words.text.find(text).unwrap()].chars().count() as u32;
        let mut end = 0;
        words.looks.iter().find(|(long, _)| { end += long; end > at }).unwrap().1
    };
    assert!(of("strong").strong && !of("It").strong && of("leaning").leaning);
    assert_eq!((page.links[of("a link").link.unwrap() as usize].as_str(), of("1").raised), ("https://example.org/", 1));
    assert_eq!(page.blocks[7].side, Side::Middle);
    let What::Words(red) = &page.blocks[8].what else { panic!() };
    assert_eq!(red.looks[0].1.color, Some([255, 0, 0]));
    let What::Table(table) = &page.blocks[6].what else { panic!() };
    assert_eq!(table.joined, [(1, 1, false)]);
}

#[test]
fn old_slides_are_read() {
    let (page, about) = page(ppt(false), "a.ppt");
    assert_eq!((about.sort, about.format.as_str(), about.slides), (Sort::Slides, "PPT", 2));
    assert_eq!(told(&page), ["== 1 The river", "* Water", "  * Much of it\nflows", "No dot", "کنار", "> notes:", "> Speak slowly", "== 2- The énd"].map(|t| t.to_owned()));
    let What::Words(water) = &page.blocks[1].what else { panic!() };
    assert_eq!((water.looks[0].1.strong, water.looks[0].1.color), (true, Some([255, 0, 0])));
    let What::Words(much) = &page.blocks[2].what else { panic!() };
    assert_eq!((much.looks[0].0, much.looks[0].1.link.map(|l| page.links[l as usize].as_str())), (4, Some("https://example.org/")));
    assert!(matches!(open(ppt(true), "a.ppt", None), Err(Trouble::Locked)));
}

/// Whatever is broken, nothing falls over and nothing goes on without end.
#[test]
fn damaged_old_files_do_no_harm() {
    for whole in [doc(), ppt(false)] {
        // Behind the head of the container, which is another reader's work.
        for n in 0..whole.len() - 512 {
            for bits in [0xFF, 0x01] {
                if n % 3 == 0 || bits == 1 {
                    let mut bytes = whole.clone();
                    bytes[512 + n] ^= bits;
                    let _ = open(bytes, "a", None);
                }
            }
        }
        for n in (0..whole.len()).step_by(97) {
            let _ = open(whole[..n].to_vec(), "a", None);
        }
    }
}

/// Written by Office itself.
#[test]
fn those_of_windows_are_read() {
    for name in ["doc", "ppt"] {
        let Ok(bytes) = std::fs::read(format!(r"C:\Windows\System32\MSDRM\MsoIrmProtector.{name}")) else { continue };
        let (page, about) = page(bytes, name);
        let told = told(&page);
        println!("{name}: {about:?}\n{told:#?}");
        assert!(!told.is_empty());
        assert!(told.iter().any(|t| t.contains("protected") || t.contains("permission")), "{told:?}");
    }
}
