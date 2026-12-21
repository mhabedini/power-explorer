//! Speaks with the pane as the library in Windows' File Explorer does, through two pipes.

use super::words::{message, next, send};
use super::*;
use std::io::{PipeReader, PipeWriter, pipe};

struct Explorer {
    to: PipeWriter,
    news: Receiver<(u8, Vec<u8>)>,
    file: i32,
    copied: String,
}

type Seen = ([i32; 2], Vec<u8>);

impl Explorer {
    fn new() -> Self {
        let ((input, to), (from, output)): ((PipeReader, PipeWriter), (PipeReader, PipeWriter)) = (pipe().unwrap(), pipe().unwrap());
        std::thread::spawn(move || run(input, output));
        let (tell, news) = channel();
        std::thread::spawn(move || {
            let mut from = BufReader::new(from);
            while let Ok(one) = next(&mut from, 1 << 28) {
                if tell.send(one).is_err() {
                    return;
                }
            }
        });
        let mut made = Self { to, news, file: 0, copied: String::new() };
        made.say(to::GROUND, &[255, 255, 255]);
        made.say(to::SIZE, &[600, 400, 96]);
        made
    }

    fn say(&mut self, kind: u8, numbers: &[i32]) {
        send(&mut self.to, &message(kind, numbers, &[])).unwrap();
    }

    fn file(&mut self, name: &str, bytes: &[u8]) {
        self.file += 1;
        send(&mut self.to, &message(to::FILE, &[self.file], name.as_bytes())).unwrap();
        for part in bytes.chunks(1000) {
            send(&mut self.to, &message(to::BYTES, &[], part)).unwrap();
        }
        self.say(to::END, &[end::WHOLE]);
    }

    /// The next picture that is so.
    fn until(&mut self, what: &str, is_so: impl Fn(&Seen) -> bool) -> Seen {
        let begun = Instant::now();
        loop {
            let left = Duration::from_secs(20).checked_sub(begun.elapsed()).unwrap_or_else(|| panic!("{what} was not seen"));
            let (kind, body) = self.news.recv_timeout(left).unwrap_or_else(|_| panic!("{what} was not seen"));
            match kind {
                from::PICTURE => {
                    let ([file, w, h], points) = words::numbers::<3>(&body).unwrap();
                    assert_eq!(points.len(), (w * h * 4) as usize);
                    self.say(to::PAINTED, &[]);
                    let seen = ([w, h], points.to_vec());
                    if file == self.file && is_so(&seen) {
                        return seen;
                    }
                }
                from::COPY => self.copied = String::from_utf8(body).unwrap(),
                _ => {}
            }
        }
    }

    /// Goes on until a text was copied.
    fn copy(&mut self) -> String {
        self.copied.clear();
        self.say(to::KEY, &[0x43, 1, 0, held::CTRL]);
        let begun = Instant::now();
        while self.copied.is_empty() && begun.elapsed() < Duration::from_secs(10) {
            match self.news.recv_timeout(Duration::from_secs(5)) {
                Ok((from::COPY, body)) => self.copied = String::from_utf8(body).unwrap(),
                Ok((from::PICTURE, _)) => self.say(to::PAINTED, &[]),
                _ => {}
            }
        }
        std::mem::take(&mut self.copied)
    }
}

fn at(seen: &Seen, x: i32, y: i32) -> [u8; 3] {
    let n = ((y * seen.0[0] + x) * 4) as usize;
    [seen.1[n + 2], seen.1[n + 1], seen.1[n]]
}

/// How many points are not like the one in the corner, without the middle, where a circle turns while a file is on its way.
fn told(seen: &Seen) -> usize {
    let [w, h] = seen.0;
    let is_middle = |n: usize| (n as i32 % w - w / 2).abs() < 30 && (n as i32 / w - h / 2).abs() < 30;
    seen.1.chunks_exact(4).enumerate().filter(|(n, p)| !is_middle(*n) && p[..3].iter().zip(&seen.1[..3]).any(|(a, b)| a.abs_diff(*b) > 24)).count()
}

