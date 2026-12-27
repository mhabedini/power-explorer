use super::msg::tests::{made, packed, wide};
use super::*;
use crate::viewer::office::tests::told;
use crate::viewer::page::Page;
use crate::viewer::reader::{Answer, Facts, How, Reader, Want, Wish};
use crate::viewer::text::Store;
use crate::viewer::Trouble;

pub fn read(bytes: &[u8], name: &str) -> (Page, Facts, Reader) {
    let (mut reader, facts) = Reader::open(Store::Bytes(bytes.to_vec()), name, &Wish::default()).unwrap();
    loop {
        match reader.answer(Want::Page).unwrap() {
            Answer::Page(page) if !page.more => return (page, facts, reader),
            Answer::Page(_) => {}
            other => panic!("{other:?}"),
        }
    }
}

fn part(reader: &mut Reader, name: &str) -> Vec<u8> {
    let Answer::Part(text) = reader.answer(Want::Part(name.into())).unwrap() else { panic!() };
    text.chars().map(|c| c as u8).collect()
}

pub const MAIL: &str = concat!(
    "Return-Path: <a@example.com>\r\nFrom: =?utf-8?B?2LPYp9ix2Kc=?= <sara@example.com>\r\nTo: B <b@example.com>,\r\n C <c@example.com>\r\nCc: d@example.com\r\nSubject: =?utf-8?Q?Trip_=E2=9C=88?=\r\n",
    "Date: Tue, 1 Jul 2003 10:52:37 +0200\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=m\r\n\r\n",
    "--m\r\nContent-Type: multipart/alternative; boundary=a\r\n\r\n--a\r\nContent-Type: text/plain\r\n\r\nplain one\r\n",
    "--a\r\nContent-Type: multipart/related; boundary=r\r\n\r\n--r\r\nContent-Type: text/html; charset=utf-8\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\n",
    "<html><body><p>Hello =D8=B3=D9=84=D8=A7=D9=85, see <a href=3D\"https://example.com/a\">this</a></p><img src=3D\"cid:p1@x\"><img src=3D\"https://track.example/x.gif\"></body></html>\r\n",
    "--r\r\nContent-Type: image/png; name=p.png\r\nContent-ID: <p1@x>\r\nContent-Transfer-Encoding: base64\r\n\r\niVBORw0KGgo=\r\n--r--\r\n--a--\r\n",
    "--m\r\nContent-Type: application/pdf; name=\"..\\..\\b\u{202E}fdp.exe\"\r\nContent-Disposition: attachment\r\nContent-Transfer-Encoding: base64\r\n\r\nJVBERg==\r\n--m--\r\n"
);

#[test]
fn a_mail_has_its_head_its_text_and_its_files() {
    let (page, facts, mut reader) = read(MAIL.as_bytes(), "a.eml");
    let about = facts.office.unwrap();
    assert_eq!((about.sort, about.format.as_str(), about.title.as_str(), facts.other), (Sort::Mail, "EML", "Trip ✈", Some(How::Page)));
    let told = told(&page);
    assert_eq!(told[0], "# Trip ✈");
    assert!(told[1].starts_with("From: سارا <sara@example.com>; To: B <b@example.com>, C <c@example.com>; Copy: d@example.com; Date: 2003-07-01"), "{}", told[1]);
    assert!(told[1].ends_with("; Files: bfdp.exe"), "a name that turns itself around is not believed: {}", told[1]);
    assert_eq!(told[3..], ["Hello سلام, see this", "<part:5/a.png><https://track.example/x.gif>"]);
    assert_eq!(page.links, ["part:6/bfdp.exe", "https://example.com/a"]);
    assert_eq!((part(&mut reader, "part:6/bfdp.exe"), part(&mut reader, "part:5/a.png")), (b"%PDF".to_vec(), b"\x89PNG\r\n\x1a\n".to_vec()));
    assert_eq!(reader.answer(Want::Part("part:99/x".into())), Err(Trouble::Missing));
    // As it is written.
    let (mut reader, facts) = Reader::open(Store::Bytes(MAIL.into()), "a.eml", &Wish { how: Some(How::Lines), ..Default::default() }).unwrap();
    assert_eq!((facts.how, facts.other), (How::Lines, Some(How::Page)));
    assert!(matches!(reader.answer(Want::Rows { from: 0, count: 2 }).unwrap(), Answer::Rows(r) if r[0].text.starts_with("Return-Path")));
}

