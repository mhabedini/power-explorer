//! The Viewer, used with keys and mouse as a user would, but without a window.

use super::*;
use crate::scratch::Scratch;
use crate::viewer::Trouble;
use crate::viewer::reading::{self, Ground};
use eframe::egui::{Event, MouseWheelUnit, PointerButton, Pos2, RawInput, TouchPhase};

struct Hand {
    ctx: Context,
    viewer: Viewer,
    time: f64,
    size: Vec2,
    copied: String,
    /// How the mouse looks.
    cursor: egui::CursorIcon,
    /// When it wants to be painted again.
    again: Duration,
}

const NONE: Modifiers = Modifiers::NONE;
const CTRL: Modifiers = Modifiers::COMMAND;

impl Hand {
    fn new(files: Vec<PathBuf>) -> Self {
        let ctx = Context::default();
        ui::install(&ctx, true);
        let mut viewer = Viewer::default();
        viewer.open(&ctx, files, 0);
        Self { ctx, viewer, time: 0.0, size: vec2(1000.0, 700.0), copied: String::new(), cursor: Default::default(), again: Duration::ZERO }
    }

    fn frame(&mut self, mut events: Vec<Event>, modifiers: Modifiers) {
        events.insert(0, Event::ModifiersChanged(modifiers));
        self.time += 0.03;
        let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, self.size));
        let input = RawInput { screen_rect, time: Some(self.time), events, focused: true, ..Default::default() };
        let viewer = &mut self.viewer;
        let out = self.ctx.run_ui(input, |ui| if viewer.fullscreen() { viewer.show_fullscreen(ui) } else { viewer.show(ui) });
        self.cursor = out.platform_output.cursor_icon;
        self.again = out.viewport_output.values().map(|v| v.repaint_delay).min().unwrap_or(Duration::MAX);
        for one in out.platform_output.commands {
            if let egui::OutputCommand::CopyText(text) = one {
                self.copied = text;
            }
        }
    }

    fn button(&mut self, at: Pos2, pressed: bool) {
        self.frame(vec![Event::PointerMoved(at), Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: NONE }], NONE);
    }

    fn click(&mut self, at: Pos2) {
        self.frame(vec![Event::PointerMoved(at)], NONE);
        self.button(at, true);
        self.button(at, false);
        self.frame(Vec::new(), NONE);
    }

    fn write(&mut self, text: &str) {
        self.frame(Vec::new(), NONE);
        self.frame(vec![Event::Text(text.into())], NONE);
    }

    /// Of the text on a page of the sample.
    fn at(&self, page: u32, x: f32, y: f32) -> Pos2 {
        self.viewer.sheets.on_screen(page, [x / 612.0, 1.0 - y / 792.0])
    }

    fn until(&mut self, what: &str, done: impl Fn(&Viewer) -> bool) {
        let begun = Instant::now();
        while !done(&self.viewer) {
            assert!(begun.elapsed() < Duration::from_secs(20), "{what} did not happen");
            std::thread::sleep(Duration::from_millis(15));
            self.frame(Vec::new(), NONE);
        }
        self.frame(Vec::new(), NONE);
    }

    /// As with a real window that nobody touches: it is only painted when it asks for it.
    fn untouched_until(&mut self, what: &str, done: impl Fn(&Viewer) -> bool) {
        let begun = Instant::now();
        let mut painted = begun;
        while !done(&self.viewer) {
            assert!(begun.elapsed() < Duration::from_secs(20), "{what} did not happen by itself");
            std::thread::sleep(Duration::from_millis(5));
            if self.ctx.has_requested_repaint() || painted.elapsed() >= self.again {
                self.frame(Vec::new(), NONE);
                painted = Instant::now();
            }
        }
    }

    fn key(&mut self, modifiers: Modifiers, key: Key) {
        for pressed in [true, false] {
            self.frame(vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }], modifiers);
        }
    }

    /// Presses at one place and lets go at another.
    fn pull(&mut self, from: Pos2, to: Pos2) {
        self.frame(vec![Event::PointerMoved(from)], NONE);
        self.button(from, true);
        self.frame(vec![Event::PointerMoved(from + (to - from) / 2.0)], NONE);
        self.frame(vec![Event::PointerMoved(to)], NONE);
        self.button(to, false);
        self.frame(Vec::new(), NONE);
    }

    fn copy(&mut self) -> String {
        self.copied.clear();
        self.frame(vec![Event::Copy], NONE);
        let begun = Instant::now();
        while self.copied.is_empty() && begun.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(5));
            self.frame(Vec::new(), NONE);
        }
        std::mem::take(&mut self.copied)
    }

    fn text_ready(&mut self) {
        self.until("the text is there", |v| v.texts.is_ready());
        for _ in 0..3 {
            self.frame(Vec::new(), NONE);
        }
    }

    fn name(&self) -> String {
        name_of(self.viewer.file().unwrap())
    }

    fn zoom(&self) -> f32 {
        self.viewer.stage.zoom().unwrap()
    }
}

fn png(file: PathBuf, size: [usize; 2]) -> PathBuf {
    crate::tour::write_png(&file, &egui::ColorImage::filled(size, Color32::from_rgb(200, 40, 40))).unwrap();
    file
}

#[test]
fn keys_go_through_the_folder() {
    let folder = Scratch::new("viewer hand");
    for name in ["b10.png", "b9.png", "c.png"] {
        png(folder.join(name), [2000, 1000]);
    }
    std::fs::write(folder.join("d.png"), "no picture at all").unwrap();
    std::fs::write(folder.join("e.txt"), "words").unwrap();
    let mut hand = Hand::new(vec![folder.join("b10.png")]);
    hand.until("the picture is there", |v| v.stage.is_ready() && v.files.len() == 4);
    assert_eq!((hand.name().as_str(), hand.viewer.at), ("b10.png", 1));
    hand.key(NONE, Key::ArrowRight);
    assert_eq!(hand.name(), "c.png");
    hand.key(NONE, Key::Home);
    assert_eq!(hand.name(), "b9.png");
    hand.key(NONE, Key::ArrowLeft);
    assert_eq!(hand.name(), "d.png", "it goes round");
    hand.until("it says what is wrong", |v| v.stage.trouble() == Some(&Trouble::Damaged));
    hand.key(NONE, Key::ArrowLeft);
    hand.until("the next one is shown all the same", |v| v.stage.head().is_some());

    // As large as fits, in its own size, and as the wheel has it.
    assert!((hand.zoom() - 0.5).abs() < 0.01, "{}", hand.zoom());
    hand.key(NONE, Key::Num1);
    hand.frame(Vec::new(), NONE);
    assert_eq!(hand.zoom(), 1.0);
    hand.until("all of its points are there", |v| v.stage.is_ready() && v.stage.head().is_some_and(|h| h.size == [2000, 1000]));
    hand.key(NONE, Key::Num0);
    hand.frame(vec![Event::PointerMoved(pos2(300.0, 300.0))], NONE);
    let wheel = Event::MouseWheel { unit: MouseWheelUnit::Line, delta: vec2(0.0, 3.0), phase: TouchPhase::Move, source: egui::MouseWheelSource::Wheel, modifiers: NONE };
    hand.frame(vec![wheel], NONE);
    (0..20).for_each(|_| hand.frame(Vec::new(), NONE));
    assert!(hand.zoom() > 0.55, "{}", hand.zoom());
    let at = pos2(500.0, 400.0);
    for _ in 0..2 {
        for pressed in [true, false] {
            hand.frame(vec![Event::PointerMoved(at), Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: NONE }], NONE);
        }
    }
    hand.frame(Vec::new(), NONE);
    assert!(hand.viewer.stage.fits(), "two clicks let it fit again");
    // Upright it is half as high as before.
    hand.key(NONE, Key::R);
    hand.frame(Vec::new(), NONE);
    assert!((hand.zoom() - 652.0 / 2000.0).abs() < 0.01, "{}", hand.zoom());

    hand.key(NONE, Key::F11);
    assert!(hand.viewer.fullscreen());
    hand.key(NONE, Key::ArrowRight);
    assert!(hand.viewer.fullscreen());
    hand.key(NONE, Key::Escape);
    assert!(!hand.viewer.fullscreen() && !hand.viewer.escaped, "first the full screen is left");
    hand.frame(vec![Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: NONE }], NONE);
    assert!(hand.viewer.escaped);
}