fn picture(colour: [u8; 3], side: u32) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, side, side);
    encoder.set_color(png::ColorType::Rgb);
    encoder.write_header().unwrap().write_image_data(&colour.repeat((side * side) as usize)).unwrap();
    out
}

#[test]
fn files_are_shown_one_after_the_other() {
    let mut explorer = Explorer::new();
    explorer.file(r"C:\somewhere\red.png", &picture([255, 0, 0], 200));
    let seen = explorer.until("the red picture", |s| at(s, 300, 200) == [255, 0, 0]);
    assert_eq!((seen.0, at(&seen, 20, 20)), ([600, 400], [255, 255, 255]));

    // Without the old one being closed, as when somebody goes through a list.
    explorer.file("notes.txt", b"One line\nand a second one\n".as_slice());
    explorer.until("the text", |s| (50..60_000).contains(&told(s)) && at(s, 300, 200) == [255, 255, 255]);
    explorer.say(to::KEY, &[0x41, 1, 0, held::CTRL]);
    assert_eq!(explorer.copy().trim_end().replace("\r\n", "\n"), "One line\nand a second one");

    // The place becomes larger, on a screen with smaller points.
    explorer.say(to::SIZE, &[900, 700, 144]);
    explorer.until("the larger one", |s| s.0 == [900, 700] && told(s) > 100);

    // Dark, as Explorer says it.
    explorer.say(to::CLOSE, &[]);
    explorer.say(to::GROUND, &[32, 32, 32]);
    explorer.file("blue.png", &picture([0, 0, 255], 300));
    let seen = explorer.until("the blue picture", |s| at(s, 450, 350) == [0, 0, 255]);
    assert_eq!(at(&seen, 5, 5), [32, 32, 32]);
    // Larger with the wheel, while a key is held.
    explorer.say(to::MOVE, &[450, 350, held::CTRL]);
    for _ in 0..8 {
        explorer.say(to::WHEEL, &[0, 120, held::CTRL]);
    }
    explorer.until("a larger picture", |s| at(s, 200, 100) == [0, 0, 255]);
}

#[test]
fn what_cannot_be_shown_says_so_and_the_next_one_comes() {
    let mut explorer = Explorer::new();
    explorer.file("broken.pdf", b"%PDF-1.7 and nothing else");
    explorer.until("why it is not shown", |s| told(s) > 200);
    explorer.file += 1;
    send(&mut explorer.to, &message(to::FILE, &[explorer.file], b"film.png")).unwrap();
    explorer.say(to::END, &[end::TOO_LARGE]);
    explorer.until("that it is too large", |s| told(s) > 200);
    // Nonsense in between.
    for (kind, numbers) in [(b'?', &[1, 2][..]), (to::BUTTON, &[]), (to::SIZE, &[600, 400]), (to::WHEEL, &[i32::MAX, i32::MIN, 7]), (to::LETTER, &[-1]), (to::END, &[0])] {
        explorer.say(kind, numbers);
    }
    explorer.say(to::SIZE, &[0, 0, 96]);
    explorer.say(to::SIZE, &[600, 400, 96]);
    explorer.file("green.png", &picture([0, 255, 0], 200));
    explorer.until("the green picture", |s| at(s, 300, 200) == [0, 255, 0]);
}

/// A long name, a device, and a way out of the folder.
#[test]
fn a_name_stays_a_name() {
    assert_eq!(safe(r"..\..\a\b.png"), "f b.png");
    assert_eq!(safe("con"), "f con");
    assert_eq!(safe("a:b?.t\nxt"), "f a_b_.t_xt");
    assert_eq!(safe(""), "f ");
    assert!(safe(&("x".repeat(400) + ".docx")).ends_with("x.docx"));
    let given = Given::new(1, "../x.txt").unwrap();
    let path = given.path.clone();
    assert!(path.is_file() && path.starts_with(home()));
    drop(given);
    assert!(!path.exists() && !path.parent().unwrap().exists(), "nothing is left behind");

    // The folder of another preview, which is about to put its file there.
    let begun = home().join("of another one");
    std::fs::create_dir_all(&begun).unwrap();
    sweep();
    assert!(begun.is_dir());
    std::fs::remove_dir(begun).unwrap();
}
