//! Books that are made here, one of each kind, as nobody may hand on those of a shop.

use super::*;
use crate::viewer::comic::tests::{png, zip};
use crate::viewer::page::What;

const CSS: &str = "body { font-family: serif } .first { text-indent: 0 } i, .it { font-style: italic } h1 { text-align: center } p.note { font-size: 0.8em }";

/// So that the first pages look like those of a book.
pub const LOREM: &str = "The harbour lay quiet under the first light, and nobody on the long wall spoke of the storm that had taken two of the boats. Mira counted the ropes, as her father had taught her, and then she counted them once more. ";
pub const SHAHNAME: &str = "بامدادان که مه از روی رودخانه برخاست، آرش هنوز بیدار بود و به راه دور نگاه می‌کرد. پیرمرد گفت: «هر سفری با یک گام آغاز می‌شود»، و چراغ را خاموش کرد. ";

pub fn cover_picture() -> Vec<u8> {
    let (w, h) = (300u32, 450u32);
    let mut out = Vec::new();
    let mut to = png::Encoder::new(&mut out, w, h);
    to.set_color(png::ColorType::Rgb);
    let mut to = to.write_header().unwrap();
    let points: Vec<u8> = (0..w * h).flat_map(|n| {
        let (x, y) = (n % w, n / w);
        if (x as i32 - 150).pow(2) + (y as i32 - 170).pow(2) < 5000 { [240, 200, 90] } else if y > 300 { [20, 60, 90] } else { [40, (90 + y / 4) as u8, 140] }
    }).collect();
    to.write_image_data(&points).unwrap();
    to.finish().unwrap();
    out
}

pub fn epub(farsi: bool) -> Vec<u8> {
    let page = |title: &str, body: &str| format!("<?xml version=\"1.0\" encoding=\"utf-8\"?><!DOCTYPE html><html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>{title}</title><link rel=\"stylesheet\" href=\"../style%20one.css\"/></head><body>{body}</body></html>");
    let text = if farsi { SHAHNAME } else { LOREM };
    let (title, author, names) = if farsi { ("راه دور", "نویسندهٔ نمونه", ["آغاز", "رودخانه", "بازگشت"]) } else { ("The Long Wall", "Sam Pell", ["The harbour", "A letter", "Going back"]) };
    let one = |n: usize| {
        let long = format!("<p class=\"first\">{}</p>", text.repeat(3)) + &format!("<p>{}</p>", text.repeat(2)).repeat(14);
        let body = match n {
            0 => format!("<h1 id=\"top\">{}</h1>{long}<p>See <a href=\"c2.xhtml#letter\">the letter</a><sup><a href=\"c3.xhtml\">1</a></sup> or <a href=\"https://example.org/a\">the web</a>, <a href=\"none.xhtml\">not this</a>.</p>", names[0]),
            1 => format!("<h1>{}</h1>{long}<h2 id=\"letter\">Letter</h2><blockquote><p><i>Dear Mira</i>, come soon.</p></blockquote><hr/><ul><li>rope</li><li>lamp</li></ul>", names[1]),
            _ => format!("<h1>{}</h1>{long}<div><img src=\"../pictures/sun.png\" alt=\"The sun\"/></div><p class=\"note\">small</p>", names[2]),
        };
        page(names[n], &body)
    };
    let opf = format!("<package xmlns:dc=\"x\"><metadata><dc:title>{title}</dc:title><dc:creator>{author}</dc:creator><meta name=\"cover\" content=\"pic\"/></metadata><manifest><item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/><item id=\"c1\" href=\"text/c1.xhtml\" media-type=\"application/xhtml+xml\"/><item id=\"c2\" href=\"text/c2.xhtml\" media-type=\"application/xhtml+xml\"/><item id=\"c3\" href=\"text/c3.xhtml\" media-type=\"application/xhtml+xml\"/><item id=\"pic\" href=\"pictures/sun.png\" media-type=\"image/png\"/></manifest><spine><itemref idref=\"c1\"/><itemref idref=\"c2\"/><itemref idref=\"c3\"/></spine></package>");
    let nav = page("nav", &format!("<nav epub:type=\"toc\"><ol><li><a href=\"text/c1.xhtml\">{}</a></li><li><a href=\"text/c2.xhtml\">{}</a><ol><li><a href=\"text/c2.xhtml#letter\"><span>Letter</span></a></li></ol></li><li><a href=\"text/c3.xhtml\">{}</a></li></ol></nav><nav epub:type=\"landmarks\"><ol><li><a href=\"text/c1.xhtml\">Not this</a></li></ol></nav>", names[0], names[1], names[2]));
    zip(&[
        ("mimetype", b"application/epub+zip"),
        ("META-INF/container.xml", b"<container><rootfiles><rootfile full-path=\"OEBPS/book.opf\" media-type=\"application/oebps-package+xml\"/></rootfiles></container>"),
        ("OEBPS/book.opf", opf.as_bytes()),
        ("OEBPS/nav.xhtml", nav.as_bytes()),
        ("OEBPS/style one.css", CSS.as_bytes()),
        ("OEBPS/text/c1.xhtml", one(0).as_bytes()),
        ("OEBPS/text/c2.xhtml", one(1).as_bytes()),
        ("OEBPS/text/c3.xhtml", one(2).as_bytes()),
        ("OEBPS/pictures/sun.png", &cover_picture()),
    ])
}

