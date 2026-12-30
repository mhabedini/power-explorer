//! A folder in a tab, used with mouse and keys as a user would, but without a window.

use super::*;
use crate::scratch::Scratch;
use eframe::egui::{Event, PointerButton, RawInput, Vec2, pos2, vec2};

struct Hand {
    ctx: Context,
    explorer: Explorer,
    time: f64,
    wishes: Vec<Wish>,
}

const TAB: u64 = 7;

impl Hand {
    fn new(folder: &Path) -> Self {
        let ctx = Context::default();
        crate::ui::install(&ctx, true);
        let mut explorer = Explorer::default();
        explorer.open(&ctx, TAB, Place::Folder(folder.to_string_lossy().into_owned()));
        let mut hand = Self { ctx, explorer, time: 0.0, wishes: Vec::new() };
        hand.until("the folder is read", |h| h.browse().ready);
        hand
    }

    fn browse(&self) -> &Browse {
        &self.explorer.tabs[&TAB]
    }

    fn frame(&mut self, mut events: Vec<Event>, modifiers: Modifiers) {
        events.insert(0, Event::ModifiersChanged(modifiers));
        self.time += 0.03;
        let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, vec2(1100.0, 750.0)));
        let input = RawInput { screen_rect, time: Some(self.time), events, focused: true, ..Default::default() };
        let (explorer, wishes) = (&mut self.explorer, &mut self.wishes);
        let _ = self.ctx.run_ui(input, |ui| {
            explorer.begin();
            wishes.extend(explorer.show(ui, TAB));
        });
    }

    fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let begun = Instant::now();
        while !done(self) {
            assert!(begun.elapsed() < Duration::from_secs(10), "{what} did not happen. There is {:?}", self.names());
            std::thread::sleep(Duration::from_millis(15));
            self.frame(Vec::new(), Modifiers::NONE);
        }
        self.frame(Vec::new(), Modifiers::NONE);
    }

    fn key(&mut self, modifiers: Modifiers, key: Key) {
        for pressed in [true, false] {
            self.frame(vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }], modifiers);
        }
    }

    fn write(&mut self, text: &str) {
        self.frame(vec![Event::Text(text.into())], Modifiers::NONE);
    }

    fn press(&mut self, at: Pos2, button: PointerButton, modifiers: Modifiers) {
        self.frame(vec![Event::PointerMoved(at)], modifiers);
        for pressed in [true, false] {
            self.frame(vec![Event::PointerButton { pos: at, button, pressed, modifiers }], modifiers);
        }
    }

    /// In the middle of the name of something in the list.
    fn at(&self, name: &str) -> Pos2 {
        let n = self.names().iter().position(|n| n == name).unwrap_or_else(|| panic!("{name} is not there"));
        let rect = view::on_screen(&self.ctx, TAB, self.browse(), n).unwrap();
        pos2(rect.left() + 60.0, rect.center().y)
    }

    fn click(&mut self, name: &str, modifiers: Modifiers) {
        let at = self.at(name);
        self.press(at, PointerButton::Primary, modifiers);
        // Long enough that the next click is not the second half of a double one.
        self.time += 1.0;
    }

    fn names(&self) -> Vec<String> {
        let browse = self.browse();
        (0..browse.flat.len()).filter_map(|n| browse.at(n)).map(|e| e.name.clone()).collect()
    }

    fn chosen(&self) -> Vec<String> {
        self.browse().picked().into_iter().map(|e| e.name).collect()
    }
}

fn made(name: &str) -> Scratch {
    let folder = Scratch::new(name);
    std::fs::create_dir(folder.join("Trip")).unwrap();
    for file in ["apples.txt", "bread.txt", "cheese.txt", "dates.txt", "Trip/inside.txt"] {
        std::fs::write(folder.join(file), file).unwrap();
    }
    folder
}

const NONE: Modifiers = Modifiers::NONE;
const CTRL: Modifiers = Modifiers { alt: false, ctrl: true, shift: false, mac_cmd: false, command: true };

#[test]
fn clicks_and_keys_choose() {
    let folder = made("explorer hand");
    let mut hand = Hand::new(&folder);
    assert_eq!(hand.names(), ["Trip", "apples.txt", "bread.txt", "cheese.txt", "dates.txt"]);
    hand.click("apples.txt", NONE);
    assert_eq!(hand.chosen(), ["apples.txt"]);
    hand.click("cheese.txt", CTRL);
    assert_eq!(hand.chosen(), ["apples.txt", "cheese.txt"]);
    hand.click("apples.txt", NONE);
    hand.click("dates.txt", Modifiers::SHIFT);
    assert_eq!(hand.chosen().len(), 4);
    // An empty place lets go of them.
    hand.press(pos2(700.0, 600.0), PointerButton::Primary, NONE);
    assert!(hand.chosen().is_empty());
    hand.key(CTRL, Key::A);
    assert_eq!(hand.chosen().len(), 5);
    hand.time += 5.0;
    hand.write("c");
    assert_eq!(hand.chosen(), ["cheese.txt"]);
    hand.key(NONE, Key::ArrowDown);
    assert_eq!(hand.chosen(), ["dates.txt"]);
    hand.key(NONE, Key::Home);
    assert_eq!(hand.chosen(), ["Trip"]);

    // Into the folder, and back to where it was.
    hand.key(NONE, Key::Enter);
    hand.until("the folder is open", |h| h.names() == ["inside.txt"]);
    hand.key(NONE, Key::Backspace);
    hand.until("the folder above is open", |h| h.names().len() == 5);
    assert_eq!(hand.chosen(), ["Trip"]);
    let at = hand.at("Trip");
    hand.press(at, PointerButton::Primary, NONE);
    hand.press(at, PointerButton::Primary, NONE);
    hand.until("a double click opens it", |h| h.names() == ["inside.txt"]);
    hand.key(Modifiers::ALT, Key::ArrowLeft);
    hand.until("it went back", |h| h.names().len() == 5);
    hand.press(at, PointerButton::Middle, NONE);
    assert!(matches!(&hand.wishes[..], [Wish::Tab(Place::Folder(path), false)] if path.ends_with("Trip")), "a tab of its own");

    // A frame that is drawn with the mouse takes what it touches.
    hand.key(NONE, Key::Escape);
    let (from, to) = (pos2(1000.0, hand.at("dates.txt").y + 60.0), hand.at("cheese.txt") + Vec2::X * 40.0);
    let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: NONE };
    for event in [Event::PointerMoved(from), button(from, true), Event::PointerMoved(from.lerp(to, 0.5)), Event::PointerMoved(to), button(to, false)] {
        hand.frame(vec![event], NONE);
    }
    assert_eq!(hand.chosen(), ["cheese.txt", "dates.txt"]);
}

