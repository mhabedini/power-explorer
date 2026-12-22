//! PDFs that are made here, whole and broken, and how they are read.

use super::*;
use crate::scratch::Scratch;
use crate::viewer::paper::{Answer, Paper};
use crate::viewer::worker::Want;
use std::time::{Duration, Instant};

/// Writes the parts of a PDF and where each of them lies.
pub fn made(parts: &[&str]) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut places = Vec::new();
    for (n, part) in parts.iter().enumerate() {
        places.push(out.len());
        out.extend(format!("{} 0 obj\n{part}\nendobj\n", n + 1).bytes());
    }
    let table = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", parts.len() + 1).bytes());
    places.iter().for_each(|p| out.extend(format!("{p:010} 00000 n \n").bytes()));
    out.extend(format!("trailer\n<</Size {} /Root 1 0 R /Info 2 0 R>>\nstartxref\n{table}\n%%EOF\n", parts.len() + 1).bytes());
    out
}

pub fn stream(text: &str) -> String {
    format!("<</Length {}>>\nstream\n{text}\nendstream", text.len())
}

/// Three pages: words and links on the first, one that lies on its side, and one with nothing but a red field.
pub fn sample() -> Vec<u8> {
    let first = stream("BT /F1 24 Tf 72 700 Td (Hello world) Tj 0 -40 Td (Second line, page 1) Tj ET");
    let second = stream("BT /F1 24 Tf 100 100 Td (On its side) Tj ET");
    let third = stream("1 0 0 rg 0 0 200 100 re f");
    // "فصل ۲" as UTF-16.
    let farsi = "<FEFF0641063506440020 06F2>";
    made(&[
        "<</Type /Catalog /Pages 3 0 R /Outlines 11 0 R /Names <</Dests <</Kids [<</Names [(there) [5 0 R /XYZ 0 306 0]]>>]>>>>>>",
        "<</Title (A \\(small\\) sample) /Author (Nobody)>>",
        "<</Type /Pages /Kids [4 0 R 5 0 R 6 0 R] /Count 3 /MediaBox [0 0 612 792] /Resources <</Font <</F1 7 0 R>>>>>>",
        "<</Type /Page /Parent 3 0 R /Contents 8 0 R /Annots [15 0 R 16 0 R 17 0 R 18 0 R]>>",
        "<</Type /Page /Parent 3 0 R /Contents 9 0 R /Rotate 90>>",
        "<</Type /Page /Parent 3 0 R /Contents 10 0 R /MediaBox [0 0 200 100]>>",
        "<</Type /Font /Subtype /Type1 /BaseFont /Helvetica>>",
        &first,
        &second,
        &third,
        "<</First 12 0 R /Last 14 0 R /Count 3>>",
        "<</Title (Chapter one) /Dest [4 0 R /XYZ 0 396 0] /Next 14 0 R /First 13 0 R>>",
        // It leads back to where it came from.
        "<</Title (A part) /A <</S /GoTo /D (there)>> /Next 12 0 R>>",
        &format!("<</Title {farsi} /Dest [6 0 R /Fit]>>"),
        "<</Subtype /Link /Rect [72 690 200 720] /A <</S /URI /URI (https://example.org/a)>>>>",
        "<</Subtype /Link /Rect [72 650 200 680] /Dest [6 0 R /Fit]>>",
        "<</Subtype /Link /Rect [72 600 200 620] /A <</S /Launch /F (calc.exe)>>>>",
        "<</Subtype /Link /Rect [72 500 200 520] /A <</S /Named /N /NextPage>>>>",
    ])
}

fn red(points: &[u8]) -> usize {
    points.chunks_exact(4).filter(|p| p[0] > 200 && p[1] < 60).count()
}