fn base64(bytes: &[u8]) -> String {
    const SIGNS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    bytes.chunks(3).flat_map(|c| {
        let n = u32::from(c[0]) << 16 | u32::from(*c.get(1).unwrap_or(&0)) << 8 | u32::from(*c.get(2).unwrap_or(&0));
        (0..4).map(move |k| if k <= c.len() { SIGNS[(n >> (18 - k * 6) & 63) as usize] as char } else { '=' })
    }).collect()
}

pub fn fb2(russian: bool) -> Vec<u8> {
    let (coding, word) = if russian { ("windows-1251", "Глава") } else { ("utf-8", "Chapter") };
    let text = format!("<?xml version=\"1.0\" encoding=\"{coding}\"?><FictionBook xmlns:l=\"http://www.w3.org/1999/xlink\"><description><title-info><author><first-name>Sam</first-name><last-name>Pell</last-name></author><book-title>{word} &amp; Co</book-title><annotation><p>About it.</p></annotation><coverpage><image l:href=\"#c.png\"/></coverpage></title-info><document-info><author><nickname>maker</nickname></author></document-info></description>\
<body><title><p>{word} &amp; Co</p></title><epigraph><p>Said</p><text-author>Somebody</text-author></epigraph><section id=\"s1\"><title><p>{word} 1</p><p>The start</p></title><p>One <emphasis>two</emphasis> <strong>three</strong><a l:href=\"#n1\" type=\"note\">[1]</a>.</p><empty-line/><p>{}</p><image l:href=\"#c.png\"/><section><title><p>Inner</p></title><poem><stanza><v>First line</v><v>Second line</v></stanza></poem></section></section></body>\
<body name=\"notes\"><section id=\"n1\"><title><p>1</p></title><p>A note.</p></section></body><binary id=\"c.png\" content-type=\"image/png\">{}</binary></FictionBook>", LOREM.repeat(8), base64(&cover_picture()));
    if russian { encoding_rs::WINDOWS_1251.encode(&text).0.into_owned() } else { text.into_bytes() }
}

// --- What Kindle reads ---

/// A number that ends with the byte whose highest bit is set.
fn number(n: usize) -> Vec<u8> {
    let mut out = vec![(n & 0x7F) as u8 | 0x80];
    let mut n = n >> 7;
    while n > 0 {
        out.insert(0, (n & 0x7F) as u8);
        n >>= 7;
    }
    out
}