#[test]
fn files_are_named_and_removed() {
    let _alone = work::alone();
    let folder = made("explorer deeds");
    let mut hand = Hand::new(&folder);
    let is = |name: &str| folder.join(name).exists();

    // Only the name is marked, so that its end stays.
    hand.click("bread.txt", NONE);
    hand.key(NONE, Key::F2);
    hand.frame(Vec::new(), NONE);
    hand.write("butter");
    hand.key(NONE, Key::Enter);
    hand.until("the new name is shown", |h| h.names().contains(&"butter.txt".to_owned()));
    assert!(is("butter.txt") && !is("bread.txt"));
    hand.until("it is still chosen", |h| h.chosen() == ["butter.txt"]);

    // A new folder can be named at once.
    hand.key(CTRL | Modifiers::SHIFT, Key::N);
    hand.until("a name is asked for", |h| h.browse().renaming.is_some());
    hand.write("Plans");
    hand.key(NONE, Key::Enter);
    hand.until("the folder is there", |h| h.names().contains(&"Plans".to_owned()));
    assert!(folder.join("Plans").is_dir());

    hand.click("apples.txt", NONE);
    hand.key(NONE, Key::Delete);
    hand.until("it is in the bin", |h| !h.names().contains(&"apples.txt".to_owned()));
    assert!(!is("apples.txt"));
    hand.key(CTRL, Key::Z);
    hand.until("the work is over", |_| !work::is_busy());
    assert_eq!(hand.explorer.told.as_ref().map(|t| t.text.as_str()), None);
    hand.until("it came back", |h| h.names().contains(&"apples.txt".to_owned()));

    // What another program does is seen.
    std::fs::write(folder.join("new one.txt"), "").unwrap();
    hand.until("the new file is seen", |h| h.names().contains(&"new one.txt".to_owned()));

    // Whoever chooses something while the work goes on keeps it, as the next key might delete it.
    hand.click("dates.txt", NONE);
    hand.key(NONE, Key::F2);
    hand.frame(Vec::new(), NONE);
    hand.write("zebra");
    hand.key(NONE, Key::Enter);
    hand.click("apples.txt", NONE);
    hand.until("it has its name", |h| !work::is_busy() && h.names().contains(&"zebra.txt".to_owned()));
    let begun = Instant::now();
    while begun.elapsed() < Duration::from_millis(400) {
        hand.frame(Vec::new(), NONE);
    }
    assert_eq!(hand.chosen(), ["apples.txt"]);
}

#[test]
fn the_menu_opens_and_runs() {
    let folder = made("explorer right");
    let mut hand = Hand::new(&folder);
    let at = hand.at("cheese.txt");
    hand.press(at, PointerButton::Secondary, NONE);
    assert_eq!(hand.chosen(), ["cheese.txt"], "it is chosen first");
    assert!(hand.explorer.menu.is_some());
    hand.key(NONE, Key::Escape);
    assert!(hand.explorer.menu.is_none());
    // The first line with the keys, which opens a folder.
    let at = hand.at("Trip");
    hand.press(at, PointerButton::Secondary, NONE);
    std::thread::sleep(Duration::from_millis(200));
    hand.frame(Vec::new(), NONE);
    hand.key(NONE, Key::ArrowDown);
    hand.key(NONE, Key::Enter);
    hand.until("the folder is open", |h| h.names() == ["inside.txt"]);
}

#[test]
fn an_address_and_a_search_are_typed() {
    let folder = made("explorer typed");
    let mut hand = Hand::new(&folder);
    hand.key(CTRL, Key::L);
    hand.frame(Vec::new(), NONE);
    hand.write(&folder.join("Trip").to_string_lossy());
    hand.key(NONE, Key::Enter);
    hand.until("the folder is open", |h| h.names() == ["inside.txt"]);
    hand.key(Modifiers::ALT, Key::ArrowUp);
    hand.until("the folder above is open", |h| h.names().len() == 5);
    hand.key(CTRL, Key::F);
    hand.frame(Vec::new(), NONE);
    hand.write("ins");
    hand.until("it is found below", |h| h.names() == ["inside.txt"]);
    let browse = hand.browse();
    assert_eq!(browse.from_here(browse.at(0).unwrap()), "Trip");
    hand.key(NONE, Key::Escape);
    hand.until("all are shown again", |h| h.names().len() == 5);
}

/// Where a column begins and ends on the screen, by what its name says to a reader of the screen.
fn heading(hand: &mut Hand, by: By) -> Rect {
    let name = crate::explorer::columns::ALL.iter().find(|a| a.0 == by).unwrap().1;
    // Twice: what is read here is from the frame before the last.
    hand.frame(Vec::new(), NONE);
    hand.frame(Vec::new(), NONE);
    hand.ctx.read_response(view::list_id(TAB).with(("sort", name))).unwrap().rect
}