#[test]
fn code_is_read_folded_found_and_copied() {
    let folder = Scratch::new("viewer texts");
    let mut code = String::from("fn main() {\n    let a = \"سلام دنیا\"; // note\n    if a {\n        b();\n    }\n}\n\n");
    (0..3000).for_each(|n| code += &format!("fn number_{n}() -> u32 {{ {n} }}\n"));
    std::fs::write(folder.join("a.rs"), &code).unwrap();
    std::fs::write(folder.join("b.txt"), "یک متن فارسی\r\nand another line\r\n").unwrap();
    png(folder.join("c.png"), [20, 20]);
    let mut hand = Hand::new(vec![folder.join("a.rs")]);
    hand.untouched_until("the text and those beside it", |v| v.files.len() == 2 && v.texts.is_ready());
    hand.text_ready();
    hand.untouched_until("its colours are there", |v| v.texts.colours_of(1) >= 3);
    assert_eq!(hand.viewer.texts.rows_known(), 3007);
    assert!(hand.viewer.texts.colours_of(1) >= 3, "words of the language, a text and a note");

    // From the middle of one line into another, and with the letters of both directions.
    let at = |hand: &Hand, row, letter| hand.viewer.texts.on_screen(row, letter).unwrap();
    let (from, to) = (at(&hand, 0, 3) - vec2(3.0, 0.0), at(&hand, 2, 5) + vec2(3.0, 0.0));
    hand.pull(from, to);
    assert_eq!(hand.copy(), "main() {\r\n    let a = \"سلام دنیا\"; // note\r\n    if");
    let on = at(&hand, 1, 14);
    hand.click(on);
    hand.click(on);
    assert_eq!(hand.copy(), "سلام", "two clicks choose the word");
    hand.time += 2.0;
    (0..3).for_each(|_| hand.click(on));
    assert_eq!(hand.copy(), "    let a = \"سلام دنیا\"; // note", "and three the line");
    hand.key(NONE, Key::Escape);
    assert!(!hand.viewer.texts.has_choice() && !hand.viewer.escaped);

    // What is found far below comes into view, in any fold.
    hand.key(CTRL, Key::F);
    hand.write("number_2500");
    hand.until("it is found", |v| v.texts.find.now.is_some());
    assert_eq!(hand.viewer.texts.find.hits, [(2507, 3, 14)]);
    hand.until("it is in view", |v| (2470..2507).contains(&v.texts.first_row()));
    hand.key(NONE, Key::Escape);
    hand.frame(Vec::new(), NONE);
    hand.key(NONE, Key::End);
    hand.until("the end is there", |v| v.texts.first_row() > 2950);
    hand.key(CTRL, Key::G);
    hand.write("1000");
    hand.key(NONE, Key::Enter);
    hand.until("the line is there", |v| v.texts.first_row() == 999);
    hand.key(NONE, Key::Home);
    hand.frame(Vec::new(), NONE);

    // The arrow beside a line folds what is in it. It is copied all the same.
    let line = at(&hand, 0, 0);
    hand.text_ready();
    let left = (0..200).map(|x| line.x - x as f32).find(|x| {
        hand.frame(vec![Event::PointerMoved(pos2(*x, line.y))], NONE);
        hand.cursor == egui::CursorIcon::PointingHand
    });
    hand.click(pos2(left.expect("there is an arrow"), line.y));
    hand.untouched_until("it is folded", |v| v.texts.folded() == 1);
    hand.frame(Vec::new(), NONE);
    let (from, to) = (at(&hand, 0, 0) - vec2(4.0, 0.0), at(&hand, 1, 0) + vec2(300.0, 0.0));
    hand.pull(from, to);
    assert_eq!(hand.copy(), "fn main() {\r\n    let a = \"سلام دنیا\"; // note\r\n    if a {\r\n        b();\r\n    }\r\n}");

    // The next text, and no picture between them.
    hand.key(NONE, Key::ArrowRight);
    assert_eq!(hand.name(), "b.txt");
    hand.text_ready();
    let (first, last) = (at(&hand, 0, 0), at(&hand, 0, 11));
    assert!(first.x > last.x && first.x > 900.0, "it begins at the right: {first} {last}");
    hand.key(CTRL, Key::A);
    assert_eq!(hand.copy(), "یک متن فارسی\r\nand another line");
}

#[test]
fn a_page_leads_to_its_parts_and_to_other_files() {
    let folder = Scratch::new("viewer leaves");
    let filler = "Some words to fill the page.\n\n".repeat(80);
    let text = format!("# First\n\n[down](#the-end) and [other](b.md) and [bad](run.exe) and [far](//server/x.md)\n\n![a](c.png)\n\n![web](https://example.org/a.png)\n\n{filler}\n## The end\n\nlast **words**\n");
    std::fs::write(folder.join("a.md"), text).unwrap();
    std::fs::write(folder.join("b.md"), "# Other").unwrap();
    std::fs::write(folder.join("run.exe"), "x").unwrap();
    png(folder.join("c.png"), [60, 40]);
    let mut hand = Hand::new(vec![folder.join("a.md")]);
    hand.untouched_until("the page and the picture beside it", |v| v.files.len() == 2 && v.texts.is_ready() && v.texts.pictures_here() == 1);
    assert!(hand.viewer.texts.has_web_pictures(), "the other one is not fetched");
    let at = |hand: &Hand, letter| hand.viewer.texts.on_screen(1, letter).unwrap();
    hand.click(at(&hand, 1));
    assert!(hand.viewer.texts.first_row() > 50);
    hand.key(NONE, Key::Backspace);
    hand.frame(Vec::new(), NONE);
    assert_eq!(hand.viewer.texts.first_row(), 0);
    for (letter, why) in [(20, "does not open"), (28, "does not open")] {
        hand.click(at(&hand, letter));
        assert!(hand.viewer.texts.told().is_some_and(|t| t.contains(why)), "{letter}: {:?}", hand.viewer.texts.told());
    }
    hand.key(CTRL, Key::F);
    hand.write("last words");
    hand.until("it is found and in view", |v| v.texts.find.now.is_some() && v.texts.first_row() > 50);
    hand.key(NONE, Key::Escape);
    hand.key(CTRL, Key::A);
    let copied = hand.copy();
    assert!(copied.starts_with("First\r\n\r\ndown and other") && copied.ends_with("The end\r\n\r\nlast words"), "{copied}");
    hand.key(NONE, Key::Escape);
    hand.key(NONE, Key::Home);
    hand.frame(Vec::new(), NONE);
    hand.click(at(&hand, 10));
    hand.until("the other page is open", |v| v.texts.is_ready() && name_of(v.file().unwrap()) == "b.md");
}