#[test]
fn a_file_is_read() {
    let bytes = Arc::new(sample());
    let pdf = open(&bytes, "").unwrap();
    let mut reader = Reader::new(&pdf);
    let plan = reader.plan();
    assert_eq!((plan.title.as_str(), plan.author.as_str()), ("A (small) sample", "Nobody"));
    assert_eq!(plan.pages, [[612.0, 792.0], [792.0, 612.0], [200.0, 100.0]]);
    let chapters: Vec<_> = plan.chapters.iter().map(|c| (c.name.as_str(), c.deep)).collect();
    assert_eq!(chapters, [("Chapter one", 0), ("A part", 1), ("فصل ۲", 0)]);
    assert_eq!(plan.chapters[0].to, Some(Lead::Page(0, 0.5)));
    assert_eq!(plan.chapters[2].to, Some(Lead::Page(2, 0.0)));
    assert!(matches!(plan.chapters[1].to, Some(Lead::Page(1, _))), "by its name: {:?}", plan.chapters[1].to);

    let page = reader.read(0).unwrap();
    assert_eq!(page.letters.text, "Hello world\nSecond line, page 1");
    assert!(page.letters.is_sound() && page.letters.lines.len() == 2);
    // The H stands 72 from the left and a little above 700 from below.
    let h = page.letters.at[0].map(|n| f32::from(n) / 65535.0);
    assert!((h[0] * 612.0 - 72.0).abs() < 0.5 && (h[2] * 612.0 - 89.3).abs() < 0.5, "{h:?}");
    assert!(h[1] * 792.0 < 75.0 && h[3] * 792.0 > 92.0, "{h:?}");
    let to: Vec<_> = page.links.iter().map(|l| l.to.clone()).collect();
    assert_eq!(to, [Lead::Web("https://example.org/a".into()), Lead::Page(2, 0.0), Lead::Outside, Lead::Page(1, 0.0)]);
    let at = page.links[0].at;
    assert!((at[0] - 72.0 / 612.0).abs() < 0.001 && (at[1] - 72.0 / 792.0).abs() < 0.001, "{at:?}");

    // On its side: the letters run down the page.
    let page = reader.read(1).unwrap();
    assert_eq!(page.letters.text, "On its side");
    assert!(page.letters.lines[0].upright);
    assert!(page.letters.at[3][1] > page.letters.at[0][1], "{:?}", page.letters.at);
    assert_eq!(reader.read(2).unwrap(), Page::default());
}

#[test]
fn a_part_is_the_same_as_in_the_whole() {
    let bytes = Arc::new(sample());
    let pdf = open(&bytes, "").unwrap();
    let mut reader = Reader::new(&pdf);
    let field = reader.draw(2, [400, 200], [0, 0, 400, 200]).unwrap();
    assert_eq!((field.len(), red(&field)), (400 * 200 * 4, 400 * 200));
    let whole = reader.draw(0, [612, 792], [0, 0, 612, 792]).unwrap();
    let part = reader.draw(0, [612, 792], [60, 60, 200, 50]).unwrap();
    let dark = |p: &[u8]| p.chunks_exact(4).filter(|p| p[0] < 100).count();
    assert!(dark(&part) > 300, "there are letters: {}", dark(&part));
    let far = (0..50usize).flat_map(|y| (0..200usize).map(move |x| (x, y))).filter(|(x, y)| {
        let (a, b) = (part[(y * 200 + x) * 4], whole[((y + 60) * 612 + x + 60) * 4]);
        a.abs_diff(b) > 60
    });
    assert!(far.count() < 20);
    assert_eq!(reader.draw(9, [10, 10], [0, 0, 10, 10]), Err(Trouble::Damaged));
    assert_eq!(reader.draw(0, [10, 10], [0, 0, 0, 10]), Err(Trouble::TooLarge));
    let (points, size, full, page, pages) = picture(&bytes, Some(1), 200).unwrap();
    assert_eq!((size, full, page, pages, points.len()), ([200, 155], [2200, 1700], 1, 3, 200 * 155 * 4));
}

