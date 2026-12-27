//! Pages of the web, to be read: files of HTML, those that a browser saved with all their pictures in one file, and mails
//! that are written so. No script in them runs, and nothing is fetched from the web.
//!
//! The page is put together in steps, so that its beginning is seen before the rest of a long one is read.

use super::office::{About, Parts, Sort};
use super::page::{Block, Page};
use super::web::{Ask, PART, Sheet, Token, Tokens, Weaver, from_address, unescaped, value};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};
use url::Url;

/// A longer text is shown as lines.
pub const MOST: u64 = 64 << 20;
/// So many paragraphs.
const PARTS: usize = 200_000;
/// Enough for the first look: more than what the largest window shows.
const FIRST: usize = 150;
/// It is shown after this time, whatever there is.
const MOMENT: Duration = Duration::from_millis(25);
/// Of all styles together.
const STYLES: usize = 8 << 20;
/// Of the pictures that stand in the text itself.
const PICTURES: usize = 128 << 20;

pub struct Site {
    text: String,
    at: usize,
    weaver: Weaver,
    /// What comes before the text, as the head of a mail.
    front: Vec<Block>,
    links: Vec<String>,
    ways: Known,
    /// Styles that lie beside the file, in the order in which they count.
    pub wanted: Vec<String>,
    pub parts: Parts,
    pub about: About,
    looked: bool,
    done: bool,
}

/// What is known of where things are.
#[derive(Default)]
struct Known {
    /// The address that others count from, when the page says one, and when it was only saved from there.
    base: Option<Url>,
    from: Option<Url>,
    is_mail: bool,
    /// Those that lie in the same file, by all that they are called.
    parts: HashMap<String, String>,
    loose: HashMap<String, Vec<u8>>,
    drawn: usize,
    count: usize,
}

fn is_web(link: &str) -> bool {
    let start = |with: &str| link.get(..with.len()).is_some_and(|s| s.eq_ignore_ascii_case(with));
    start("https://") || start("http://")
}

/// The word before the colon, when it says how to get there.
fn scheme(link: &str) -> Option<&str> {
    let (scheme, _) = link.split_once(':')?;
    (scheme.len() > 1 && scheme.starts_with(|c: char| c.is_ascii_alphabetic()) && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))).then_some(scheme)
}

impl Known {
    fn answer(&mut self, ask: Ask) -> Option<String> {
        match ask {
            Ask::Link(to) => self.link(to.trim()),
            Ask::Picture(from) => self.picture(from.trim()),
        }
    }

    fn link(&self, to: &str) -> Option<String> {
        // Within the page. The keys of places have a sign before them, too.
        if let Some(name) = to.strip_prefix('#') {
            return (!name.is_empty()).then(|| format!("##{}", from_address(name)));
        }
        if to.is_empty() {
            return None;
        }
        if let Some(scheme) = scheme(to) {
            let known = ["https", "http", "mailto"].iter().any(|s| scheme.eq_ignore_ascii_case(s));
            let own = self.from.as_ref().or(self.base.as_ref()).and_then(|f| to.strip_prefix(f.as_str())).and_then(|rest| rest.strip_prefix('#'));
            return known.then(|| own.map_or_else(|| to.to_owned(), |name| format!("##{}", from_address(name))));
        }
        if let Some(base) = self.base.as_ref().or(self.from.as_ref()) {
            return base.join(to).ok().filter(|u| matches!(u.scheme(), "https" | "http")).map(String::from);
        }
        if to.starts_with("//") {
            return Some(format!("https:{to}"));
        }
        (!self.is_mail).then(|| to.to_owned())
    }