#[test]
fn a_table_is_sorted_searched_and_copied() {
    let folder = Scratch::new("viewer tables");
    let mut table = String::from("name,number,note\n");
    (0..5000).for_each(|n| table += &format!("row {n},{},\"a, b\"\n", (n * 7919) % 5000));
    std::fs::write(folder.join("a.csv"), table).unwrap();
    let mut hand = Hand::new(vec![folder.join("a.csv")]);
    hand.untouched_until("the table is there", |v| v.texts.is_ready() && v.texts.cell_at((1, 1)).is_some());
    hand.text_ready();
    let cell = |hand: &Hand, cell| hand.viewer.texts.cell_at(cell).unwrap().center();
    assert_eq!(hand.viewer.texts.cell_text((1, 1)), Some("2919"));
    let (from, to) = (cell(&hand, (0, 1)), cell(&hand, (1, 2)));
    hand.pull(from, to);
    assert_eq!(hand.copy(), "0\ta, b\r\n2919\ta, b");
    // The name of the column, twice: from the largest on.
    let name = pos2(cell(&hand, (0, 1)).x, cell(&hand, (0, 1)).y - 30.0);
    for (first, second) in [("0", "1"), ("4999", "4998")] {
        hand.click(name);
        hand.until("it is sorted", |v| v.texts.cell_text((0, 1)) == Some(first) && v.texts.cell_text((1, 1)) == Some(second));
    }
    hand.key(CTRL, Key::F);
    hand.write("row 4321");
    hand.until("it is found", |v| v.texts.find.now.is_some());
    let row = hand.viewer.texts.find.now.unwrap().0;
    hand.until("the row is in view", |v| v.texts.cell_at((row, 0)).is_some() && v.texts.cell_text((row, 0)) == Some("row 4321"));
    // The same file as it is written, and back.
    hand.key(NONE, Key::Escape);
    hand.viewer.texts.change_how();
    hand.text_ready();
    assert_eq!(hand.viewer.texts.how(), Some(How::Lines));
    hand.key(CTRL, Key::Home);
    hand.text_ready();
    let (from, to) = (hand.viewer.texts.on_screen(0, 0).unwrap() - vec2(4.0, 0.0), hand.viewer.texts.on_screen(0, 3).unwrap() + vec2(4.0, 0.0));
    hand.pull(from, to);
    assert_eq!(hand.copy(), "name");
}

#[test]
fn a_name_that_says_nothing_is_a_text_or_a_picture() {
    let folder = Scratch::new("viewer names");
    std::fs::write(folder.join("a.strange"), "words in it\n").unwrap();
    std::fs::rename(png(folder.join("b.png"), [30, 20]), folder.join("b.odd")).unwrap();
    std::fs::write(folder.join("c.odd"), [0u8, 1, 2, 3, 0, 0, 200, 0]).unwrap();
    let mut hand = Hand::new(["a.strange", "b.odd", "c.odd"].map(|n| folder.join(n)).to_vec());
    hand.text_ready();
    hand.key(NONE, Key::ArrowRight);
    hand.until("the picture is there", |v| v.stage.is_ready() && v.stage.head().is_some() && !v.has_text());
    hand.key(NONE, Key::ArrowRight);
    hand.until("it is told", |v| v.stage.trouble() == Some(&Trouble::Unknown));
}

#[test]
fn a_pdf_is_read_with_keys_and_mouse() {
    let folder = Scratch::new("viewer reads");
    let file = folder.join("a.pdf");
    std::fs::write(&file, crate::viewer::pdf::tests::sample()).unwrap();
    png(folder.join("b.png"), [30, 20]);
    let mut hand = Hand::new(vec![file]);
    let there = |v: &Viewer| v.sheets.is_ready() && v.sheets.has_words(0) && v.files.len() == 2;
    hand.until("the pages are there", there);
    assert_eq!((hand.viewer.sheets.count(), hand.viewer.sheets.page()), (3, 0));

    // Words are chosen from one place to another, by a word, and by a line.
    let (from, to) = (hand.at(0, 73.0, 705.0), hand.at(0, 136.0, 705.0));
    hand.button(from, true);
    hand.frame(vec![Event::PointerMoved(from + vec2(20.0, 0.0))], NONE);
    hand.frame(vec![Event::PointerMoved(to)], NONE);
    hand.button(to, false);
    assert_eq!(hand.viewer.sheets.chosen_text(), "Hello ");
    hand.time += 1.0;
    let world = hand.at(0, 160.0, 662.0);
    hand.click(world);
    assert!(!hand.viewer.sheets.has_choice(), "one click lets go");
    // It lies in a link to the third page.
    assert_eq!(hand.viewer.sheets.page(), 2);
    hand.key(NONE, Key::Backspace);
    hand.frame(Vec::new(), NONE);
    assert_eq!(hand.viewer.sheets.page(), 0);
    hand.time += 1.0;
    let word = hand.at(0, 240.0, 667.0);
    hand.click(word);
    hand.click(word);
    assert_eq!(hand.viewer.sheets.chosen_text(), "page");
    hand.click(word);
    assert_eq!(hand.viewer.sheets.chosen_text(), "Second line, page 1");
    hand.frame(vec![Event::Copy], NONE);
    hand.frame(Vec::new(), NONE);
    assert_eq!(hand.copied, "Second line, page 1");
    hand.key(NONE, Key::Escape);
    assert!(!hand.viewer.sheets.has_choice() && !hand.viewer.escaped);
    hand.key(CTRL, Key::A);
    hand.frame(vec![Event::Copy], NONE);
    let begun = Instant::now();
    while !hand.copied.contains("side") {
        hand.frame(Vec::new(), NONE);
        std::thread::sleep(Duration::from_millis(10));
        assert!(begun.elapsed() < Duration::from_secs(20));
    }
    assert!(hand.copied.starts_with("Hello world\nSecond line, page 1\nOn its side"), "{:?}", hand.copied);

    // A link to a program is not followed.
    hand.time += 1.0;
    let program = hand.at(0, 100.0, 610.0);
    hand.click(program);
    assert!(hand.viewer.sheets.told().is_some_and(|t| t.contains("does not open")));

    // Words are found on any page.
    hand.key(CTRL, Key::F);
    hand.write("SIDE");
    hand.until("it is found", |v| v.sheets.find.now.is_some() && v.sheets.hits_text().as_deref() == Some("1 of 1"));
    assert_eq!(hand.viewer.sheets.find.now.unwrap().0, 1);
    assert_eq!(hand.viewer.sheets.page(), 1, "it is shown");
    hand.key(NONE, Key::Enter);
    hand.write(" x");
    hand.until("nothing is found", |v| v.sheets.hits_text().as_deref() == Some("Not found"));
    hand.key(NONE, Key::Escape);
    hand.frame(Vec::new(), NONE);
    assert!(!hand.viewer.sheets.find.open && !hand.viewer.escaped);

    // To a page by its number, also in Farsi digits.
    hand.key(NONE, Key::Home);
    assert_eq!(hand.viewer.sheets.page(), 0);
    hand.key(CTRL, Key::G);
    hand.write("۲");
    hand.key(NONE, Key::Enter);
    hand.frame(Vec::new(), NONE);
    assert_eq!(hand.viewer.sheets.page(), 1);
    for (key, page) in [(Key::End, 2), (Key::Home, 0)] {
        hand.key(NONE, key);
        hand.frame(Vec::new(), NONE);
        assert_eq!(hand.viewer.sheets.page(), page, "{key:?}");
    }
    let zoom = hand.viewer.sheets.zoom().unwrap();
    hand.key(NONE, Key::Plus);
    hand.key(NONE, Key::R);
    hand.until("it is drawn larger and turned", |v| v.sheets.is_ready());
    assert!((hand.viewer.sheets.zoom().unwrap() / zoom - 1.2).abs() < 0.01);
    hand.key(NONE, Key::F11);
    hand.until("on the full screen", |v| v.fullscreen() && v.sheets.is_ready());
    hand.key(NONE, Key::F11);

    // The next file and back again, to the same page.
    hand.key(NONE, Key::End);
    hand.frame(Vec::new(), NONE);
    hand.key(NONE, Key::Num0);
    hand.key(NONE, Key::ArrowRight);
    assert_eq!(hand.name(), "b.png");
    hand.until("a picture", |v| v.stage.is_ready());
    std::thread::sleep(Duration::from_millis(300));
    hand.key(NONE, Key::ArrowLeft);
    hand.until("it goes on where it was", |v| v.sheets.is_ready() && v.sheets.page() == 2);

    // In any window.
    for size in [vec2(640.0, 420.0), vec2(300.0, 200.0), vec2(2600.0, 1500.0)] {
        hand.size = size;
        hand.viewer.facts = true;
        hand.key(CTRL, Key::F);
        (0..3).for_each(|_| hand.frame(Vec::new(), NONE));
    }
}