#[test]
fn broken_ones_are_told_or_mended() {
    let whole = sample();
    let why = |bytes: &[u8]| open(&Arc::new(bytes.to_vec()), "").err();
    assert_eq!(why(b"%PDF-1.7\nnothing"), Some(Trouble::Damaged));
    // Without its table, the parts are looked for.
    let end = memchr::memmem::rfind(&whole, b"xref\n0").unwrap();
    assert_eq!(why(&whole[..end]), None);
    // Wherever it is cut or changed, it ends by itself.
    let begun = Instant::now();
    let mut n = 7u64;
    for round in 0..150 {
        let mut bytes = whole.clone();
        for _ in 0..6 {
            n = n.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let at = (n >> 33) as usize % bytes.len();
            bytes[at] = (n >> 20) as u8;
        }
        if round % 3 == 0 {
            bytes.truncate((n >> 40) as usize % whole.len());
        }
        let tried = std::panic::catch_unwind(|| {
            let bytes = Arc::new(bytes);
            let Ok(pdf) = open(&bytes, "") else { return };
            let mut reader = Reader::new(&pdf);
            reader.plan();
            for page in 0..pdf.pages().len().min(3) as u32 {
                let read = reader.read(page);
                assert!(read.is_err() || read.is_ok_and(|p| p.letters.is_sound()));
                let _ = reader.draw(page, [100, 100], [0, 0, 100, 100]);
            }
        });
        assert!(tried.is_ok(), "round {round}");
        assert!(begun.elapsed() < Duration::from_secs(60));
    }
}

/// All answers until `done`, or a fall.
pub fn until(paper: &Paper, mut done: impl FnMut(Answer) -> bool) {
    let begun = Instant::now();
    loop {
        if paper.take().into_iter().any(&mut done) {
            return;
        }
        assert!(begun.elapsed() < Duration::from_secs(20), "it took too long");
        std::thread::sleep(Duration::from_millis(3));
    }
}

#[test]
fn another_process_reads_it_page_by_page() {
    let folder = Scratch::new("viewer paper");
    let file = folder.join("یک.pdf");
    std::fs::write(&file, sample()).unwrap();
    let paper = Paper::open(file.clone(), String::new(), || {});
    until(&paper, |a| match a {
        Answer::Plan(plan) => plan.unwrap().pages.len() == 3,
        _ => false,
    });
    let draw = Want::Draw { page: 2, whole: [100, 50], part: [10, 0, 60, 50] };
    paper.want(vec![Want::Read(0), draw]);
    let mut text = String::new();
    until(&paper, |a| match a {
        Answer::Read(0, page) => {
            text = page.unwrap().letters.text;
            false
        }
        Answer::Drawn(want, image) => want == draw && image.unwrap().resolution() == [60, 50],
        _ => false,
    });
    assert!(text.starts_with("Hello"));
    // A page that is not there does no harm to the others.
    paper.want(vec![Want::Read(77), Want::Read(1)]);
    let mut bad = false;
    until(&paper, |a| match a {
        Answer::Read(77, page) => {
            bad = page.is_err();
            false
        }
        Answer::Read(1, page) => page.is_ok(),
        _ => false,
    });
    assert!(bad);
    // The file is not held.
    std::fs::remove_file(&file).unwrap();
    let gone = Paper::open(file, String::new(), || {});
    until(&gone, |a| matches!(a, Answer::Plan(Err(Trouble::Missing))));
}