    fn picture(&mut self, from: &str) -> Option<String> {
        if from.get(..5).is_some_and(|s| s.eq_ignore_ascii_case("data:")) {
            return self.drawn_in(from);
        }
        if let Some(part) = self.part(from) {
            return Some(part);
        }
        if is_web(from) {
            return Some(from.to_owned());
        }
        if scheme(from).is_some() || from.is_empty() {
            return None;
        }
        if let Some(base) = &self.base {
            return base.join(from).ok().filter(|u| matches!(u.scheme(), "https" | "http")).map(String::from);
        }
        if from.starts_with("//") {
            return Some(format!("https:{from}"));
        }
        (!self.is_mail).then(|| from.to_owned())
    }

    /// One in the same file.
    fn part(&self, from: &str) -> Option<String> {
        if self.parts.is_empty() {
            return None;
        }
        let bare = from.strip_prefix("cid:").or_else(|| from.strip_prefix("CID:"));
        let own = |name: &str| self.parts.get(name).cloned();
        match bare {
            // Browsers call the styles they made themselves by their whole address.
            Some(id) => own(id).or_else(|| own(&from_address(id))).or_else(|| own(from)),
            None => own(from).or_else(|| own(self.base.as_ref()?.join(from).ok()?.as_str())),
        }
    }

    /// One whose bytes stand in the address itself.
    fn drawn_in(&mut self, from: &str) -> Option<String> {
        if self.drawn + from.len() > PICTURES {
            return None;
        }
        let (kind, bytes) = super::web::data(from)?;
        let format = kind.strip_prefix("image/")?.split(';').next()?;
        // Those of one point only keep a place free.
        if bytes.len() < 100 && format != "svg+xml" {
            return None;
        }
        self.drawn += from.len();
        self.count += 1;
        let ending: String = format.chars().take_while(char::is_ascii_alphanumeric).take(8).collect();
        let name = format!("{PART}in {}.{ending}", self.count);
        self.loose.insert(name.clone(), bytes);
        Some(name)
    }
}

/// Where elements of this name begin, wherever they are.
fn elements<'a>(text: &'a str, name: &str) -> Vec<(usize, &'a str)> {
    let mut out: Vec<(usize, &str)> = Vec::new();
    for own in [format!("<{name}"), format!("<{}", name.to_ascii_uppercase())] {
        for n in memchr::memmem::find_iter(text.as_bytes(), own.as_bytes()).take(5000) {
            let after = &text[n + own.len()..];
            if after.starts_with(|c: char| c.is_ascii_whitespace() || c == '>' || c == '/')
                && let Some(Token::Open(_, sides, _)) = Tokens::from(text, n).next()
            {
                out.push((n, sides));
            }
        }
    }
    out.sort_unstable_by_key(|o| o.0);
    out
}

impl Site {
    pub fn new(text: String, parts: Parts, about: About) -> Self {
        let mut weaver = Weaver::of_site(false);
        weaver.maker.most = PARTS;
        let mut out = Self { text, at: 0, weaver, front: Vec::new(), links: Vec::new(), ways: Known::default(), wanted: Vec::new(), parts, about, looked: false, done: false };
        out.ways.is_mail = out.about.sort == Sort::Mail;
        out.look_at_head();
        out
    }

    /// With something above it, whose links have these numbers.
    pub fn below(mut self, front: Vec<Block>, links: Vec<String>) -> Self {
        for link in &links {
            self.weaver.maker.link(link);
        }
        (self.front, self.links) = (front, links);
        self
    }