/// Whoever cannot see a file is told what can be done.
#[test]
fn a_file_that_came_back_is_read_again() {
    let folder = Scratch::new("viewer ways on");
    let file = folder.join("a.txt");
    let mut hand = Hand::new(vec![file.clone()]);
    hand.until("it is told", |v| v.texts.trouble() == Some(&Trouble::Missing));
    std::fs::write(&file, "Here again").unwrap();
    hand.frame(Vec::new(), NONE);
    let middle = pos2(hand.size.x / 2.0, (TOP + hand.size.y) / 2.0);
    hand.click(middle + vec2(-50.0, 84.0));
    hand.text_ready();
    assert_eq!(hand.viewer.texts.trouble(), None);
}

#[test]
fn a_locked_pdf_opens_with_its_password() {
    let folder = Scratch::new("viewer locks");
    let file = folder.join("a.pdf");
    std::fs::write(&file, crate::viewer::pdf::tests::locked("se cret")).unwrap();
    let mut hand = Hand::new(vec![file]);
    hand.until("it is asked for", |v| v.sheets.trouble() == Some(&Trouble::Locked));
    hand.write("wrong");
    hand.key(NONE, Key::Enter);
    hand.until("it is asked again", |v| v.sheets.trouble() == Some(&Trouble::Locked));
    hand.write("se cret");
    hand.key(NONE, Key::Enter);
    hand.until("it is shown", |v| v.sheets.is_ready() && v.sheets.plan().is_some());
}