/// The two records of a table, with a third for its texts. A row has its name, its control byte and its numbers.
fn indx(kinds: &[[u8; 4]], rows: &[(String, u8, Vec<usize>)], texts: &[&str]) -> Vec<Vec<u8>> {
    let put = |to: &mut Vec<u8>, at: usize, n: usize| to[at..at + 4].copy_from_slice(&(n as u32).to_be_bytes());
    let blank = || [b"INDX".to_vec(), vec![0; 188]].concat();
    let mut head = blank();
    put(&mut head, 4, 192);
    put(&mut head, 24, 1);
    put(&mut head, 52, usize::from(!texts.is_empty()));
    head.extend(b"TAGX");
    head.extend((12 + kinds.len() as u32 * 4).to_be_bytes());
    head.extend(1u32.to_be_bytes());
    kinds.iter().for_each(|k| head.extend(k));
    let (mut data, mut places) = (blank(), b"IDXT".to_vec());
    for (name, control, numbers) in rows {
        places.extend((data.len() as u16).to_be_bytes());
        data.push(name.len() as u8);
        data.extend(name.bytes());
        data.push(*control);
        numbers.iter().for_each(|n| data.extend(number(*n)));
    }
    let end = data.len();
    put(&mut data, 20, end);
    put(&mut data, 24, rows.len());
    data.extend(places);
    let mut out = vec![head, data];
    if !texts.is_empty() {
        out.push(texts.iter().flat_map(|t| [number(t.len()), t.as_bytes().to_vec()].concat()).collect());
    }
    out
}

fn text_places(texts: &[&str]) -> Vec<usize> {
    texts.iter().scan(0, |at, t| Some(std::mem::replace(at, *at + number(t.len()).len() + t.len()))).collect()
}

const NAMES: [[u8; 4]; 6] = [[1, 1, 1, 0], [2, 1, 2, 0], [3, 1, 4, 0], [4, 1, 8, 0], [6, 2, 16, 0], [0, 0, 0, 1]];

struct First<'a> {
    text: usize,
    records: usize,
    packed: u16,
    version: u32,
    lock: u16,
    pictures: usize,
    huff: usize,
    tables: [usize; 4],
    said: &'a [(u32, Vec<u8>)],
}

fn first(f: &First) -> Vec<u8> {
    let size = 264u32;
    let mut out = vec![0; 16 + size as usize];
    out[..2].copy_from_slice(&f.packed.to_be_bytes());
    out[8..10].copy_from_slice(&(f.records as u16).to_be_bytes());
    out[12..14].copy_from_slice(&f.lock.to_be_bytes());
    let title = b"Title of the file";
    let mut exth = Vec::new();
    f.said.iter().for_each(|(kind, value)| exth.extend([&kind.to_be_bytes()[..], &(value.len() as u32 + 8).to_be_bytes(), value].concat()));
    let exth = [&b"EXTH"[..], &(exth.len() as u32 + 12).to_be_bytes(), &(f.said.len() as u32).to_be_bytes(), &exth].concat();
    let mut put = |at: usize, n: usize| out[at..at + 4].copy_from_slice(&(n as u32).to_be_bytes());
    put(4, f.text);
    put(16, u32::from_be_bytes(*b"MOBI") as usize);
    put(20, size as usize);
    put(28, 65001);
    put(36, f.version as usize);
    put(0x54, 16 + size as usize + exth.len());
    put(0x58, title.len());
    put(0x6C, f.pictures);
    put(0x70, f.huff);
    put(0x74, 2);
    put(0x80, 0x40);
    // Each record of the text has one byte behind it that says so.
    put(0xF0, 2);
    [0xC0, 0xF4, 0xF8, 0xFC].iter().zip(f.tables).for_each(|(at, n)| put(*at, n));
    [out, exth, title.to_vec()].concat()
}