#[test]
fn plain_mails_keep_their_lines() {
    let mail = "From: a@b.example\nSubject: x\n\nHi,\nsecond line https://a.example/x. Or www.b.example!\n\n> you wrote\n>> and I\n\nend";
    let (page, ..) = read(mail.as_bytes(), "a.eml");
    let below: Vec<(String, u8)> = told(&page).into_iter().zip(page.blocks.iter().map(|b| b.quoted)).skip(3).collect();
    assert_eq!(below, [("Hi,\nsecond line https://a.example/x. Or www.b.example!".into(), 0), ("> you wrote".into(), 1), ("> > and I".into(), 2), ("end".into(), 0)]);
    assert_eq!(page.links, ["https://a.example/x", "https://www.b.example"]);
    let flowed = "From: a\nTo: b\nContent-Type: text/plain; format=flowed\n\nThis goes \non here.\nNot here.\n-- \nMe";
    assert_eq!(told(&read(flowed.as_bytes(), "a.eml").0)[2..], ["This goes on here.\nNot here.\n-- \nMe".to_owned()]);
}

#[test]
fn dates_and_names_are_understood() {
    assert_eq!(seconds("Thu, 1 Jan 1970 00:00:00 +0000"), Some(0));
    assert_eq!(seconds("Tue, 1 Jul 2003 10:52:37 +0200 (CEST)"), Some(1_057_049_557));
    assert_eq!(seconds("29 Feb 2024 23:59 EST"), Some(1_709_269_140));
    assert!(seconds("yesterday").is_none() && seconds("").is_none() && seconds("1 Foo 2020 1:2:3").is_none());
    assert_eq!([file_name("a/b\\c.txt"), file_name("con\u{202E}txt.exe"), file_name(" .. "), file_name("نامه\u{200C}ها.pdf")], ["c.txt", "contxt.exe", "file", "نامه\u{200C}ها.pdf"]);
}

#[test]
fn a_page_in_one_file_brings_its_pictures_and_styles() {
    let text = "From: <Saved by Blink>\r\nSnapshot-Content-Location: https://a.example/dir/page.html\r\nSubject: The page\r\nDate: Mon, 1 Jan 2024 00:00:00 -0000\r\nMIME-Version: 1.0\r\nContent-Type: multipart/related;\r\n\ttype=\"text/html\";\r\n\tboundary=\"b\"\r\n\r\n--b\r\nContent-Type: text/html\r\nContent-ID: <f@mhtml.blink>\r\nContent-Transfer-Encoding: quoted-printable\r\nContent-Location: https://a.example/dir/page.html\r\n\r\n<html><head><title>T</title><link rel=3D\"stylesheet\" href=3D\"cid:css-1@mhtml.blink\"></head><body><p class=3D\"no\">x</p><p>seen <a href=3D\"other.html\">o</a> <a href=3D\"https://a.example/dir/page.html#k\">k</a></p><p id=3Dk>=C3=A9</p><img src=3D\"../p.png\"><img src=3D\"gone.png\"></body></html>\r\n--b\r\nContent-Type: text/css\r\nContent-Location: cid:css-1@mhtml.blink\r\n\r\n.no { display: none }\r\n--b\r\nContent-Type: image/png\r\nContent-Transfer-Encoding: base64\r\nContent-Location: https://a.example/p.png\r\n\r\niVBORw0KGgo=\r\n--b--\r\n";
    let (page, facts, mut reader) = read(text.as_bytes(), "a.mhtml");
    let about = facts.office.unwrap();
    assert_eq!((about.sort, about.format.as_str(), about.title.as_str()), (Sort::Site, "MHTML", "The page"));
    assert_eq!(told(&page), ["seen o k", "é", "<part:3/a.png><https://a.example/dir/gone.png>"]);
    assert_eq!(page.links, ["https://a.example/dir/other.html", "#b1"]);
    assert_eq!(part(&mut reader, "part:3/a.png"), b"\x89PNG\r\n\x1a\n");
}