    /// The name of the page, and where it comes from.
    fn look_at_head(&mut self) {
        let text = self.text.as_str();
        if self.about.title.is_empty()
            && let Some((at, _)) = elements(text, "title").first()
        {
            // That of a drawing in the page is no name of the page.
            let is_drawing = memchr::memmem::find(&text.as_bytes()[..*at], b"<svg").is_some();
            let mut title = String::new();
            for token in Tokens::from(text, *at).skip(1).take(8) {
                match token {
                    Token::Text(some) => title.push_str(&unescaped(some)),
                    _ => break,
                }
            }
            if !is_drawing {
                self.about.title = title.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(300).collect();
            }
        }
        for (_, sides) in elements(text, "meta") {
            if self.about.author.is_empty() && value(sides, "name").is_some_and(|n| n.eq_ignore_ascii_case("author")) {
                self.about.author = value(sides, "content").unwrap_or_default().chars().take(200).collect();
            }
        }
        let base = elements(text, "base").first().and_then(|b| value(b.1, "href"));
        if self.ways.base.is_none() {
            self.ways.base = base.and_then(|b| Url::parse(b.trim()).ok()).filter(|u| matches!(u.scheme(), "https" | "http"));
        }
        // As browsers write it above a page that they saved.
        const FAR: usize = 4096;
        let head = &text.as_bytes()[..text.len().min(FAR)];
        if let Some(at) = memchr::memmem::find(head, b"<!-- saved from url=(") {
            let rest = &text[at..];
            let link = rest.split_once(')').map(|r| r.1.split_ascii_whitespace().next().unwrap_or_default().trim_end_matches("-->"));
            self.ways.from = link.and_then(|l| Url::parse(l).ok()).filter(|u| matches!(u.scheme(), "https" | "http"));
        }
    }

    /// The parts of a page in one file: what they are called, and the address of the page itself.
    pub fn with_parts(&mut self, own: Option<&str>) {
        let Some(mime) = &self.parts.mime else { return };
        if self.ways.base.is_none() {
            self.ways.base = own.and_then(|o| Url::parse(o).ok()).filter(|u| matches!(u.scheme(), "https" | "http"));
        }
        for (n, part) in mime.parts.iter().enumerate() {
            let ending = part.kind.strip_prefix("image/").map_or("", |k| if k.starts_with("svg") { "svg" } else { k });
            let name = format!("{PART}{n}/a.{ending}");
            for key in part.id.iter().chain(&part.place) {
                self.ways.parts.entry(key.clone()).or_insert_with(|| name.clone());
            }
        }
    }

    /// One of the parts, as the text calls it.
    pub fn know(&mut self, called: String, part: String) {
        self.ways.parts.insert(called, part);
    }

    /// Finds the styles. Those that lie beside the file have to be brought by whoever may open it.
    pub fn look_for_sheets(&mut self) {
        if std::mem::replace(&mut self.looked, true) {
            return;
        }
        let text = self.text.as_str();
        let mut all: Vec<(usize, Option<String>, String)> = Vec::new();
        let mut long = 0;
        for (at, sides) in elements(text, "style") {
            let of = value(sides, "media").unwrap_or_default().to_ascii_lowercase();
            if of.contains("print") && !of.contains("screen") {
                continue;
            }
            if let Some(Token::Raw(css)) = Tokens::from(text, at).nth(1)
                && long + css.len() < STYLES
            {
                long += css.len();
                all.push((at, None, css.to_owned()));
            }
        }
        for (at, sides) in elements(text, "link") {
            let is_sheet = value(sides, "rel").is_some_and(|r| r.to_ascii_lowercase().split_ascii_whitespace().any(|r| r == "stylesheet"));
            let of = value(sides, "media").unwrap_or_default().to_ascii_lowercase();
            let Some(from) = value(sides, "href").filter(|_| is_sheet && !of.contains("print")) else { continue };
            if let Some(part) = self.ways.part(&from) {
                let n = part[PART.len()..].split('/').next().and_then(|n| n.parse().ok());
                if let Some((mime, n)) = self.parts.mime.as_ref().zip(n)
                    && mime.long(n) < (STYLES - long.min(STYLES)) as u64
                {
                    let css = mime.text(n);
                    long += css.len();
                    all.push((at, None, css));
                }
            } else if !self.ways.is_mail && self.ways.base.is_none() && scheme(&from).is_none() && !from.starts_with('/') {
                all.push((at, Some(from), String::new()));
            }
        }
        all.sort_by_key(|a| a.0);
        self.wanted = all.iter().filter_map(|a| a.1.clone()).take(40).collect();
        self.weaver.sheets = all.into_iter().map(|(_, _, css)| Rc::new(Sheet::read(&css))).collect();
    }