/// One page that opens with a password, locked as in the first PDFs that had any.
pub fn locked(password: &str) -> Vec<u8> {
    use crate::downloads::sums::{Counter, Sum};
    const FILL: [u8; 32] = *b"\x28\xBF\x4E\x5E\x4E\x75\x8A\x41\x64\x00\x4E\x56\xFF\xFA\x01\x08\x2E\x2E\x00\xB6\xD0\x68\x3E\x80\x2F\x0C\xA9\xFE\x64\x53\x69\x7A";
    let md5 = |bytes: &[u8]| -> Vec<u8> {
        let mut sum = Counter::new(Sum::Md5).unwrap();
        sum.add(bytes).unwrap();
        let hex = sum.end().unwrap();
        (0..16).map(|n| u8::from_str_radix(&hex[n * 2..n * 2 + 2], 16).unwrap()).collect()
    };
    let rc4 = |key: &[u8], bytes: &[u8]| -> Vec<u8> {
        let mut box_: Vec<u8> = (0..=255).collect();
        let mut j = 0usize;
        for i in 0..256 {
            j = (j + box_[i] as usize + key[i % key.len()] as usize) % 256;
            box_.swap(i, j);
        }
        let (mut i, mut j) = (0usize, 0usize);
        let mut one = |b: &u8| {
            i = (i + 1) % 256;
            j = (j + box_[i] as usize) % 256;
            box_.swap(i, j);
            b ^ box_[(box_[i] as usize + box_[j] as usize) % 256]
        };
        bytes.iter().map(&mut one).collect()
    };
    let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let word: Vec<u8> = password.bytes().chain(FILL).take(32).collect();
    let owner = rc4(&md5(&word)[..5], &word);
    let id = [7u8; 16];
    let key = md5(&[&word[..], &owner, &(-4i32).to_le_bytes(), &id].concat())[..5].to_vec();
    let user = rc4(&key, &FILL);
    // The words are the fourth part.
    let words = b"BT /F1 24 Tf 20 40 Td (A secret) Tj ET";
    let words = rc4(&md5(&[&key[..], &[4, 0, 0, 0, 0]].concat())[..10], words);
    let parts = [
        "<</Type /Catalog /Pages 2 0 R>>".to_owned(),
        "<</Type /Pages /Kids [3 0 R] /Count 1>>".to_owned(),
        "<</Type /Page /Parent 2 0 R /Contents 4 0 R /MediaBox [0 0 200 100] /Resources <</Font <</F1 5 0 R>>>>>>".to_owned(),
        String::new(),
        "<</Type /Font /Subtype /Type1 /BaseFont /Helvetica>>".to_owned(),
        format!("<</Filter /Standard /V 1 /R 2 /P -4 /O <{}> /U <{}>>>", hex(&owner), hex(&user)),
    ];
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut places = Vec::new();
    for (n, part) in parts.iter().enumerate() {
        places.push(out.len());
        out.extend(format!("{} 0 obj\n", n + 1).bytes());
        if n == 3 {
            // As it is, since what is locked is the last thing that is done to it.
            out.extend(format!("<</Length {}>>\nstream\n", words.len()).bytes());
            out.extend(&words);
            out.extend(b"\nendstream");
        } else {
            out.extend(part.bytes());
        }
        out.extend(b"\nendobj\n");
    }
    let table = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", parts.len() + 1).bytes());
    places.iter().for_each(|p| out.extend(format!("{p:010} 00000 n \n").bytes()));
    out.extend(format!("trailer\n<</Size {} /Root 1 0 R /Encrypt 6 0 R /ID [<{1}> <{1}>]>>\nstartxref\n{table}\n%%EOF\n", parts.len() + 1, hex(&id)).bytes());
    out
}

/// Many pages, each with its number on it.
pub fn many(pages: usize) -> Vec<u8> {
    let kids: String = (0..pages).map(|n| format!("{} 0 R ", 5 + n * 2)).collect();
    let mut parts = vec![
        "<</Type /Catalog /Pages 3 0 R>>".to_owned(),
        "<</Title (Many)>>".to_owned(),
        format!("<</Type /Pages /Kids [{kids}] /Count {pages} /MediaBox [0 0 595 842] /Resources <</Font <</F1 4 0 R>>>>>>"),
        "<</Type /Font /Subtype /Type1 /BaseFont /Helvetica>>".to_owned(),
    ];
    for n in 0..pages {
        parts.push(format!("<</Type /Page /Parent 3 0 R /Contents {} 0 R>>", 6 + n * 2));
        parts.push(stream(&format!("BT /F1 24 Tf 72 700 Td (This is sheet {}) Tj ET", n + 1)));
    }
    made(&parts.iter().map(String::as_str).collect::<Vec<_>>())
}