fn drag(hand: &mut Hand, from: Pos2, to: Pos2) {
    let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: NONE };
    hand.frame(vec![Event::PointerMoved(from)], NONE);
    hand.frame(vec![button(from, true)], NONE);
    for part in 1..=8 {
        hand.frame(vec![Event::PointerMoved(from + (to - from) * (part as f32 / 8.0))], NONE);
    }
    hand.frame(vec![button(to, false)], NONE);
    hand.frame(Vec::new(), NONE);
}

/// Alone, as the widths are the same for all: `cargo test panes_are_pulled -- --ignored`
#[test]
#[ignore]
fn panes_are_pulled_in_both_languages() {
    let folder = made("explorer panes");
    let mut hand = Hand::new(&folder);
    crate::explorer::settings::change(|s| (s.side, s.preview) = (true, true));
    for farsi in [false, true] {
        crate::i18n::set(if farsi { crate::prefs::Language::Farsi } else { crate::prefs::Language::English });
        hand.frame(Vec::new(), NONE);
        // From the side where a line begins.
        let at = |x: f32, y: f32| pos2(if farsi { 1100.0 - x } else { x }, y);
        assert_eq!([SIDE.now(), PREVIEW.now()], [230.0, 300.0]);
        let list = |h: &Hand| view::on_screen(&h.ctx, TAB, h.browse(), 1).unwrap().width();
        let before = list(&hand);
        drag(&mut hand, at(228.0, 400.0), at(178.0, 400.0));
        assert_eq!((SIDE.now(), PREVIEW.now()), (180.0, 300.0));
        // The preview ends 9 points before the window does.
        drag(&mut hand, at(791.0 + 2.0, 400.0), at(791.0 + 62.0, 400.0));
        assert_eq!((SIDE.now(), PREVIEW.now()), (180.0, 240.0));
        assert!(list(&hand) >= before, "the list has what they gave");
        // The search begins 230 before the end of its row.
        drag(&mut hand, at(862.0, 23.0), at(812.0, 23.0));
        drag(&mut hand, at(812.0, 23.0), at(762.0, 23.0));
        assert_eq!(bars::SEARCH.now(), 330.0);
        // Neither can be pulled over the list.
        drag(&mut hand, at(178.0, 400.0), at(1090.0, 400.0));
        assert_eq!(SIDE.now(), 1100.0 - LEFT);
        for (x, y) in [(1100.0 - LEFT - 2.0, 400.0), (853.0, 400.0), (762.0, 23.0)] {
            hand.time += 1.0;
            hand.press(at(x, y), PointerButton::Primary, NONE);
            hand.press(at(x, y), PointerButton::Primary, NONE);
        }
        assert_eq!([SIDE.now(), PREVIEW.now(), bars::SEARCH.now()], [230.0, 300.0, 230.0]);
    }
    crate::i18n::set(crate::prefs::Language::English);
}

/// All in one, as the columns are the same in every folder.
#[test]
fn columns_have_a_width_of_their_own_and_more_can_be_added() {
    let folder = made("explorer wide");
    let mut hand = Hand::new(&folder);
    crate::explorer::settings::change(|s| s.table.clear());
    let shown = || crate::explorer::settings::get().table.iter().map(|c| c.0).collect::<Vec<_>>();
    let [name, changed, size] = [By::Name, By::Changed, By::Size].map(|by| heading(&mut hand, by));
    assert_eq!(name.width(), 320.0 - 12.0, "it does not fill the window");
    assert!(name.right() < changed.left() && size.right() + 100.0 < hand.ctx.content_rect().right());
    assert!(shown().is_empty());

    // A click sorts, and the next one turns it around.
    hand.press(size.center(), PointerButton::Primary, NONE);
    let sorted = |h: &Hand| h.browse().view.map(|v| (v.by, v.down));
    assert_eq!(sorted(&hand), Some((By::Size, true)));
    hand.press(size.center(), PointerButton::Primary, NONE);
    assert_eq!(sorted(&hand), Some((By::Size, false)));

    // Its far edge makes it wider, and those behind it move on.
    drag(&mut hand, name.right_center() + vec2(5.0, 0.0), name.right_center() + vec2(65.0, 0.0));
    let wider = heading(&mut hand, By::Name);
    assert!((wider.width() - name.width() - 60.0).abs() < 8.0, "{} {}", wider.width(), name.width());
    let moved = heading(&mut hand, By::Changed);
    assert!((moved.left() - changed.left() - (wider.width() - name.width())).abs() < 0.5 && moved.width() == changed.width());
    assert_eq!(sorted(&hand), Some((By::Size, false)), "that was no click");

    // Another one comes behind the last, with what the files say.
    hand.explorer.tabs.get_mut(&TAB).unwrap().chosen.clear();
    let mut browse = hand.explorer.tabs.remove(&TAB).unwrap();
    let ctx = hand.ctx.clone();
    hand.explorer.act(&ctx, TAB, &mut browse, Do::Column(By::Ending));
    hand.explorer.tabs.insert(TAB, browse);
    assert_eq!(shown().last(), Some(&By::Ending));
    let [kind, size, ending] = [By::Kind, By::Size, By::Ending].map(|by| heading(&mut hand, by));
    assert!(ending.left() > size.right() && size.left() > kind.right());

    // It is dragged before the size, and never before the name.
    drag(&mut hand, ending.center(), pos2(size.left() + 4.0, ending.center().y));
    assert_eq!(shown(), [By::Name, By::From, By::Changed, By::Kind, By::Ending, By::Size]);
    let ending = heading(&mut hand, By::Ending);
    drag(&mut hand, ending.center(), pos2(wider.left() + 5.0, ending.center().y));
    let all = shown();
    assert!(all[0] == By::Name && all.iter().position(|b| *b == By::Ending) < all.iter().position(|b| *b == By::Changed), "{all:?}");

    // When all of them do not fit, they are moved sideways.
    crate::explorer::settings::change(|s| s.table = crate::explorer::columns::ALL.iter().map(|a| (a.0, a.2)).collect());
    let before = heading(&mut hand, By::Changed);
    let at = hand.at("cheese.txt");
    hand.frame(vec![Event::PointerMoved(at)], NONE);
    hand.frame(vec![Event::MouseWheel { unit: eframe::egui::MouseWheelUnit::Point, delta: vec2(-300.0, 0.0), phase: eframe::egui::TouchPhase::Move, source: eframe::egui::MouseWheelSource::Wheel, modifiers: NONE }], NONE);
    hand.until("it moved", |h| h.browse().aside > 250.0);
    assert!(heading(&mut hand, By::Changed).left() < before.left() - 200.0);
    // The files are asked, and those that say nothing are no harm.
    hand.until("the files were asked", |h| h.browse().facts.waiting == 0);
    let face = face();
    hand.explorer.tabs.get_mut(&TAB).unwrap().set_view(&face, |v| v.by = By::Length);
    hand.frame(Vec::new(), NONE);
    assert_eq!(hand.names().len(), 5);

    // The usual ones come back, and a double click makes one as wide as what is in it.
    crate::explorer::settings::change(|s| s.table.clear());
    let name = heading(&mut hand, By::Name);
    assert_eq!((hand.browse().aside, name.width()), (0.0, 308.0));
    let edge = name.right_center() + vec2(5.0, 0.0);
    hand.press(edge, PointerButton::Primary, NONE);
    hand.press(edge, PointerButton::Primary, NONE);
    let fitted = heading(&mut hand, By::Name).width();
    assert!(fitted < 250.0 && fitted >= 98.0, "{fitted}");
    crate::explorer::settings::change(|s| s.table.clear());
}