#[test]
fn thousands_of_pages_are_no_burden() {
    let folder = Scratch::new("viewer many");
    let file = folder.join("a.pdf");
    std::fs::write(&file, crate::viewer::pdf::tests::many(2000)).unwrap();
    let mut hand = Hand::new(vec![file]);
    let begun = Instant::now();
    hand.until("the first page", |v| v.sheets.is_ready());
    println!("2000 pages: the first after {} ms", begun.elapsed().as_millis());
    hand.key(CTRL, Key::G);
    hand.write("1500");
    hand.key(NONE, Key::Enter);
    let begun = Instant::now();
    hand.until("page 1500", |v| v.sheets.page() == 1499 && v.sheets.is_ready());
    println!("page 1500 after {} ms", begun.elapsed().as_millis());
    let begun = Instant::now();
    (0..100).for_each(|_| hand.key(NONE, Key::PageDown));
    println!("a frame takes {} µs", begun.elapsed().as_micros() / 200);
    hand.key(CTRL, Key::F);
    hand.write("sheet 1200");
    let begun = Instant::now();
    hand.until("all are looked through", |v| v.sheets.find.now.is_some_and(|n| n.0 == 1199));
    println!("found after {} ms", begun.elapsed().as_millis());
    // A place whose page has to be read once more is shown all the same.
    hand.viewer.sheets.go(0, 0.0);
    hand.viewer.sheets.forget_words();
    hand.key(NONE, Key::Enter);
    hand.until("it is shown again", |v| v.sheets.page() == 1199 && v.sheets.has_words(1199));
    // The text of all of them together.
    hand.key(NONE, Key::Escape);
    hand.key(CTRL, Key::A);
    let begun = Instant::now();
    hand.frame(vec![Event::Copy], NONE);
    while hand.copied.is_empty() {
        assert!(begun.elapsed() < Duration::from_secs(30));
        hand.frame(Vec::new(), NONE);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(hand.copied.starts_with("This is sheet 1\n") && hand.copied.ends_with("\nThis is sheet 2000"));
    assert_eq!(hand.copied.lines().count(), 2000);
    println!("all copied after {} ms", begun.elapsed().as_millis());
}

#[test]
fn a_gone_file_is_told_and_some_stay_among_themselves() {
    let folder = Scratch::new("viewer walks");
    let [a, _, c] = ["a.png", "b.png", "c.png"].map(|n| png(folder.join(n), [30, 20]));
    let mut hand = Hand::new(vec![c, a, folder.join("gone.png")]);
    hand.until("the first is there", |v| v.stage.is_ready());
    assert_eq!(hand.zoom(), 1.0, "a small one is not made larger");
    hand.key(NONE, Key::ArrowRight);
    assert_eq!(hand.name(), "a.png");
    hand.key(NONE, Key::End);
    hand.until("it says so", |v| v.stage.trouble() == Some(&Trouble::Missing));
    assert_eq!(hand.viewer.files.len(), 3);
    // What is known of a photo, in words.
    let head = Head {
        kind: Kind::Raw,
        size: [10, 10],
        full: [6000, 4000],
        page: 0,
        pages: 1,
        moves: false,
        opaque: true,
        cut: false,
        of_camera: true,
        shot: crate::viewer::shot::Shot { camera: "Canon X1".into(), aperture: Some(2.8), iso: Some(400), focal: Some(50.0), ..Default::default() },
    };
    let all = facts(&head);
    for (name, value) in [("Points", "6000 × 4000"), ("Camera", "Canon X1"), ("Aperture", "f/2.8"), ("ISO", "400"), ("Focal length", "50 mm")] {
        assert!(all.iter().any(|f| f.0 == name && f.1 == value), "{name}: {all:?}");
    }
    assert!(!all.iter().any(|f| f.0 == "Lens"), "nothing is said of what is not known");
}

#[test]
fn letters_and_slides_of_office_are_read() {
    use crate::viewer::office::tests as made;
    let folder = Scratch::new("viewer office");
    for (name, bytes) in [("a.docx", made::docx()), ("b.pptx", made::pptx()), ("c.odt", made::odt()), ("d.docx", made::locked()), ("e.docx", b"PK\x03\x04 and nothing more".to_vec())] {
        std::fs::write(folder.join(name), bytes).unwrap();
    }
    png(folder.join("f.png"), [30, 20]);
    let mut hand = Hand::new(vec![folder.join("a.docx")]);
    hand.size = vec2(1000.0, 1400.0);
    hand.untouched_until("the letter and its picture are there", |v| v.texts.is_ready() && v.texts.pictures_here() == 1);
    assert_eq!(hand.viewer.files.len(), 5, "pictures are not between them");
    // Its picture has the size that the letter gives it from the beginning on, so nothing moved.
    hand.text_ready();
    let known = |hand: &Hand, name: &str| hand.viewer.texts.known_of().into_iter().find(|f| f.0 == name).map(|f| f.1);
    assert_eq!((known(&hand, "Kind").as_deref(), known(&hand, "Title").as_deref()), (Some("Document (DOCX)"), Some("The river report")));
    // From the list of chapters to the chapter, and back.
    hand.size = vec2(1000.0, 420.0);
    hand.frame(Vec::new(), NONE);
    let at = hand.viewer.texts.on_screen(1, 1).unwrap();
    hand.click(at);
    assert_eq!(hand.viewer.texts.first_row(), 2);
    hand.key(NONE, Key::Backspace);
    hand.key(CTRL, Key::F);
    hand.write("بهار");
    hand.until("it is found", |v| v.texts.find.now.is_some_and(|h| h.0 == 15));
    hand.key(NONE, Key::Escape);
    hand.key(CTRL, Key::A);
    let copied = hand.copy();
    assert!(copied.contains("It rose twice in May") && copied.contains("North\t12\t30"), "{copied}");
    // The note above it goes when it was read.
    assert!(!hand.viewer.note_closed);
    hand.key(NONE, Key::Home);
    hand.frame(Vec::new(), NONE);
    let close = hand.viewer.texts.on_screen(0, 0).unwrap().y;
    assert!(close > 48.0 + 38.0, "the note has a place of its own");
    hand.key(NONE, Key::Escape);
    hand.key(NONE, Key::ArrowRight);
    hand.until("the slides are there", |v| v.texts.is_ready() && v.texts.page().is_some_and(|p| p.blocks.len() > 10) && name_of(v.file().unwrap()) == "b.pptx");
    assert_eq!(known(&hand, "Slides").as_deref(), Some("2"));
    hand.key(NONE, Key::ArrowRight);
    hand.until("the open one", |v| v.texts.is_ready() && name_of(v.file().unwrap()) == "c.odt");
    hand.key(NONE, Key::ArrowRight);
    hand.until("the password is told of", |v| v.texts.trouble() == Some(&Trouble::Locked));
    hand.key(NONE, Key::ArrowRight);
    hand.until("the damage is told of", |v| v.texts.trouble() == Some(&Trouble::Damaged));
    for size in [vec2(300.0, 200.0), vec2(2600.0, 1500.0)] {
        hand.size = size;
        for _ in 0..hand.viewer.files.len() {
            hand.key(NONE, Key::ArrowLeft);
            hand.frame(Vec::new(), NONE);
        }
    }
}

#[test]
fn a_web_page_is_read_from_its_beginning_on() {
    let folder = Scratch::new("viewer sites");
    let filler = "<p>Some words to fill the page, <b>and more</b> of them.</p>".repeat(6000);
    let text = format!(
        "<!doctype html><title>Long</title><link rel=stylesheet href='a%20b.css'><link rel=stylesheet href='https://example.org/b.css'><script>document.write('no')</script>\
        <main><h1>First</h1><p class=gone>hidden</p><p><a href='#end'>down</a> and <a href='https://example.org/'>out</a></p><img src='c.png'><img src='https://example.org/a.png' width=80 height=80>{filler}<h2 id=end>The end</h2><p>last words</p></main>"
    );
    std::fs::write(folder.join("a.html"), text).unwrap();
    std::fs::write(folder.join("a b.css"), ".gone { display: none }").unwrap();
    png(folder.join("c.png"), [60, 40]);
    let mut hand = Hand::new(vec![folder.join("a.html")]);
    hand.untouched_until("the beginning is there", |v| v.texts.page().is_some());
    let begun = hand.viewer.texts.page().unwrap().blocks.len();
    hand.untouched_until("the page and the picture beside it", |v| v.texts.is_ready() && v.texts.pictures_here() == 1);
    let page = hand.viewer.texts.page().unwrap();
    assert!(page.blocks.len() > 6000 && begun < 2000, "{begun} {}", page.blocks.len());
    let first = hand.viewer.texts.facts().unwrap().office.as_ref().unwrap();
    assert_eq!((first.format.as_str(), hand.viewer.texts.has_web_pictures()), ("HTML", true));
    // Styles beside it count, and those of the web are not asked for.
    hand.key(CTRL, Key::A);
    let copied = hand.copy();
    assert!(copied.starts_with("First\r\n\r\ndown and out") && copied.ends_with("The end\r\n\r\nlast words") && !copied.contains("hidden"), "{}", &copied[..80]);
    hand.key(NONE, Key::Escape);
    hand.key(CTRL, Key::F);
    hand.write("last words");
    hand.until("it is found at the end", |v| v.texts.find.now.is_some() && v.texts.first_row() > 5000);
    hand.key(NONE, Key::Escape);
    hand.key(CTRL, Key::P);
    assert!(hand.viewer.said.as_ref().is_some_and(|n| n.0.contains("browser")));
    for size in [vec2(300.0, 200.0), vec2(1000.0, 700.0)] {
        hand.size = size;
        hand.frame(Vec::new(), NONE);
    }
}

/// How long pages take from the click to the first picture of the window with words, and until all is there. For the same
/// pages in a browser there is a script. `TOOLBOX_WEB` is their folder.
#[test]
#[ignore = "takes long, and needs samples"]
fn what_a_web_page_costs() {
    let mut files: Vec<PathBuf> = std::fs::read_dir(std::env::var("TOOLBOX_WEB").unwrap()).unwrap().flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e != "css")).collect();
    files.sort();
    for file in files {
        let mut took: Vec<[f64; 4]> = Vec::new();
        for _ in 0..7 {
            let ctx = Context::default();
            ui::install(&ctx, false);
            let mut hand = Hand { ctx, viewer: Viewer::default(), time: 0.0, size: vec2(1280.0, 800.0), copied: String::new(), cursor: Default::default(), again: Duration::ZERO };
            // The letters of the window are there already when somebody opens a file.
            hand.frame(Vec::new(), NONE);
            let begun = Instant::now();
            hand.viewer.open(&hand.ctx.clone(), vec![file.clone()], 0);
            let (mut first, mut longest, mut blocks) = (None, Duration::ZERO, 0);
            loop {
                let frame = Instant::now();
                hand.frame(Vec::new(), NONE);
                longest = longest.max(frame.elapsed());
                if let Some(page) = hand.viewer.texts.page() {
                    if first.is_none() {
                        (first, blocks) = (Some(begun.elapsed()), page.blocks.len());
                    }
                }
                if hand.viewer.texts.is_ready() {
                    break;
                }
                assert!(begun.elapsed() < Duration::from_secs(30), "{:?}", hand.viewer.texts.trouble());
                std::thread::sleep(Duration::from_millis(1));
            }
            let ms = |d: Duration| d.as_secs_f64() * 1000.0;
            took.push([ms(first.unwrap_or_default()), ms(begun.elapsed()), ms(longest), blocks as f64]);
        }
        let middle = |n: usize| { let mut all: Vec<f64> = took.iter().map(|t| t[n]).collect(); all.sort_by(f64::total_cmp); all[all.len() / 2] };
        println!("{:<16} first words {:>5.0} ms ({} parts), all {:>5.0} ms, the longest picture {:>4.0} ms; the first time {:.0} / {:.0}", name_of(&file), middle(0), middle(3), middle(1), middle(2), took[0][0], took[0][1]);
    }
}