    /// Those that were beside the file. They count less than what the page says itself.
    pub fn given(&mut self, sheets: &[String]) {
        self.wanted.clear();
        let mut all: Vec<Rc<Sheet>> = sheets.iter().map(|css| Rc::new(Sheet::read(css))).collect();
        all.append(&mut self.weaver.sheets);
        self.weaver.sheets = all;
    }

    /// Goes on with it. The first time only its beginning is given, and then the whole of it.
    pub fn page(&mut self) -> Page {
        self.look_for_sheets();
        let begun = Instant::now();
        let first = self.at == 0;
        let known = &mut self.ways;
        let mut enough = |weaver: &Weaver| {
            let (all, own) = weaver.count();
            // Above the text there may be long menus.
            first && (own > FIRST || all > 8 * FIRST || begun.elapsed() > MOMENT && all > 0)
        };
        self.done = self.weaver.weave_on(&self.text, &mut self.at, &mut |ask| known.answer(ask), &mut enough);
        self.parts.loose.extend(self.weaver.loose.drain().chain(known.loose.drain()));
        if !self.done {
            let mut page = self.weaver.so_far();
            page.more = true;
            return self.whole(page);
        }
        // Some pages hide all they have until a script shows it.
        let [hidden, seen] = self.weaver.letters;
        if hidden > 400 && seen < hidden / 10 && !self.weaver.shows_all {
            let mut again = Weaver::of_site(true);
            again.maker.most = PARTS;
            for link in &self.links {
                again.maker.link(link);
            }
            again.sheets = std::mem::take(&mut self.weaver.sheets);
            (self.weaver, self.at) = (again, 0);
            let known = &mut self.ways;
            self.weaver.weave_on(&self.text, &mut self.at, &mut |ask| known.answer(ask), &mut |_| false);
            self.parts.loose.extend(self.weaver.loose.drain().chain(known.loose.drain()));
        }
        let page = std::mem::take(&mut self.weaver).done(Vec::new(), None).0;
        self.text = String::new();
        self.whole(page)
    }