pub fn palm(kind: &[u8; 8], records: &[Vec<u8>]) -> Vec<u8> {
    let mut out = b"A book".to_vec();
    out.resize(60, 0);
    out.extend(kind);
    out.resize(76, 0);
    out.extend((records.len() as u16).to_be_bytes());
    let mut at = 78 + records.len() * 8 + 2;
    for record in records {
        out.extend((at as u32).to_be_bytes());
        out.extend([0; 4]);
        at += record.len();
    }
    out.extend([0; 2]);
    out.extend(records.concat());
    out
}

/// In pieces of 4 KB, with what stands behind each.
fn cut(text: &[u8]) -> Vec<Vec<u8>> {
    text.chunks(4096).map(|c| [c, &[0x81]].concat()).collect()
}

/// The older kind, with links by numbers.
pub fn mobi(lock: u16) -> Vec<u8> {
    let long = format!("<p>{}</p>", LOREM.repeat(3)).repeat(12);
    let build = |to: usize| format!("<html><head><guide><reference title=\"No\" filepos=0000000001 /></guide></head><body><h1>First</h1><p>Go to <a filepos={to:010}>the second</a></p>{long}<mbp:pagebreak/><h1>Second — é</h1><p align=\"center\"><img recindex=\"00001\"/></p><p>{long}</p></body></html>");
    let place = build(0).find("<h1>Second").unwrap();
    let text = build(place);
    let names = ["First part", "Second part"];
    let at = text_places(&names);
    let table = indx(&NAMES[..], &[("0".into(), 1 | 4 | 8, vec![text.find("<h1>First").unwrap(), at[0], 0]), ("1".into(), 1 | 4 | 8, vec![place, at[1], 0])], &names);
    let texts = cut(text.as_bytes());
    let n = texts.len();
    let said = [(100, b"Sam Pell".to_vec()), (503, b"The Long Wall &amp; more".to_vec()), (201, 0u32.to_be_bytes().to_vec())];
    let head = first(&First { text: text.len(), records: n, packed: 1, version: 6, lock, pictures: n + 1 + table.len(), huff: 0, tables: [0xFFFF_FFFF, n + 1, 0xFFFF_FFFF, 0xFFFF_FFFF], said: &said });
    palm(b"BOOKMOBI", &[vec![head], texts, table, vec![cover_picture()]].concat())
}

/// The newer kind, whose text is put together from pieces.
pub fn azw3() -> Vec<u8> {
    let long = format!("<p class=\"it\">{}</p>", LOREM.repeat(2)).repeat(10);
    let pieces = [format!("<h1>First</h1><p>To <a href=\"kindle:pos:fid:0001:off:0000000000\">the second</a></p>{long}"), format!("<h1 id=\"x\">Second</h1><p><img src=\"kindle:embed:0001?mime=image/png\"/></p>{long}")];
    let (open, close) = ("<html><head><link href=\"kindle:flow:0001?mime=text/css\"/></head><body>", "</body></html>");
    let frame = open.len() + close.len();
    let html = pieces.iter().map(|p| format!("{open}{close}{p}")).collect::<String>();
    let raw = [html.as_bytes(), CSS.as_bytes()].concat();
    let second = frame + pieces[0].len();
    let skeleton = indx(&[[1, 1, 3, 0], [6, 2, 12, 0], [0, 0, 0, 1]], &[("SKEL0".into(), 0x0A, vec![1, 1, 0, frame, 0, frame]), ("SKEL1".into(), 0x0A, vec![1, 1, second, frame, second, frame])], &[]);
    let parts = indx(&[[2, 1, 1, 0], [3, 1, 2, 0], [4, 1, 4, 0], [6, 2, 8, 0], [0, 0, 0, 1]], &[(format!("{:010}", open.len()), 15, vec![0, 0, 0, 0, pieces[0].len()]), (format!("{:010}", second + open.len()), 15, vec![0, 1, 1, 0, pieces[1].len()])], &["P-//*[@aid='0']"]);
    let names = ["First part", "Second part"];
    let at = text_places(&names);
    let ncx = indx(&NAMES[..], &[("0".into(), 4 | 8 | 16, vec![at[0], 0, 0, 0]), ("1".into(), 4 | 8 | 16, vec![at[1], 1, 1, 0])], &names);
    let mut fdst = b"FDST".to_vec();
    [12, 2, 0, html.len() as u32, html.len() as u32, raw.len() as u32].iter().for_each(|n| fdst.extend(n.to_be_bytes()));
    let texts = cut(&raw);
    let n = texts.len() + 1;
    let tables = [n + skeleton.len() + parts.len() + ncx.len(), n + skeleton.len() + parts.len(), n + skeleton.len(), n];
    let said = [(100, b"Sam Pell".to_vec()), (503, b"The Long Wall".to_vec()), (201, 0u32.to_be_bytes().to_vec())];
    let head = first(&First { text: raw.len(), records: n - 1, packed: 1, version: 8, lock: 0, pictures: tables[0] + 1, huff: 0, tables, said: &said });
    palm(b"BOOKMOBI", &[vec![head], texts, skeleton, parts, ncx, vec![fdst, cover_picture()]].concat())
}