#[test]
fn a_mail_is_read_and_its_files_wait() {
    let folder = Scratch::new("viewer mails");
    std::fs::write(folder.join("a.eml"), crate::viewer::mail::tests::MAIL).unwrap();
    std::fs::write(folder.join("b.msg"), crate::viewer::mail::tests::outlook(true)).unwrap();
    let mut hand = Hand::new(vec![folder.join("a.eml")]);
    hand.untouched_until("the mail is there", |v| v.files.len() == 2 && v.texts.is_ready());
    assert!(hand.viewer.texts.has_web_pictures(), "nobody learns that it was read");
    let known = hand.viewer.texts.known_of();
    assert_eq!(known.iter().find(|f| f.0 == "Kind").unwrap().1, "Mail (EML)");
    // The last line above the text has the files.
    let letters: Vec<char> = hand.viewer.texts.words_of(1).chars().collect();
    let at = letters.iter().collect::<String>().find("bfdp.exe").map(|b| letters.iter().collect::<String>()[..b].chars().count()).unwrap();
    let place = hand.viewer.texts.on_screen(1, at as u32 + 2).unwrap();
    hand.frame(vec![Event::PointerMoved(place)], NONE);
    hand.frame(Vec::new(), NONE);
    assert_eq!(hand.cursor, egui::CursorIcon::PointingHand);
    assert_eq!(hand.viewer.texts.saves(), None, "nothing is taken out before a click");
    hand.key(NONE, Key::ArrowRight);
    hand.until("that of Outlook", |v| v.texts.is_ready() && name_of(v.file().unwrap()) == "b.msg");
    hand.key(CTRL, Key::A);
    let copied = hand.copy();
    assert!(copied.contains("سلام") && copied.contains("a.zip") && copied.contains("Rich text"), "{copied}");
}

#[test]
fn a_model_is_turned_moved_and_seen_from_all_sides() {
    use crate::viewer::model::tests as samples;
    let folder = Scratch::new("viewer models seen");
    samples::write(&folder, &samples::obj());
    samples::write(&folder, &[("a.stl", samples::stl([10.0, 20.0, 5.0])), ("b.3mf", samples::threes_of_print()), ("c.glb", samples::glb()), ("d.ply", samples::cloud(4000)), ("e.stl", b"solid nothing".to_vec()), ("z.obj", b"only words\n".to_vec())]);
    let mut hand = Hand::new(vec![folder.join("a.stl")]);
    hand.untouched_until("the model is drawn", |v| v.files.len() == 7 && v.texts.is_ready());
    let fact = |h: &Hand, name| h.viewer.texts.known_of().into_iter().find(|f| f.0 == name).map(|f| f.1).unwrap_or_default();
    assert_eq!([fact(&hand, "Kind"), fact(&hand, "Triangles"), fact(&hand, "Measures")], ["3D model (STL)", "12", "10 × 20 × 5"]);
    let shapes = |h: &Hand| -> (super::shape::Look, u32) { (h.viewer.texts.shapes.look, h.viewer.texts.shapes.draws) };
    // So many points of it are seen, where the middle of them is, and how bright they are.
    let seen = |h: &Hand| {
        let (wide, points) = h.viewer.texts.shapes.points();
        let ground = points[0];
        let own: Vec<usize> = (0..points.len()).filter(|n| (0..3).any(|i| points[*n][i].abs_diff(ground[i]) > 12)).collect();
        let many = own.len().max(1) as f32;
        let light = own.iter().map(|n| f32::from(points[*n][1])).sum::<f32>() / many;
        (own.len() as f32 / points.len() as f32, own.iter().map(|n| (n % wide) as f32).sum::<f32>() / many / wide as f32, light)
    };
    let (part, middle, _) = seen(&hand);
    assert!((0.15..0.8).contains(&part) && (middle - 0.5).abs() < 0.06, "all of it is in view: {part} {middle}");

    // Nobody does anything, and nothing is drawn again.
    let (look, draws) = shapes(&hand);
    (0..10).for_each(|_| hand.frame(Vec::new(), NONE));
    assert_eq!(shapes(&hand), (look, draws));

    let at = pos2(400.0, 400.0);
    let drag = |h: &mut Hand, button, by: Vec2| {
        let press = |pos, pressed| Event::PointerButton { pos, button, pressed, modifiers: NONE };
        h.frame(vec![Event::PointerMoved(at), press(at, true)], NONE);
        h.frame(vec![Event::PointerMoved(at + by / 2.0)], NONE);
        h.frame(vec![Event::PointerMoved(at + by)], NONE);
        h.frame(vec![press(at + by, false)], NONE);
    };
    drag(&mut hand, PointerButton::Primary, vec2(80.0, 0.0));
    let turned = shapes(&hand);
    assert!(turned.0.turn < look.turn - 0.5 && turned.0.away == [0.0; 3] && turned.1 > draws);
    drag(&mut hand, PointerButton::Secondary, vec2(200.0, 0.0));
    assert!(shapes(&hand).0.turn == turned.0.turn && seen(&hand).1 > 0.6, "it was moved to the right");
    hand.key(NONE, Key::Num0);
    assert!((seen(&hand).1 - 0.5).abs() < 0.06);
    let small = seen(&hand).0;
    hand.key(NONE, Key::Plus);
    assert!(seen(&hand).0 > small * 1.2 && hand.viewer.texts.shapes.zoom() > 1.2);

    // From above it is as wide as it is, and on its side it is as high as it was deep.
    hand.key(NONE, Key::Num5);
    let above = seen(&hand);
    hand.key(NONE, Key::Num1);
    let front = seen(&hand);
    assert!(above.2 != front.2, "each side has its light: {above:?} {front:?}");
    hand.key(NONE, Key::U);
    assert_eq!(fact(&hand, "Measures"), "10 × 5 × 20");
    hand.key(NONE, Key::U);

    // Its edges are dark.
    hand.key(NONE, Key::E);
    let before = shapes(&hand).1;
    hand.until("the edges are drawn", |v| v.texts.shapes.edges && v.texts.shapes.draws > before);
    let edged = seen(&hand);
    assert!(edged.2 < front.2, "{edged:?} {front:?}");

    // All others are seen, too, and those with colours have them.
    for (name, many) in [("b.3mf", 200), ("box.obj", 200), ("c.glb", 200), ("d.ply", 1000)] {
        let n = hand.viewer.files.iter().position(|f| f.ends_with(name)).unwrap();
        hand.viewer.go(n);
        hand.until(name, |v| v.texts.file().is_some_and(|f| f.ends_with(name)) && v.texts.is_ready());
        let (_, points) = hand.viewer.texts.shapes.points();
        let vivid = points.iter().filter(|p| p[0].max(p[1]).max(p[2]) - p[0].min(p[1]).min(p[2]) > 90).count();
        assert!(vivid * many > points.len(), "{name}: {vivid}");
    }
    // What only has the name of one is told, or shown as what it is.
    let n = hand.viewer.files.iter().position(|f| f.ends_with("z.obj")).unwrap();
    hand.viewer.go(n);
    hand.until("the lines are there", |v| v.texts.how() == Some(How::Lines) && v.texts.rows_known() > 0);
}