/// Every view and both ways of reading, with and without the side and the preview.
#[test]
fn nothing_breaks_in_a_small_window() {
    let folder = made("explorer small");
    let mut hand = Hand::new(&folder);
    for how in [How::Details, How::List, How::Icons(48), How::Icons(256)] {
        let face = face();
        hand.explorer.tabs.get_mut(&TAB).unwrap().set_view(&face, |v| (v.how, v.group) = (how, Group::Kind));
        for size in [vec2(420.0, 300.0), vec2(700.0, 420.0), vec2(2600.0, 1400.0)] {
            hand.time += 0.03;
            let input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)), time: Some(hand.time), ..Default::default() };
            let explorer = &mut hand.explorer;
            let _ = hand.ctx.run_ui(input, |ui| drop(explorer.show(ui, TAB)));
        }
        hand.frame(Vec::new(), NONE);
    }
}

#[test]
fn space_shows_it_large() {
    let folder = made("explorer look");
    for name in ["one.png", "two.png"] {
        crate::tour::write_png(&folder.join(name), &egui::ColorImage::filled([60, 40], egui::Color32::RED)).unwrap();
    }
    let mut hand = Hand::new(&folder);
    let large = |h: &Hand| h.explorer.large.is_some();
    hand.click("bread.txt", NONE);
    hand.write(" ");
    assert!(large(&hand) && hand.chosen() == ["bread.txt"], "it is still chosen");
    hand.key(NONE, Key::ArrowRight);
    assert!(large(&hand) && hand.chosen() == ["cheese.txt"], "the next one, without closing it");
    hand.key(NONE, Key::ArrowUp);
    assert_eq!(hand.chosen(), ["bread.txt"]);
    hand.frame(vec![Event::Key { key: Key::Space, physical_key: None, pressed: true, repeat: false, modifiers: NONE }, Event::Text(" ".into())], NONE);
    assert!(!large(&hand), "the same key closes it, and does not open it again");
    hand.frame(Vec::new(), NONE);
    assert!(!large(&hand));

    // In a name that is being typed it is a letter.
    hand.time += 5.0;
    hand.write("b");
    hand.write(" ");
    assert!(!large(&hand));
    // With Ctrl it lets go of what is chosen, as before.
    hand.key(CTRL, Key::Space);
    assert!(hand.chosen().is_empty());

    hand.click("one.png", NONE);
    std::thread::sleep(Duration::from_millis(1050));
    hand.write(" ");
    assert!(large(&hand));
    hand.key(NONE, Key::Enter);
    assert!(!large(&hand));
    let files = ["one.png", "two.png"].map(|n| folder.join(n)).to_vec();
    assert_eq!(hand.wishes, [Wish::View(files, 0)], "the Viewer gets the ones beside it, too");
}