fn opened(bytes: Vec<u8>, name: &str) -> Result<(Page, Parts, About)> {
    let made = if bytes.starts_with(b"PK") { crate::viewer::office::open(bytes, name, None) } else { open(bytes, name).unwrap_or(Err(Trouble::Unknown)) };
    made.map(|m| match m { Office::Page(page, parts, about) => (page, parts, about), _ => panic!("no book") })
}

fn text(page: &Page, n: u32) -> &str {
    match &page.blocks[n as usize].what { What::Words(w) | What::Head(_, w) => &w.text, _ => "" }
}

fn chapters(page: &Page) -> Vec<(&str, u8, &str)> {
    page.chapters.iter().map(|c| (c.0.as_str(), c.1, text(page, c.2))).collect()
}

fn pictures(page: &Page) -> Vec<&str> {
    page.blocks.iter().filter_map(|b| if let What::Pictures(p) = &b.what { Some(p[0].from.as_str()) } else { None }).collect()
}

/// Where the link with this number leads.
fn led<'a>(page: &'a Page, link: &str) -> &'a str {
    let place = page.places.iter().find(|p| Some(p.0.as_str()) == link.strip_prefix('#')).unwrap_or_else(|| panic!("{link}"));
    text(page, place.1)
}

#[test]
fn an_epub_is_read() {
    let (page, mut parts, about) = opened(epub(false), "a.epub").unwrap();
    assert_eq!((about.title.as_str(), about.author.as_str(), about.format.as_str(), about.sort), ("The Long Wall", "Sam Pell", "EPUB", Sort::Novel));
    assert_eq!(chapters(&page), [("The harbour", 0, "The harbour"), ("A letter", 0, "A letter"), ("Letter", 1, "Letter"), ("Going back", 0, "Going back")]);
    assert_eq!(pictures(&page), ["OEBPS/pictures/sun.png"; 2], "the cover, and one in the text");
    assert_eq!(parts.read("OEBPS/pictures/sun.png").unwrap(), cover_picture());
    assert_eq!((led(&page, &page.links[0]), led(&page, &page.links[1]), page.links[2].as_str(), page.links.len()), ("Letter", "Going back", "https://example.org/a", 3));
    assert!(page.blocks.iter().any(|b| b.quoted > 0 || b.deep > 0));
    assert_eq!(cover(epub(false), "a.epub").unwrap(), cover_picture());
    let (page, _, about) = opened(epub(true), "a.epub").unwrap();
    assert_eq!((about.title.as_str(), chapters(&page)[1].0), ("راه دور", "رودخانه"));
}