    fn whole(&self, mut page: Page) -> Page {
        if self.about.sort == Sort::Mail {
            page.start = None;
        }
        let more = self.front.len() as u32;
        if more > 0 {
            for (name, at) in &mut page.places {
                *at += more;
                *name = format!("b{at}");
            }
            // Their names are those of the places that they lead to.
            for link in &mut page.links {
                if let Some(at) = link.strip_prefix("#b").and_then(|n| n.parse::<u32>().ok()) {
                    *link = format!("#b{}", at + more);
                }
            }
            page.blocks.splice(0..0, self.front.iter().cloned());
        }
        page
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewer::page::What;

    pub fn read(text: &str) -> Page {
        let mut site = Site::new(text.to_owned(), Parts::default(), About { sort: Sort::Site, ..Default::default() });
        let mut page = site.page();
        while page.more {
            page = site.page();
        }
        page
    }

    fn texts(page: &Page) -> Vec<&str> {
        page.blocks.iter().filter_map(|b| match &b.what { What::Words(w) | What::Head(_, w) => Some(w.text.as_str()), What::Code { text, .. } => Some(text), _ => None }).collect()
    }

    #[test]
    fn a_page_says_what_it_is_and_where_it_comes_from() {
        let text = "<!DOCTYPE html>\n<!-- saved from url=(0021)https://a.example/b/c -->\n<HTML><HEAD><TITLE>One &amp;\n two</TITLE><meta name=Author content='A. Writer'></HEAD><body><p id='x'>text <a href='d.html'>d</a> <a href='#x'>x</a> <a href='javascript:go()'>go</a> <a href='https://a.example/b/c#x'>also x</a> <a href='mailto:a@b.example'>m</a> <a href='file:///c:/a.exe'>f</a><img src='c_files/p.png' width=50 height=50><img src='//b.example/p.png'></p></body>";
        let site = Site::new(text.into(), Parts::default(), About::default());
        assert_eq!((site.about.title.as_str(), site.about.author.as_str()), ("One & two", "A. Writer"));
        let page = read(text);
        assert_eq!(page.links, ["https://a.example/b/d.html", "#b0", "mailto:a@b.example"]);
        let What::Pictures(all) = &page.blocks[1].what else { panic!("{:?}", page.blocks) };
        assert_eq!(all.iter().map(|p| p.from.as_str()).collect::<Vec<_>>(), ["c_files/p.png", "https://b.example/p.png"]);
    }

    #[test]
    fn what_scripts_and_styles_do_is_thought_of() {
        let page = read("<style>.no{display:none}</style><p class=no>hidden</p><script>document.write('<p>x</p>')</script><noscript><p>without scripts</p></noscript><p>seen</p><button>Push</button><h2><button>Name</button></h2><select><option>1</select><img src='data:image/gif;base64,R0lGODlhAQABAAAAACw=' data-src='real.jpg'><img width=1 height=1 src='https://count.example/me'><svg viewBox='0 0 24 24'><path d='M0 0'/></svg>");
        assert_eq!(texts(&page), ["without scripts", "seen", "Name"]);
        let shown: Vec<&str> = page.blocks.iter().filter_map(|b| if let What::Pictures(p) = &b.what { Some(p[0].from.as_str()) } else { None }).collect();
        assert_eq!(shown, ["real.jpg"]);
        // All of it is hidden until a script shows it.
        let page = read(&format!("<style>body{{display:none}}</style><body><p>{}</p>", "some words ".repeat(60)));
        assert_eq!(page.blocks.len(), 1);
    }

    #[test]
    fn tables_that_only_give_a_place_are_opened() {
        let data = "<table><tr><th>a<th>b<tr><td>1<td>2</table>";
        let page = read(&format!("<table><tr><td>menu<td><h1>Title</h1><p>text</p>{data}</table><table role=presentation><tr><td>x<td>y<tr><td>z<td>w</table>"));
        assert_eq!(texts(&page), ["menu", "Title", "text", "x", "y", "z", "w"]);
        assert_eq!(page.blocks.iter().filter(|b| matches!(&b.what, What::Table(t) if t.rows.len() == 2 && t.head)).count(), 1);
        assert!(matches!(read(data).blocks[0].what, What::Table(_)));
        assert_eq!(texts(&read("<table><tr><td>1<td><pre>let a;</pre></table>")), ["1", "let a;"]);
    }

    #[test]
    fn the_beginning_comes_first_and_the_text_below_the_menus() {
        let menu = "<li><a href='#t'>go</a></li>".repeat(300);
        let text = format!("<nav><ul>{menu}</ul></nav><main><h1 id=t>Title</h1>{}</main>", "<p>Some words that make it long.</p>".repeat(5000));
        let mut site = Site::new(text.clone(), Parts::default(), About { sort: Sort::Site, ..Default::default() });
        let first = site.page();
        assert!(first.more && first.blocks.len() > 300 && first.blocks.len() < 2000, "{}", first.blocks.len());
        assert_eq!((first.start, first.links[0].as_str()), (Some(300), "#b300"));
        let whole = site.page();
        assert_eq!((whole.more, whole.blocks.len(), whole.start), (false, 5301, Some(300)));
        assert_eq!(whole.blocks[..first.blocks.len()], first.blocks[..]);
    }

    #[test]
    fn drawings_in_addresses_are_parts_of_the_file() {
        let mut site = Site::new("<img src=\"data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg'/%3E\">".into(), Parts::default(), About::default());
        let page = site.page();
        let What::Pictures(all) = &page.blocks[0].what else { panic!() };
        assert_eq!(all[0].from, "part:in 1.svg");
        assert_eq!(site.parts.read(&all[0].from).unwrap(), b"<svg xmlns='http://www.w3.org/2000/svg'/>");
    }
}