#[test]
fn a_text_is_seen_large_and_opens_in_its_own_program() {
    let folder = Scratch::new("explorer writes");
    std::fs::write(folder.join("a.md"), "# One\n\nwords\n").unwrap();
    std::fs::write(folder.join("b.json"), "{\"a\": [1, 2]}").unwrap();
    let mut hand = Hand::new(&folder);
    fn texts(h: &Hand) -> &crate::pages::viewer::texts::Texts {
        &h.explorer.large.as_ref().expect("the quick look is open").texts
    }
    hand.click("a.md", NONE);
    hand.write(" ");
    hand.until("the page is there", |h| texts(h).is_ready() && texts(h).how() == Some(crate::viewer::reader::How::Page));
    hand.key(NONE, Key::ArrowDown);
    hand.until("the next one, with its colours", |h| texts(h).is_ready() && texts(h).colours_of(0) >= 2);
    assert_eq!(hand.chosen(), ["b.json"]);
    hand.key(CTRL, Key::F);
    hand.write("a");
    hand.until("words are found", |h| texts(h).find.now.is_some());
    hand.write(" ");
    assert!(hand.explorer.large.is_some(), "a space is a letter there");
    hand.key(NONE, Key::Escape);
    hand.frame(Vec::new(), NONE);
    hand.key(NONE, Key::Escape);
    assert!(hand.explorer.large.is_none() && hand.wishes.is_empty());
    // The Viewer goes through the texts, when somebody wants it.
    let (ctx, mut browse) = (hand.ctx.clone(), hand.explorer.tabs.remove(&TAB).unwrap());
    hand.explorer.act(&ctx, TAB, &mut browse, Do::View);
    assert_eq!(std::mem::take(&mut hand.explorer.wishes), [Wish::View(["a.md", "b.json"].map(|n| folder.join(n)).to_vec(), 1)]);
}

#[test]
fn a_pdf_is_seen_large_and_beside_the_list() {
    let folder = Scratch::new("explorer reads");
    std::fs::write(folder.join("a book.pdf"), crate::viewer::pdf::tests::sample()).unwrap();
    std::fs::write(folder.join("b locked.pdf"), crate::viewer::pdf::tests::locked("a b")).unwrap();
    std::fs::write(folder.join("c broken.pdf"), "%PDF-1.7 and nothing more").unwrap();
    let mut hand = Hand::new(&folder);
    fn pages(h: &Hand) -> &crate::pages::viewer::sheets::Sheets {
        &h.explorer.large.as_ref().expect("the quick look is open").pages
    }
    hand.click("a book.pdf", NONE);
    hand.write(" ");
    hand.until("the pages are there", |h| pages(h).is_ready() && pages(h).plan().is_some());
    // These keys go through the pages, and the arrows through the list.
    hand.key(NONE, Key::End);
    hand.frame(Vec::new(), NONE);
    assert_eq!((pages(&hand).page(), hand.chosen()), (2, vec!["a book.pdf".to_owned()]));
    hand.key(NONE, Key::PageUp);
    hand.frame(Vec::new(), NONE);
    assert!(pages(&hand).page() < 2);
    hand.key(CTRL, Key::F);
    hand.write("line");
    hand.until("words are found", |h| pages(h).find.now.is_some());
    hand.key(NONE, Key::Escape);
    hand.frame(Vec::new(), NONE);
    assert!(!pages(&hand).find.open, "only the search is closed");
    hand.key(NONE, Key::ArrowDown);
    assert_eq!(hand.chosen(), ["b locked.pdf"]);
    hand.until("it wants a password", |h| pages(h).trouble() == Some(&crate::viewer::Trouble::Locked));
    // Every key is a letter of it, also the space that would close the window.
    hand.explorer.large.as_mut().unwrap().pages.type_password();
    hand.frame(Vec::new(), NONE);
    hand.write("a");
    hand.frame(vec![Event::Key { key: Key::Space, physical_key: None, pressed: true, repeat: false, modifiers: NONE }, Event::Text(" ".into())], NONE);
    hand.write("b");
    hand.key(NONE, Key::Enter);
    hand.until("it is open", |h| pages(h).plan().is_some() && pages(h).is_ready());
    assert!(hand.wishes.is_empty(), "Enter did not open the file itself");
    hand.key(NONE, Key::ArrowDown);
    hand.until("the broken one is told", |h| pages(h).trouble() == Some(&crate::viewer::Trouble::Damaged));
    hand.key(NONE, Key::ArrowUp);
    hand.key(NONE, Key::ArrowUp);
    hand.key(NONE, Key::Enter);
    assert!(matches!(&hand.wishes[..], [Wish::View(files, 0)] if files.len() == 3));

    // The same beside the list.
    let mut browse = hand.explorer.tabs.remove(&TAB).unwrap();
    let begun = Instant::now();
    while !(browse.preview.pages.is_ready() && browse.preview.pages.plan().is_some()) {
        assert!(begun.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(10));
        let input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(320.0, 700.0))), ..Default::default() };
        let explorer = &mut hand.explorer;
        let _ = hand.ctx.run_ui(input, |ui| explorer.preview(ui, ui.max_rect().shrink(14.0), &mut browse));
    }
}

/// A tone of so many seconds.
fn tone(seconds: u32) -> Vec<u8> {
    const RATE: u32 = 8000;
    let sound: Vec<u8> = (0..seconds * RATE).map(|i| (128.0 + (i as f32 * 0.2).sin() * 60.0) as u8).collect();
    let mut all = b"RIFF".to_vec();
    all.extend((36 + sound.len() as u32).to_le_bytes());
    all.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    all.extend(RATE.to_le_bytes());
    all.extend(RATE.to_le_bytes());
    all.extend(b"\x01\0\x08\0data");
    all.extend((sound.len() as u32).to_le_bytes());
    all.extend(sound);
    all
}