#[test]
fn an_epub_with_an_older_list_and_small_faults_is_read() {
    let opf = "<package><metadata><title>T</title></metadata><manifest><item id='n' href='toc.ncx' media-type='application/x-dtbncx+xml'/><item id='a' href='A%20b.HTML' media-type='text/html'/><item id='x' href='gone.html' media-type='text/html'/></manifest><spine toc='n'><itemref idref='x'/><itemref idref='a'/></spine></package>";
    let ncx = "<ncx><docTitle><text>T</text></docTitle><navMap><navPoint><navLabel><text>One &amp; all</text></navLabel><content src='a b.html'/><navPoint><navLabel><text>In it</text></navLabel><content src='a%20b.html#p'/></navPoint></navPoint></navMap></ncx>";
    let bytes = zip(&[("book.opf", opf.as_bytes()), ("toc.ncx", ncx.as_bytes()), ("a b.html", b"<P>Caf\xE9<P id=p>on & on<br>end")]);
    let (page, ..) = super::epub::read(Pack::open(bytes).unwrap()).map(|m| match m { Office::Page(a, b, c) => (a, b, c), _ => panic!() }).unwrap();
    assert_eq!(chapters(&page), [("One & all", 0, "Café"), ("In it", 1, "on & on\nend")]);
}

#[test]
fn locked_books_are_left_alone() {
    let lock = |how: &str, what: &str| format!("<encryption><enc:EncryptedData><enc:EncryptionMethod Algorithm=\"{how}\"/><enc:CipherData><enc:CipherReference URI=\"{what}\"/></enc:CipherData></enc:EncryptedData></encryption>");
    let with = |lock: &str| {
        let opf = b"<package><manifest><item id='a' href='a.html' media-type='text/html'/></manifest><spine><itemref idref='a'/></spine></package>";
        opened(zip(&[("mimetype", b"application/epub+zip"), ("a.opf", opf), ("a.html", b"<p>x</p>"), ("META-INF/encryption.xml", lock.as_bytes())]), "a.epub").map(|_| ())
    };
    assert_eq!(with(&lock("http://www.w3.org/2001/04/xmlenc#aes256-cbc", "a.html")), Err(Trouble::Protected));
    assert_eq!(with(&lock("http://www.idpf.org/2008/embedding", "f.ttf")), Ok(()), "only its letters are mixed up");
    assert_eq!(opened(mobi(2), "a.mobi").err(), Some(Trouble::Protected));
}

#[test]
fn an_fb2_is_read() {
    for russian in [false, true] {
        let (page, mut parts, about) = opened(fb2(russian), "a.fb2").unwrap();
        let word = if russian { "Глава" } else { "Chapter" };
        assert_eq!((about.title, about.author.as_str()), (format!("{word} & Co"), "Sam Pell"));
        let all = chapters(&page);
        assert_eq!(all.iter().map(|c| (c.0.to_owned(), c.1)).collect::<Vec<_>>(), [(format!("{word} & Co"), 0), (format!("{word} 1 The start"), 0), ("Inner".into(), 1), ("1".into(), 0)]);
        assert_eq!(all[1].2, format!("{word} 1\nThe start"));
        assert_eq!((pictures(&page), parts.read("c.png").unwrap()), (vec!["c.png"; 2], cover_picture()));
        assert_eq!(led(&page, &page.links[0]), "1");
        assert!(page.blocks.iter().any(|b| matches!(&b.what, What::Words(w) if w.text == "One two three[1].")));
    }
    let (page, ..) = opened(zip(&[("a.fb2", &fb2(true))]), "a.fb2.zip").unwrap();
    assert_eq!(page.chapters.len(), 4);
    assert_eq!(cover(fb2(false), "a.fb2").unwrap(), cover_picture());
}