#[test]
fn a_locked_one_wants_its_password() {
    let bytes = Arc::new(locked("secret"));
    assert_eq!(open(&bytes, "").err(), Some(Trouble::Locked));
    assert_eq!(open(&bytes, "Secret").err(), Some(Trouble::Locked));
    let pdf = open(&bytes, "secret").unwrap();
    assert_eq!(Reader::new(&pdf).read(0).unwrap().letters.text, "A secret");
}

/// Paints the first pages of a file as Windows does. This is for a process of its own: with this part of Windows in it, a
/// process may never end by itself.
#[test]
#[ignore = "is started by the tests that compare"]
fn windows_paints() {
    use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
    use windows::Storage::Streams::{DataReader, DataWriter, InMemoryRandomAccessStream};
    use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
    let Ok(order) = std::env::var("TOOLBOX_PAINT") else { return };
    let (file, out, sizes): (std::path::PathBuf, std::path::PathBuf, Vec<[u32; 2]>) = serde_json::from_str(&order).unwrap();
    let read = |page: u32, size: [u32; 2]| -> windows::core::Result<Vec<u8>> {
        let stream = InMemoryRandomAccessStream::new()?;
        let writer = DataWriter::CreateDataWriter(&stream)?;
        writer.WriteBytes(&std::fs::read(&file).unwrap())?;
        writer.StoreAsync()?.join()?;
        let page = PdfDocument::LoadFromStreamAsync(&stream)?.join()?.GetPage(page)?;
        let how = PdfPageRenderOptions::new()?;
        how.SetDestinationWidth(size[0])?;
        how.SetDestinationHeight(size[1])?;
        let out = InMemoryRandomAccessStream::new()?;
        page.RenderWithOptionsToStreamAsync(&out, &how)?.join()?;
        let reader = DataReader::CreateDataReader(&out.GetInputStreamAt(0)?)?;
        let count = out.Size()? as u32;
        reader.LoadAsync(count)?.join()?;
        let mut png = vec![0; count as usize];
        reader.ReadBytes(&mut png)?;
        Ok(png)
    };
    for (page, size) in (0..).zip(sizes) {
        if let Ok(png) = read(page, size) {
            std::fs::write(out.join(format!("windows {page}.png")), png).unwrap();
        }
    }
    let _ = unsafe { TerminateProcess(GetCurrentProcess(), 0) };
}