#[test]
fn a_song_plays_only_when_asked_and_its_place_is_kept() {
    const SHIFT: Modifiers = Modifiers { alt: false, ctrl: false, shift: true, mac_cmd: false, command: false };
    let (folder, kept) = (Scratch::new("explorer plays"), Scratch::new("explorer keeps"));
    for name in ["a.wav", "b.wav"] {
        std::fs::write(folder.join(name), tone(200)).unwrap();
    }
    let memory = kept.join("music.json");
    let mut hand = Hand::new(&folder);
    hand.explorer.playing.share(playing::Shared { gpu: None, places: [vec![memory.clone()], vec![kept.join("video.json")]] });
    let path = folder.join("a.wav").to_string_lossy().into_owned();
    hand.click("a.wav", NONE);
    hand.write(" ");
    let begun = Instant::now();
    while begun.elapsed() < Duration::from_millis(400) {
        hand.frame(Vec::new(), NONE);
    }
    let playing = &mut hand.explorer.playing;
    assert!(playing.file() == Some(&path) && !playing.plays() && !playing.is_open() && !playing.has_begun(), "it was only looked at");
    assert!(!memory.exists());

    hand.key(NONE, Key::K);
    assert!(hand.explorer.playing.has_begun() && !hand.explorer.playing.has_begun(), "the players are told once");
    hand.until("it plays", |h| h.explorer.playing.is_open() && h.explorer.playing.plays());
    assert_eq!(hand.explorer.playing.length().map(f64::round), Some(200.0));
    assert!(!hand.explorer.playing.plays_film());
    hand.key(SHIFT, Key::ArrowRight);
    let at = hand.explorer.playing.time();
    assert!((60.0..64.0).contains(&at) && hand.chosen() == ["a.wav"], "a jump, and not the next file: {at}");
    hand.key(NONE, Key::K);
    assert!(!hand.explorer.playing.plays() && hand.explorer.playing.is_open());
    hand.key(NONE, Key::K);
    assert!(hand.explorer.playing.plays());

    // The next file is silent, and nothing is left of the one before but its place.
    hand.key(NONE, Key::ArrowRight);
    hand.frame(Vec::new(), NONE);
    assert_eq!(hand.chosen(), ["b.wav"]);
    assert!(!hand.explorer.playing.plays() && !hand.explorer.playing.is_open());
    let left = playing::place_of(&memory, &path).expect("the players know it");
    assert!((60.0..66.0).contains(&left), "{left}");
    hand.key(NONE, Key::ArrowLeft);
    let begun = Instant::now();
    while hand.explorer.playing.left().is_none() {
        assert!(begun.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(10));
        hand.frame(Vec::new(), NONE);
    }
    assert!((hand.explorer.playing.time() - left).abs() < 0.01, "it is shown before it plays");
    hand.key(NONE, Key::K);
    hand.until("it goes on there", |h| h.explorer.playing.is_open());
    assert!((left - 0.1..left + 5.0).contains(&hand.explorer.playing.time()));

    // Closed, there is no sound from nowhere.
    hand.key(NONE, Key::Space);
    hand.frame(Vec::new(), NONE);
    assert!(hand.explorer.large.is_none() && !hand.explorer.playing.plays());
    hand.write(" ");
    hand.key(NONE, Key::K);
    hand.until("it plays again", |h| h.explorer.playing.is_open());
    hand.key(NONE, Key::Enter);
    assert_eq!(std::mem::take(&mut hand.wishes), [Wish::Play(vec![path])]);
    assert!(hand.explorer.large.is_none() && !hand.explorer.playing.plays());
    hand.explorer.leave();
    assert!(hand.explorer.playing.file().is_none());
}

#[test]
fn a_film_shows_its_pictures_and_a_broken_one_says_so() {
    use crate::media::ffmpeg::samples::{Rgba, moving};
    let folder = Scratch::new("explorer films");
    let (w, h) = (160, 90);
    let pictures: Vec<Vec<u8>> = (0..60).map(|n| (0..w * h).flat_map(|i| [(i % w + n) as u8, (i / w) as u8, 90, 255]).collect()).collect();
    let all: Vec<Rgba> = pictures.iter().map(|p| (&p[..], w, h)).collect();
    assert!(moving(&folder.join("a.mkv").to_string_lossy(), c"matroska", c"mjpeg", "yuvj420p", &all));
    std::fs::write(folder.join("b.mp4"), "not a film at all").unwrap();
    // The ending of films too, but this is code.
    std::fs::write(folder.join("c.ts"), "export const a = 1;\n").unwrap();
    let mut hand = Hand::new(&folder);
    let gpu = crate::media::screen::tests::gpu();
    hand.explorer.playing.share(playing::Shared { gpu: Some(gpu), places: Default::default() });
    hand.click("a.mkv", NONE);
    hand.write(" ");
    hand.frame(Vec::new(), NONE);
    // The round button in the middle of the picture.
    hand.press(pos2(550.0, 370.0), PointerButton::Primary, NONE);
    hand.until("the film runs", |h| h.explorer.playing.plays_film() && h.explorer.playing.is_open());
    hand.until("time goes on", |h| h.explorer.playing.runs_at() > 0.3);
    hand.key(NONE, Key::ArrowRight);
    hand.key(NONE, Key::K);
    hand.until("it is told", |h| h.explorer.playing.trouble().is_some());
    assert!(!hand.explorer.playing.plays() && hand.chosen() == ["b.mp4"]);
    hand.key(NONE, Key::ArrowRight);
    hand.until("the code is there", |h| h.explorer.large.as_ref().is_some_and(|l| l.texts.is_ready() && l.texts.trouble().is_none()));
    assert!(hand.explorer.playing.file().is_none());
}