#[test]
fn the_older_kind_of_kindle_is_read() {
    let (page, mut parts, about) = opened(mobi(0), "a.mobi").unwrap();
    assert_eq!((about.title.as_str(), about.author.as_str(), about.format.as_str()), ("The Long Wall & more", "Sam Pell", "MOBI"));
    assert_eq!(chapters(&page), [("First part", 0, "First"), ("Second part", 0, "Second — é")]);
    assert_eq!((led(&page, &page.links[0]), page.links.len()), ("Second — é", 1));
    let pictures = pictures(&page);
    assert_eq!((pictures.len(), parts.read(pictures[1]).unwrap()), (2, cover_picture()));
}

#[test]
fn the_newer_kind_of_kindle_is_read() {
    let (page, mut parts, about) = opened(azw3(), "a.azw3").unwrap();
    assert_eq!((about.title.as_str(), about.format.as_str()), ("The Long Wall", "AZW3"));
    assert_eq!(chapters(&page), [("First part", 0, "First"), ("Second part", 1, "Second")]);
    assert_eq!(led(&page, &page.links[0]), "Second");
    let What::Words(words) = &page.blocks[page.chapters[1].2 as usize + 2].what else { panic!() };
    assert!(words.looks[0].1.leaning, "the styles are used");
    let pictures = pictures(&page);
    assert_eq!((pictures.len(), parts.read(pictures[1]).unwrap()), (2, cover_picture()));
}

#[test]
fn plain_text_of_old_devices_is_read() {
    let mut head = vec![0; 16];
    head[1] = 2;
    head[9] = 1;
    let book = palm(b"TEXtREAd", &[head, b"One.\nTwo\xE9.".to_vec()]);
    let (page, ..) = opened(book, "a.prc").unwrap();
    assert_eq!((page.blocks.len(), text(&page, 0)), (2, "One."));
}

#[test]
fn broken_books_do_no_harm() {
    let mut seed = 7u64;
    let mut next = move |most: usize| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) as usize % most.max(1)
    };
    for whole in [mobi(0), azw3(), fb2(false), epub(false)] {
        for _ in 0..60 {
            let mut bytes = whole.clone();
            if next(3) == 0 {
                bytes.truncate(next(whole.len()));
            }
            // Most of the numbers that matter stand at the beginning of a file.
            for _ in 0..1 + next(12) {
                let long = if next(2) == 0 { bytes.len() } else { bytes.len().min(2000) };
                if long > 0 {
                    let at = next(long);
                    bytes[at] = next(256) as u8;
                }
            }
            let _ = opened(bytes, "a.fb2");
        }
    }
}

#[test]
fn a_small_file_that_grows_is_cut() {
    let opf = "<package><manifest><item id='a' href='a.html' media-type='text/html'/><item id='b' href='b.html' media-type='text/html'/></manifest><spine><itemref idref='a'/><itemref idref='b'/></spine></package>";
    let page = zip(&[("mimetype", b"application/epub+zip"), ("a.opf", opf.as_bytes()), ("a.html", b"<p>first</p>"), ("b.html", &vec![b'x'; MOST + 10])]);
    assert!(page.len() < 1 << 20);
    let (page, ..) = opened(page, "a.epub").unwrap();
    assert_eq!((page.blocks.len(), text(&page, 0)), (2, "first"));
}