/// Two million triangles, from the file to the screen.
#[test]
#[ignore = "it measures"]
fn how_long_a_large_model_takes() {
    const SIDE: usize = 1000;
    let folder = Scratch::new("viewer models seen");
    let at = |x: usize, y: usize| [x as f32, y as f32, (x as f32 * 0.03).sin() * (y as f32 * 0.02).cos() * 60.0];
    let mut bytes = vec![b' '; 80];
    bytes.extend((SIDE as u32 * SIDE as u32 * 2).to_le_bytes());
    for (x, y) in (0..SIDE * SIDE).map(|n| (n % SIDE, n / SIDE)) {
        let four = [at(x, y), at(x + 1, y), at(x + 1, y + 1), at(x, y + 1)];
        for three in [[0, 1, 2], [0, 2, 3]] {
            bytes.extend([0; 12]);
            three.iter().flat_map(|n: &usize| four[*n]).for_each(|f| bytes.extend(f.to_le_bytes()));
            bytes.extend([0, 0]);
        }
    }
    std::fs::write(folder.join("large.stl"), &bytes).unwrap();
    for name in ["the first", "again"] {
        let mut hand = Hand::new(vec![folder.join("large.stl")]);
        let since = Instant::now();
        hand.until("it is drawn", |v| v.texts.is_ready());
        println!("{name}: {:?} for {} MB", since.elapsed(), bytes.len() >> 20);
        hand.viewer.texts.shapes.points();
        let since = Instant::now();
        for _ in 0..20 {
            hand.key(NONE, Key::ArrowRight);
        }
        hand.viewer.texts.shapes.points();
        println!("each turn: {:?}", since.elapsed() / 20);
        let since = Instant::now();
        let before = hand.viewer.texts.shapes.draws;
        hand.key(NONE, Key::E);
        hand.until("the edges are drawn", |v| v.texts.shapes.draws > before);
        println!("its edges: {:?}", since.elapsed());
    }
}

/// Puts files into the folder `TOOLBOX_SAMPLES`, for the picture tour.
#[test]
#[ignore = "it writes files to look at"]
fn samples_for_the_tour() {
    use crate::viewer::model::tests as samples;
    let folder = PathBuf::from(std::env::var("TOOLBOX_SAMPLES").unwrap());
    samples::write(&folder, &[("4 scene.glb", samples::glb()), ("5 print.3mf", samples::threes_of_print()), ("6 cloud.ply", samples::cloud(30_000))]);
    crate::viewer::base::tests::sample(&folder.join("7 places.sqlite"));
}

#[test]
fn a_font_shows_its_signs_and_a_text_of_ones_own() {
    let folder = Scratch::new("viewer fonts");
    std::fs::write(folder.join("a.ttf"), crate::viewer::font::tests::OWN).unwrap();
    std::fs::write(folder.join("b.woff"), crate::viewer::font::tests::packed(crate::viewer::font::tests::OWN)).unwrap();
    std::fs::write(folder.join("c.otf"), "no font").unwrap();
    let mut hand = Hand::new(vec![folder.join("a.ttf")]);
    hand.untouched_until("the letters are drawn", |v| v.files.len() == 3 && v.texts.is_ready());
    let known = hand.viewer.texts.known_of();
    assert!(known.iter().any(|f| f.0 == "Kind" && f.1 == "Font (TrueType)") && known.iter().any(|f| f.0 == "Signs"));
    // Further down stand all signs, and a click copies one.
    hand.frame(vec![Event::PointerMoved(pos2(400.0, 400.0))], NONE);
    (0..4).for_each(|_| hand.key(NONE, Key::PageDown));
    hand.until("the signs are drawn", |v| v.texts.is_ready() && !v.texts.signs().fields.is_empty());
    // It is rolled smoothly, and has to come to rest first.
    (0..40).for_each(|_| hand.frame(Vec::new(), NONE));
    let (code, field) = hand.viewer.texts.signs().fields.iter().copied().find(|f| f.1.top() > 200.0 && f.1.bottom() < 600.0).unwrap();
    hand.copied.clear();
    hand.click(field.center());
    hand.frame(Vec::new(), NONE);
    assert_eq!(hand.copied.chars().next().map(u32::from), Some(code));
    hand.key(NONE, Key::End);
    hand.key(NONE, Key::Home);
    // What is typed is written with it, and keys do not leave the file meanwhile.
    let own = hand.viewer.texts.own_field();
    hand.ctx.memory_mut(|m| m.request_focus(own));
    hand.write("Hello سلام");
    hand.key(NONE, Key::ArrowLeft);
    assert_eq!((hand.viewer.texts.signs().typed.as_deref(), hand.name().as_str()), (Some("Hello سلام"), "a.ttf"));
    hand.until("it is drawn", |v| v.texts.is_ready());
    hand.key(NONE, Key::Escape);
    hand.frame(Vec::new(), NONE);
    for (key, ready) in [(Key::ArrowRight, "b.woff"), (Key::ArrowRight, "c.otf")] {
        hand.key(NONE, key);
        hand.until(ready, |v| v.texts.is_ready() && name_of(v.file().unwrap()) == ready);
    }
    assert_eq!(hand.viewer.texts.trouble(), Some(&Trouble::Damaged));
    for size in [vec2(300.0, 200.0), vec2(1000.0, 700.0)] {
        hand.size = size;
        hand.frame(Vec::new(), NONE);
    }
}