#[test]
fn an_archive_shows_what_is_in_it() {
    use crate::archives::make::{Kind, Making, Order};
    use crate::archives::worker::{Run, Task};
    let folder = Scratch::new("explorer inside");
    let from = folder.join("Trip");
    std::fs::create_dir_all(from.join("Photos")).unwrap();
    for name in ["10.txt", "2.txt", "Photos/sea.jpg"] {
        std::fs::write(from.join(name), name).unwrap();
    }
    let make = |to: &str, making: Making| {
        let order = Order { to: folder.join(to), sources: vec![from.clone()], making, same: crate::archives::Same::Ask, delete_after: false, test: false };
        let run = Run::start(&Task::Make(order), || {});
        let begun = Instant::now();
        while run.look(|l| l.outcome.is_none()) {
            assert!(begun.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(run.look(|l| matches!(l.outcome, Some(Ok(_)))));
    };
    make("a.zip", Making { kind: Kind::Zip, ..Making::default() });
    make("b.7z", Making { password: Some("گذر".into()), hide_names: true, ..Making::default() });
    std::fs::write(folder.join("c.zip"), "nothing of an archive").unwrap();
    std::fs::File::create(folder.join("d.tar.gz")).unwrap().set_len(65 << 20).unwrap();
    std::fs::write(folder.join("e.001"), "a report, and no part of an archive").unwrap();
    let mut hand = Hand::new(&folder);
    hand.click("a.zip", NONE);
    hand.write(" ");
    hand.until("the list is there", |h| h.explorer.inside.names().is_some());
    assert_eq!(hand.explorer.inside.names().unwrap(), ["Photos", "2.txt", "10.txt"], "it begins in the only folder");
    assert_eq!(hand.explorer.inside.facts()[0], ("Files", "3".to_owned()));
    // Into the folder and out of it.
    hand.press(pos2(300.0, 156.0), PointerButton::Primary, NONE);
    hand.frame(Vec::new(), NONE);
    assert_eq!(hand.explorer.inside.names().unwrap(), ["sea.jpg"]);
    hand.press(pos2(108.0, 122.0), PointerButton::Primary, NONE);
    hand.frame(Vec::new(), NONE);
    assert_eq!(hand.explorer.inside.names().unwrap().len(), 3);

    let step = |hand: &mut Hand, name: &str| {
        hand.key(NONE, Key::ArrowDown);
        assert_eq!(hand.chosen(), [name]);
    };
    step(&mut hand, "b.7z");
    hand.until("it has a password", |h| h.explorer.inside.is_locked());
    step(&mut hand, "c.zip");
    hand.until("it is broken", |h| h.explorer.inside.trouble().is_some());
    assert!(hand.explorer.inside.trouble().unwrap().is_some());
    step(&mut hand, "d.tar.gz");
    assert!(hand.explorer.inside.is_long(), "nobody asked to read all of it");
    step(&mut hand, "e.001");
    hand.until("it is none", |h| h.explorer.inside.trouble().is_some());
    assert_eq!(hand.explorer.inside.trouble(), Some(None), "that is not told, as nobody said it was one");
    for _ in 0..4 {
        hand.key(NONE, Key::ArrowUp);
    }
    hand.key(NONE, Key::Enter);
    assert_eq!(hand.wishes, [Wish::Archive(folder.join("a.zip"))]);
    hand.frame(Vec::new(), NONE);
    assert!(!hand.explorer.inside.is_of(&folder.join("a.zip").to_string_lossy()), "nothing is read for nobody");
}

/// `TOOLBOX_ARCHIVE=file cargo test what_the_preview_costs -- --ignored --nocapture`: time and memory for a film in 4K
/// and for an archive.
#[test]
#[ignore]
fn what_the_preview_costs() {
    use crate::media::ffmpeg::samples::{Rgba, moving};
    use crate::media::preview::tests::held;
    let folder = Scratch::new("explorer films");
    {
        let (w, h) = (3840, 2160);
        let pictures: Vec<Vec<u8>> = (0..6).map(|n| (0..w * h).flat_map(|i| [((i % w + n * 90) / 16) as u8, (i / w / 9) as u8, 90, 255]).collect()).collect();
        let all: Vec<Rgba> = (0..60).map(|n| (&pictures[n % 6][..], w, h)).collect();
        let kinds = [(c"hevc_qsv", "p010le"), (c"hevc_mf", "nv12"), (c"libkvazaar", "yuv420p"), (c"h264_mf", "nv12")];
        assert!(kinds.into_iter().any(|(name, format)| moving(&folder.join("a.mkv").to_string_lossy(), c"matroska", name, format, &all)));
    }
    std::fs::write(folder.join("b.txt"), "words").unwrap();
    if let Ok(archive) = std::env::var("TOOLBOX_ARCHIVE") {
        std::fs::copy(&archive, folder.join(format!("c {}", Path::new(&archive).file_name().unwrap().to_string_lossy()))).unwrap();
    }
    let mut hand = Hand::new(&folder);
    hand.explorer.playing.share(playing::Shared { gpu: Some(crate::media::screen::tests::gpu()), places: Default::default() });
    let say = |what: &str| { let [card, own] = held(); println!("{what:<40} graphics {card:>5} MB, all of the process {own:>5} MB"); };
    hand.click("a.mkv", NONE);
    hand.write(" ");
    hand.frame(Vec::new(), NONE);
    std::thread::sleep(Duration::from_secs(1));
    say("the film is chosen");
    for round in 1..=3 {
        let begun = Instant::now();
        hand.key(NONE, Key::K);
        let made = begun.elapsed();
        hand.until("the film runs", |h| h.explorer.playing.runs_at() > 0.0);
        println!("round {round}: the window waited {made:?}, and it ran after {:?}", begun.elapsed());
        let begun = Instant::now();
        while begun.elapsed() < Duration::from_millis(1500) {
            std::thread::sleep(Duration::from_millis(15));
            hand.frame(Vec::new(), NONE);
        }
        say("it plays");
        let begun = Instant::now();
        hand.key(NONE, Key::ArrowDown);
        println!("the next file took {:?}", begun.elapsed());
        std::thread::sleep(Duration::from_millis(1500));
        hand.frame(Vec::new(), NONE);
        say("another file is chosen");
        hand.key(NONE, Key::ArrowUp);
    }
    if std::env::var_os("TOOLBOX_ARCHIVE").is_some() {
        hand.key(NONE, Key::ArrowDown);
        let begun = Instant::now();
        hand.key(NONE, Key::ArrowDown);
        let mut longest = Duration::ZERO;
        while hand.explorer.inside.names().is_none() {
            assert!(begun.elapsed() < Duration::from_secs(60));
            let frame = Instant::now();
            hand.frame(Vec::new(), NONE);
            longest = longest.max(frame.elapsed());
            std::thread::sleep(Duration::from_millis(5));
        }
        println!("the archive took {:?}, the longest picture {longest:?}, {:?}", begun.elapsed(), hand.explorer.inside.facts());
        say("its list is there");
        hand.key(NONE, Key::ArrowUp);
        hand.frame(Vec::new(), NONE);
        say("another file is chosen");
    }
}

#[test]
fn books_and_comics_are_read_and_not_listed() {
    use crate::viewer::{comic::tests as comics, novel::tests as novels};
    let folder = Scratch::new("explorer novels");
    let red = comics::png([40, 60], [255, 0, 0, 255]);
    std::fs::write(folder.join("a.cbz"), comics::zip(&[("1.png", &red), ("2.png", &red)])).unwrap();
    std::fs::write(folder.join("b.fb2.zip"), comics::zip(&[("b.fb2", &novels::fb2(false))])).unwrap();
    std::fs::write(folder.join("c.cbz"), comics::zip(&[("a.txt", b"no picture")])).unwrap();
    let mut hand = Hand::new(&folder);
    hand.click("a.cbz", NONE);
    hand.write(" ");
    hand.until("the pages are there", |h| h.explorer.large.as_ref().is_some_and(|l| l.pages.is_ready() && l.pages.plan().is_some_and(|p| p.pages.len() == 2)));
    assert!(!hand.explorer.inside.is_of(&folder.join("a.cbz").to_string_lossy()));
    hand.key(NONE, Key::ArrowDown);
    hand.until("the book is there", |h| h.explorer.large.as_ref().is_some_and(|l| l.texts.is_ready() && l.texts.page().is_some_and(|p| p.chapters.len() == 4)));
    hand.key(NONE, Key::ArrowDown);
    hand.until("without pictures it is an archive", |h| h.explorer.inside.names().is_some_and(|n| n.len() == 1));
    hand.key(NONE, Key::Escape);
    hand.click("b.fb2.zip", NONE);
    hand.key(NONE, Key::Enter);
    hand.click("a.cbz", NONE);
    hand.key(NONE, Key::Enter);
    let wishes = std::mem::take(&mut hand.wishes);
    let [Wish::View(book, 0), Wish::View(comic, 0)] = &wishes[..] else { panic!("both open in the Viewer: {wishes:?}") };
    assert_eq!((book, comic.len()), (&vec![folder.join("b.fb2.zip")], 2));
}

#[test]
fn pages_mails_and_fonts_are_seen_large() {
    let folder = Scratch::new("explorer mails");
    std::fs::write(folder.join("a.html"), "<title>T</title><h1>Hello</h1><p>There").unwrap();
    std::fs::write(folder.join("b.eml"), crate::viewer::mail::tests::MAIL).unwrap();
    std::fs::write(folder.join("c.ttf"), crate::viewer::font::tests::OWN).unwrap();
    let mut hand = Hand::new(&folder);
    fn office(h: &Hand) -> Option<String> {
        let texts = &h.explorer.large.as_ref().expect("the quick look is open").texts;
        texts.is_ready().then(|| texts.facts().unwrap().office.as_ref().unwrap().format.clone())
    }
    hand.click("a.html", NONE);
    hand.write(" ");
    for kind in ["HTML", "EML", "TrueType"] {
        hand.until(kind, |h| office(h).as_deref() == Some(kind));
        hand.key(NONE, Key::ArrowDown);
    }
}

#[test]
fn office_files_are_seen_large_and_in_the_viewer() {
    use crate::viewer::office::tests as made;
    let folder = Scratch::new("explorer office");
    std::fs::write(folder.join("a.docx"), made::docx()).unwrap();
    std::fs::write(folder.join("b.xlsx"), made::xlsx()).unwrap();
    std::fs::write(folder.join("c.docx"), made::locked()).unwrap();
    let mut hand = Hand::new(&folder);
    fn texts(h: &Hand) -> &crate::pages::viewer::texts::Texts {
        &h.explorer.large.as_ref().expect("the quick look is open").texts
    }
    hand.click("a.docx", NONE);
    hand.write(" ");
    hand.until("the letter is there", |h| texts(h).is_ready() && texts(h).how() == Some(crate::viewer::reader::How::Page));
    hand.key(NONE, Key::ArrowDown);
    hand.until("the table is there", |h| texts(h).is_ready() && texts(h).cell_text((1, 0)) == Some("Lamp"));
    hand.key(NONE, Key::ArrowDown);
    hand.until("the password is told of", |h| texts(h).trouble() == Some(&crate::viewer::Trouble::Locked));
    hand.key(NONE, Key::Escape);
    let (ctx, mut browse) = (hand.ctx.clone(), hand.explorer.tabs.remove(&TAB).unwrap());
    hand.explorer.act(&ctx, TAB, &mut browse, Do::View);
    let all = ["a.docx", "b.xlsx", "c.docx"].map(|n| folder.join(n)).to_vec();
    assert_eq!(std::mem::take(&mut hand.explorer.wishes), [Wish::View(all, 2)]);
    assert!(!crate::win::has_program("no-such-ending") && !crate::win::has_program("") && crate::win::has_program("txt"));
}