/// `cargo test what_long_books_cost -- --ignored --nocapture`: only the part that reads.
#[test]
#[ignore]
fn what_long_books_cost() {
    let begun = std::time::Instant::now;
    let words = format!("<p>{}</p>", LOREM.repeat(3)).repeat(110);
    let names: Vec<String> = (0..60).map(|n| format!("c{n}.xhtml")).collect();
    let items: String = names.iter().map(|n| format!("<item id='{n}' href='{n}' media-type='application/xhtml+xml'/>")).collect();
    let order: String = names.iter().map(|n| format!("<itemref idref='{n}'/>")).collect();
    let opf = format!("<package><manifest>{items}</manifest><spine>{order}</spine></package>");
    let page = format!("<html><body><h1>Chapter</h1>{words}</body></html>");
    let mut files = vec![("mimetype", &b"application/epub+zip"[..]), ("a.opf", opf.as_bytes())];
    files.extend(names.iter().map(|n| (n.as_str(), page.as_bytes())));
    let book = zip(&files);
    let since = begun();
    let (page, ..) = opened(book.clone(), "a.epub").unwrap();
    println!("a book of {} MB and {} paragraphs took {:?}", (words.len() * 60) >> 20, page.blocks.len(), since.elapsed());
    let since = begun();
    let text = serde_json::to_vec(&page).unwrap();
    let back: Page = serde_json::from_slice(&text).unwrap();
    println!("it is handed on as {} MB in {:?}", text.len() >> 20, since.elapsed());
    assert_eq!(back.blocks.len(), page.blocks.len());
    // Pages as a scanner makes them: nothing repeats in them.
    let folder = crate::scratch::Scratch::new("viewer comics");
    let mut seed = 1u32;
    let (w, h) = (900, 1350);
    let points: Vec<u8> = (0..w * h * 3).map(|_| { seed = seed.wrapping_mul(1664525).wrapping_add(1013904223); (seed >> 24) as u8 }).collect();
    let mut one = Vec::new();
    let mut to = png::Encoder::new(&mut one, w, h);
    to.set_color(png::ColorType::Rgb);
    to.set_compression(png::Compression::Fast);
    let mut to = to.write_header().unwrap();
    to.write_image_data(&points).unwrap();
    to.finish().unwrap();
    let names: Vec<String> = (0..160).map(|n| format!("{n}.png")).collect();
    let file = folder.join("a.cbz");
    std::fs::write(&file, zip(&names.iter().map(|n| (n.as_str(), &one[..])).collect::<Vec<_>>())).unwrap();
    println!("a comic of {} MB with 160 pages:", file.metadata().unwrap().len() >> 20);
    let mut worker = crate::viewer::worker::worker(false).unwrap();
    let since = begun();
    let plan = worker.paper(&file, "").unwrap();
    println!("  open after {:?}", since.elapsed());
    assert_eq!(plan.pages.len(), 160);
    for page in [0, 1, 150] {
        let since = begun();
        worker.draw_page(page, [600, 900]);
        println!("  page {page} after {:?}", since.elapsed());
    }
    let since = begun();
    crate::viewer::worker::once(&crate::viewer::worker::tests::wish(&file, 96), true).unwrap();
    println!("  its small picture after {:?}", since.elapsed());
}

/// Writes one of each to a folder, for looking at them in the window.
#[test]
#[ignore]
fn samples_of_books_are_written() {
    let to = std::path::PathBuf::from(std::env::var("TOOLBOX_SAMPLES").unwrap());
    let numbered = |n: u32| png([600 + n % 2 * 40, 900], [(n * 40) as u8, 120, 200 - (n * 15) as u8, 255]);
    let pages: Vec<(String, Vec<u8>)> = (1..13).map(|n| (format!("Part {}/page {n}.png", n / 7 + 1), if n == 5 { png([1240, 900], [230, 190, 60, 255]) } else if n == 1 { cover_picture() } else { numbered(n) })).collect();
    let pages: Vec<(&str, &[u8])> = pages.iter().map(|p| (p.0.as_str(), &p.1[..])).collect();
    for (name, bytes) in [("The Long Wall.epub", epub(false)), ("راه دور.epub", epub(true)), ("Chapter.fb2", fb2(false)), ("Глава.fb2", fb2(true)), ("Older.mobi", mobi(0)), ("Newer.azw3", azw3()), ("Locked.azw", mobi(2)), ("Comic.cbz", zip(&pages))] {
        std::fs::write(to.join(name), bytes).unwrap();
    }
}