/// How Windows paints the first pages, and how large. It counts in points of the window, so they are a little larger than
/// `sizes`. Nothing for a page that it cannot paint.
fn of_windows(file: &std::path::Path, sizes: &[[u32; 2]], out: &std::path::Path) -> Vec<Option<(Vec<u8>, [u32; 2])>> {
    let order = serde_json::to_string(&(file, out, sizes)).unwrap();
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "viewer::pdf::tests::windows_paints", "--ignored"])
        .env("TOOLBOX_PAINT", order)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let begun = Instant::now();
    while child.try_wait().unwrap().is_none() {
        if begun.elapsed() > Duration::from_secs(40) {
            let _ = child.kill();
            panic!("Windows takes too long");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let read = |page: usize| {
        let wish = crate::viewer::worker::Wish { file: out.join(format!("windows {page}.png")), page: None, most: 0 };
        let image = crate::viewer::worker::once(&wish, false).ok()?.1;
        let _ = std::fs::remove_file(wish.file);
        Some((image.as_raw().to_vec(), image.resolution().map(|n| n as u32)))
    };
    (0..sizes.len()).map(read).collect()
}

/// The share of small fields that look different. Letters may lie half a point beside each other.
fn unlike(a: &[u8], b: &[u8], [w, h]: [u32; 2]) -> f32 {
    const SIDE: usize = 8;
    let (w, h) = (w as usize, h as usize);
    let mean = |of: &[u8], x: usize, y: usize| {
        let points = (y..(y + SIDE).min(h)).flat_map(|y| (x..(x + SIDE).min(w)).map(move |x| (y * w + x) * 4));
        let (sum, count) = points.fold((0u32, 0u32), |(s, c), at| (s + of[at..at + 3].iter().map(|n| u32::from(*n)).sum::<u32>(), c + 3));
        sum as f32 / count as f32
    };
    let fields: Vec<(usize, usize)> = (0..h).step_by(SIDE).flat_map(|y| (0..w).step_by(SIDE).map(move |x| (x, y))).collect();
    fields.iter().filter(|(x, y)| (mean(a, *x, *y) - mean(b, *x, *y)).abs() > 48.0).count() as f32 / fields.len() as f32
}

#[test]
fn pages_look_as_windows_paints_them() {
    let folder = Scratch::new("viewer pages");
    let bytes = Arc::new(sample());
    let pdf = open(&bytes, "").unwrap();
    let mut reader = Reader::new(&pdf);
    let plan = reader.plan();
    let file = folder.join("a.pdf");
    std::fs::write(&file, &*bytes).unwrap();
    let sizes: Vec<_> = plan.pages.iter().map(|p| points(*p, 800.0)).collect();
    for (page, theirs) in (0..).zip(of_windows(&file, &sizes, &folder)) {
        let (theirs, size) = theirs.unwrap();
        let ours = reader.draw(page, size, [0, 0, size[0], size[1]]).unwrap();
        let far = unlike(&ours, &theirs, size);
        assert!(far < 0.01, "page {page}: {far}");
    }
}

/// `TOOLBOX_PDFS` is a folder with PDFs of other programs. What was painted is put beside them.
#[test]
#[ignore = "needs a folder of files"]
fn real_files_look_as_windows_paints_them() {
    let folder = std::path::PathBuf::from(std::env::var("TOOLBOX_PDFS").unwrap());
    let out = folder.join("painted");
    std::fs::create_dir_all(&out).unwrap();
    for file in std::fs::read_dir(&folder).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "pdf")) {
        let name = file.file_stem().unwrap().to_string_lossy().into_owned();
        let bytes = Arc::new(std::fs::read(&file).unwrap());
        let begun = Instant::now();
        let pdf = match open(&bytes, "") {
            Ok(pdf) => pdf,
            Err(why) => {
                println!("{name}: {why:?}");
                continue;
            }
        };
        let mut reader = Reader::new(&pdf);
        let plan = reader.plan();
        println!("{name}: {} pages, {} chapters, read in {} ms, \"{}\"", plan.pages.len(), plan.chapters.len(), begun.elapsed().as_millis(), plan.title);
        let sizes: Vec<_> = plan.pages.iter().take(4).map(|p| points(*p, 800.0)).collect();
        for (page, theirs) in (0..).zip(of_windows(&file, &sizes, &out)) {
            let Some((theirs, size)) = theirs else {
                println!("  page {}: Windows cannot paint it", page + 1);
                continue;
            };
            let begun = Instant::now();
            let ours = reader.draw(page, size, [0, 0, size[0], size[1]]).unwrap();
            let drawn = begun.elapsed().as_millis();
            let begun = Instant::now();
            let read = reader.read(page).unwrap();
            let words = begun.elapsed().as_millis();
            println!("  page {}: drawn in {drawn} ms, read in {words} ms, {} letters, {} links, {:.2} % unlike", page + 1, read.letters.at.len(), read.links.len(), unlike(&ours, &theirs, size) * 100.0);
            let wide = size[0] as usize;
            let both: Vec<u8> = ours.chunks_exact(wide * 4).zip(theirs.chunks_exact(wide * 4)).flat_map(|(a, b)| [a, b].concat()).collect();
            let image = eframe::egui::ColorImage::from_rgba_unmultiplied([wide * 2, size[1] as usize], &both);
            crate::tour::write_png(&out.join(format!("{name} {}.png", page + 1)), &image).unwrap();
            std::fs::write(out.join(format!("{name} {}.txt", page + 1)), read.letters.text).unwrap();
        }
    }
}