pub fn outlook(html: bool) -> Vec<u8> {
    let mut facts = vec![0u8; 32];
    for (tag, value) in [(0x0039_0040u32, 126_966_000_000_000_000u64), (0x3FFD_0003, 1256), (0x3FDE_0003, 65001)] {
        facts.extend(tag.to_le_bytes());
        facts.extend(6u32.to_le_bytes());
        facts.extend(value.to_le_bytes());
    }
    let mut all = vec![
        ("__properties_version1.0", facts),
        ("__substg1.0_0037001F", wide("سلام")),
        // In the letters that the mail says.
        ("__substg1.0_0C1A001E", encoding_rs::WINDOWS_1256.encode("سارا").0.into_owned()),
        ("__substg1.0_5D01001F", wide("sara@example.com")),
        ("__substg1.0_0E04001F", wide("B; C")),
        ("__substg1.0_1000001F", wide("Plain text\r\n\r\nof it")),
        ("__attach_version1.0_#00000000/__substg1.0_3707001F", wide("p.png")),
        ("__attach_version1.0_#00000000/__substg1.0_3712001F", wide("pic@1")),
        ("__attach_version1.0_#00000000/__substg1.0_37010102", b"\x89PNG\r\n\x1a\n".to_vec()),
        ("__attach_version1.0_#00000001/__substg1.0_3704001F", wide("a.zip")),
        ("__attach_version1.0_#00000001/__substg1.0_37010102", b"PK".to_vec()),
    ];
    if html {
        all.push(("__substg1.0_10090102", packed(br"{\rtf1\ansi\fromhtml1 {\*\htmltag64 <p>}Rich \b text{\*\htmltag72 </p>}{\*\htmltag84 <img src='cid:pic@1'>}}")));
    }
    made(&all)
}

#[test]
fn mails_of_outlook_are_read() {
    let (page, facts, mut reader) = read(&outlook(true), "a.msg");
    assert_eq!((facts.office.as_ref().unwrap().format.as_str(), facts.other), ("MSG", None));
    let all = told(&page);
    assert_eq!(all[0], "# سلام");
    assert!(all[1].starts_with("From: سارا <sara@example.com>; To: B; C; Date: 2003-05-") && all[1].ends_with("; Files: a.zip"), "{}", all[1]);
    assert_eq!(all[3..], ["Rich text", "<part:0/p.png>"]);
    assert_eq!((part(&mut reader, "part:1/a.zip"), part(&mut reader, "part:0/p.png").len()), (b"PK".to_vec(), 8));
    let all = told(&read(&outlook(false), "whatever").0);
    assert_eq!(all[3..], ["Plain text", "of it"]);
    assert!(all[1].ends_with("Files: p.png\na.zip"));
}

/// Whatever stands in it, it ends, and soon.
#[test]
fn broken_ones_do_no_harm() {
    let old = outlook(true);
    let mut seed = 7u32;
    let mut next = move || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as usize
    };
    for (bytes, name) in [(MAIL.as_bytes(), "a.eml"), (&old[..], "a.msg")] {
        for n in 0..300 {
            let mut broken = bytes.to_vec();
            if n % 3 == 0 {
                broken.truncate(next() % broken.len());
            }
            for _ in 0..1 + n % 12 {
                let at = next() % broken.len().max(1);
                if let Some(b) = broken.get_mut(at) {
                    *b = next() as u8;
                }
            }
            let Ok((mut reader, _)) = Reader::open(Store::Bytes(broken), name, &Wish::default()) else { continue };
            let _ = reader.answer(Want::Page);
            let _ = reader.answer(Want::Page);
            let _ = reader.answer(Want::Part("part:1/x".into()));
        }
    }
}