#[test]
fn a_book_is_read_where_one_stopped() {
    use crate::viewer::novel::tests as made;
    let folder = Scratch::new("viewer novels");
    let file = folder.join("a.epub");
    std::fs::write(&file, made::epub(false)).unwrap();
    std::fs::write(folder.join("b.azw"), made::mobi(2)).unwrap();
    std::fs::write(folder.join("c.txt"), "a note").unwrap();
    let mut hand = Hand::new(vec![file.clone()]);
    hand.untouched_until("the book and its cover are there", |v| v.texts.is_ready() && v.texts.pictures_here() == 1);
    hand.text_ready();
    let known = |hand: &Hand, name: &str| hand.viewer.texts.known_of().into_iter().find(|f| f.0 == name).map(|f| f.1);
    assert_eq!([known(&hand, "Kind"), known(&hand, "Title"), known(&hand, "Author"), known(&hand, "Chapters")].map(Option::unwrap_or_default), ["Book (EPUB)", "The Long Wall", "Sam Pell", "4"]);
    let chapters = hand.viewer.texts.page().unwrap().chapters.clone();
    // From chapter to chapter, and back to the beginning of this one first.
    hand.key(CTRL, Key::PageDown);
    hand.key(CTRL, Key::PageDown);
    assert_eq!(hand.viewer.texts.first_row(), chapters[1].2);
    let read = hand.viewer.texts.read_so_far().unwrap();
    assert!(read.len() == 2 && read[0] == "A letter" && read[1].starts_with('3'), "{read:?}");
    hand.key(NONE, Key::PageDown);
    assert!(hand.viewer.texts.first_row() > chapters[1].2);
    hand.key(CTRL, Key::PageUp);
    assert_eq!(hand.viewer.texts.first_row(), chapters[1].2);
    // The same words stay at the edge when the letters grow.
    (0..3).for_each(|_| hand.key(NONE, Key::ArrowDown));
    let place = |hand: &Hand| hand.viewer.texts.place_now().unwrap();
    let before = place(&hand);
    assert!(before.1 > 0.05, "{before:?}");
    hand.key(CTRL, Key::Plus);
    hand.frame(Vec::new(), NONE);
    let after = place(&hand);
    assert!(before.0 == after.0 && (before.1 - after.1).abs() < 0.05, "{before:?} {after:?}");
    // Another one, and back: the place and the size are as they were.
    let size = hand.viewer.texts.zoom();
    hand.key(NONE, Key::ArrowRight);
    hand.until("the shop has locked it", |v| v.texts.trouble() == Some(&Trouble::Protected));
    hand.key(NONE, Key::ArrowRight);
    hand.until("the note", |v| v.texts.is_ready() && name_of(v.file().unwrap()) == "c.txt");
    assert_eq!(hand.viewer.texts.zoom(), 1.0, "that of a book is not for others");
    drop(hand);
    let mut hand = Hand::new(vec![file]);
    hand.until("the book is there again, where it was", |v| v.texts.is_ready() && v.texts.first_row() == after.0);
    assert!((place(&hand).1 - after.1).abs() < 0.05 && hand.viewer.texts.zoom() == size, "{:?}", place(&hand));
    hand.key(NONE, Key::End);
    hand.text_ready();
    assert_eq!(hand.viewer.texts.read_so_far().unwrap().last().unwrap(), "100%");
    // On another paper everything is as before.
    for ground in [Ground::Sepia, Ground::Dark, Ground::Light, Ground::Window] {
        reading::change(|r| r.ground = ground);
        for size in [vec2(300.0, 200.0), vec2(1000.0, 700.0)] {
            hand.size = size;
            hand.key(CTRL, Key::F);
            hand.key(NONE, Key::Escape);
            hand.key(NONE, Key::F11);
            hand.key(NONE, Key::F11);
        }
    }
}

#[test]
fn a_comic_is_seen_page_by_page() {
    use crate::viewer::comic::tests as made;
    let folder = Scratch::new("viewer comics");
    let pages: Vec<(String, Vec<u8>)> = (1..12).map(|n| (format!("{n}.png"), made::png([200, 300], [n * 20, 0, 0, 255]))).collect();
    let pages: Vec<(&str, &[u8])> = pages.iter().map(|p| (p.0.as_str(), &p.1[..])).collect();
    std::fs::write(folder.join("a.cbz"), made::zip(&pages)).unwrap();
    made::packed(&folder.join("b.cb7"), &pages, true, false);
    let mut hand = Hand::new(vec![folder.join("a.cbz")]);
    hand.untouched_until("the first pages are there", |v| v.sheets.is_ready());
    assert_eq!((hand.viewer.files.len(), hand.viewer.sheets.plan().unwrap().pages.len()), (2, 11));
    assert!(!hand.viewer.sheets.is_wide(), "a whole page is seen");
    assert_eq!(facts_of_pages(hand.viewer.sheets.plan().unwrap()), [("Kind", "Comic (ZIP)".to_owned()), ("Pages", "11".to_owned())]);
    hand.key(CTRL, Key::F);
    assert!(!hand.viewer.sheets.find.open, "there are no words in it");
    hand.key(CTRL, Key::G);
    hand.write("7");
    hand.key(NONE, Key::Enter);
    hand.until("page 7", |v| v.sheets.page() == 6 && v.sheets.is_ready());
    hand.key(NONE, Key::ArrowRight);
    hand.until("the password is asked for", |v| v.sheets.trouble() == Some(&Trouble::Locked));
    hand.click(pos2(500.0, 374.0));
    hand.write("گذر 1");
    hand.key(NONE, Key::Enter);
    hand.until("it is open", |v| v.sheets.is_ready() && v.sheets.plan().is_some());
    hand.key(NONE, Key::ArrowLeft);
    hand.until("the first one, where one was", |v| v.sheets.is_ready() && v.sheets.plan().is_some() && v.sheets.page() == 6);
}

#[test]
fn a_workbook_has_its_tables_beside_each_other() {
    use crate::viewer::office::tests as made;
    let folder = Scratch::new("viewer books");
    std::fs::write(folder.join("a.xlsx"), made::xlsx()).unwrap();
    let mut hand = Hand::new(vec![folder.join("a.xlsx")]);
    hand.untouched_until("the table is there", |v| v.texts.is_ready() && v.texts.cell_at((1, 1)).is_some());
    hand.text_ready();
    assert_eq!((hand.viewer.texts.cell_text((0, 1)), hand.viewer.texts.cell_text((0, 3))), (Some("1,500.50 €"), Some("01/03/2024")));
    // By the day, though it is written the other way round.
    let head = |hand: &Hand, c| { let at = hand.viewer.texts.cell_at((0, c)).unwrap().center(); pos2(at.x, at.y - 30.0) };
    let day = head(&hand, 3);
    hand.click(day);
    hand.until("it is sorted", |v| v.texts.cell_text((0, 3)) == Some("11/01/2024"));
    let (from, to) = (hand.viewer.texts.cell_at((0, 0)).unwrap().center(), hand.viewer.texts.cell_at((1, 1)).unwrap().center());
    hand.pull(from, to);
    assert_eq!(hand.copy(), "Lamp\t-20.00 €\r\nTable & chair\t1,500.50 €");
    hand.key(NONE, Key::Escape);
    let names: Vec<(String, Rect)> = hand.viewer.texts.tabs.clone();
    assert_eq!(names.iter().map(|n| n.0.as_str()).collect::<Vec<_>>(), ["Sales", "فروش", "Empty"]);
    hand.click(names[1].1.center());
    hand.until("the second table", |v| v.texts.is_ready() && v.texts.cell_text((1, 2)) == Some("1403/01/01"));
    // It goes from right to left.
    hand.text_ready();
    assert!(hand.viewer.texts.cell_at((0, 0)).unwrap().left() > hand.viewer.texts.cell_at((0, 1)).unwrap().left());
    let empty = hand.viewer.texts.tabs[2].1.center();
    hand.click(empty);
    hand.until("an empty one", |v| v.texts.rows_known() == 0 && v.texts.facts().is_some_and(|f| f.office.as_ref().is_some_and(|o| o.sheet == 2)));
    let first = hand.viewer.texts.tabs[0].1.center();
    hand.click(first);
    hand.until("and back", |v| v.texts.is_ready() && v.texts.cell_text((0, 0)) == Some("Table & chair"));
}
