//! Reads a PDF: its pages as pictures, the letters on them, its chapters and where its links lead. It is done in the
//! process that `worker` starts, and nothing in a file is ever carried out: a link is only told of.

mod leads;
pub mod letters;

use super::worker::Page;
use super::{Result, Trouble};
use hayro::hayro_interpret::font::{FontData, FontQuery, FallbackFontQuery, StandardFont};
use hayro::hayro_interpret::hayro_cmap::CidFamily;
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::object::{Dict, ObjectIdentifier};
use hayro::hayro_syntax::{DecryptionError, LoadPdfError, Pdf};
use hayro::kurbo::Affine;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::vello_cpu::{self, Pixmap, RasterizerSettings, RenderContext, TargetInit};
use hayro::{RenderCache, RenderSettings};
use letters::Letters;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

/// More pages than this are not shown.
pub const MOST_PAGES: usize = 50_000;

/// What is known of a PDF before any page is drawn.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    pub title: String,
    pub author: String,
    /// Width and height of each page as it is read, 72 to an inch.
    pub pages: Vec<[f32; 2]>,
    pub chapters: Vec<Chapter>,
    /// It is a comic, of this kind: its pages are pictures without letters.
    #[serde(default)]
    pub comic: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Chapter {
    pub name: String,
    /// 0 for one that is in no other.
    pub deep: u8,
    pub to: Option<Lead>,
}

/// Where something leads.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Lead {
    /// A page, and how far down on it, 0 to 1.
    Page(u32, f32),
    Web(String),
    /// Another file or a program. It is never opened.
    Outside,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Link {
    /// Left, top, right and bottom, as shares of the page.
    pub at: [f32; 4],
    pub to: Lead,
}

pub fn open(bytes: &Arc<Vec<u8>>, password: &str) -> Result<Pdf> {
    let pdf = Pdf::new_with_password(bytes.clone(), password).map_err(|why| match why {
        LoadPdfError::Decryption(DecryptionError::PasswordProtected) => Trouble::Locked,
        LoadPdfError::Decryption(_) => Trouble::Lock,
        LoadPdfError::Invalid => Trouble::Damaged,
    })?;
    if pdf.pages().is_empty() { Err(Trouble::Damaged) } else { Ok(pdf) }
}

/// An open PDF, with what was needed for its pages so far.
pub struct Reader<'a> {
    pdf: &'a Pdf,
    cache: RenderCache<'a>,
    settings: InterpreterSettings,
    /// Pages since the cache is there. It only ever grows.
    used: usize,
    places: HashMap<ObjectIdentifier, u32>,
    named: OnceLock<HashMap<Vec<u8>, Lead>>,
}

impl<'a> Reader<'a> {
    pub fn new(pdf: &'a Pdf) -> Self {
        let places = pdf.pages().iter().take(MOST_PAGES).enumerate().filter_map(|(n, p)| Some((p.raw().obj_id()?, n as u32))).collect();
        let settings = InterpreterSettings { font_resolver: Arc::new(font), ..Default::default() };
        Self { pdf, cache: RenderCache::new(), settings, used: 0, places, named: OnceLock::new() }
    }

    pub fn plan(&self) -> Plan {
        let about = self.pdf.metadata();
        let text = |t: &Option<Box<[u8]>>| t.as_deref().map(leads::text).unwrap_or_default();
        Plan {
            title: text(&about.title),
            author: text(&about.author),
            pages: self.pdf.pages().iter().take(MOST_PAGES).map(size).collect(),
            chapters: self.chapters(),
            comic: None,
        }
    }

    fn catalog(&self) -> Option<Dict<'a>> {
        self.pdf.xref().get(self.pdf.xref().root_id())
    }

    fn page(&self, n: u32) -> Result<&'a hayro::hayro_syntax::page::Page<'a>> {
        self.pdf.pages().get(n as usize).ok_or(Trouble::Damaged)
    }

    fn use_cache(&mut self) {
        const MANY: usize = 60;
        self.used += 1;
        if self.used > MANY {
            self.forget();
        }
    }

    /// After something went wrong, what was kept is not trusted either.
    pub fn forget(&mut self) {
        (self.cache, self.used) = (RenderCache::new(), 0);
    }

    /// A part of a page, which as a whole would have `whole` points. `part` is its left, top, width and height.
    pub fn draw(&mut self, page: u32, whole: [u32; 2], part: [u32; 4]) -> Result<Vec<u8>> {
        const MOST: u32 = 16_384;
        let page = self.page(page)?;
        let [x, y, w, h] = part;
        if w == 0 || h == 0 || w.max(h) > MOST {
            return Err(Trouble::TooLarge);
        }
        self.use_cache();
        let [wide, high] = size(page).map(f64::from);
        let scale = Affine::scale_non_uniform(f64::from(whole[0]) / wide, f64::from(whole[1]) / high);
        let place = Affine::translate((-f64::from(x), -f64::from(y))) * scale * upright(page);
        let mut context = RenderContext::new_with(w as u16, h as u16, vello_cpu::RenderSettings { num_threads: 0, ..Default::default() });
        hayro::render_into(page, &self.cache, &self.settings, &RenderSettings::default(), &mut context, place);
        context.flush();
        let mut points = Pixmap::new(w as u16, h as u16);
        let settings = RasterizerSettings { target_init: TargetInit::Clear(WHITE), ..Default::default() };
        context.render_with(&mut points, &mut vello_cpu::Resources::default(), settings);
        Ok(points.data_as_u8_slice().to_vec())
    }

    /// The letters of a page, and its links.
    pub fn read(&mut self, page: u32) -> Result<Page> {
        self.use_cache();
        let n = page;
        let page = self.page(n)?;
        Ok(Page { letters: self.letters(page), links: self.links(page, n) })
    }

    fn letters(&self, page: &'a hayro::hayro_syntax::page::Page<'a>) -> Letters {
        letters::read(page, size(page), upright(page), &self.settings)
    }
}

/// Width and height as it is read. What makes no sense becomes a common sheet.
fn size(page: &hayro::hayro_syntax::page::Page) -> [f32; 2] {
    let (w, h) = page.render_dimensions();
    if [w, h].iter().all(|n| n.is_finite() && (1.0..=200_000.0).contains(n)) { [w, h] } else { [595.0, 842.0] }
}

/// From the places in the file to those on the page as it is read, from its upper left corner.
fn upright(page: &hayro::hayro_syntax::page::Page) -> Affine {
    use hayro::hayro_interpret::util::TransformExt;
    page.initial_transform(true).to_kurbo()
}

/// The size in points of a page whose longest side has `most` of them.
pub fn points([w, h]: [f32; 2], most: f32) -> [u32; 2] {
    let scale = most / w.max(h);
    [w, h].map(|n| ((n * scale).round() as u32).max(1))
}

/// One page as a picture, for the small ones in lists and for archives.
pub fn picture(bytes: &Arc<Vec<u8>>, page: Option<u32>, most: u32) -> Result<(Vec<u8>, [u32; 2], [u32; 2], u32, u32)> {
    // As a picture it has no size of its own. This is that of a good screen.
    const SHARP: f32 = 200.0 / 72.0;
    const LARGEST: f32 = 6000.0;
    let pdf = open(bytes, "")?;
    let pages = pdf.pages().len().min(MOST_PAGES) as u32;
    let page = page.unwrap_or(0).min(pages - 1);
    let mut reader = Reader::new(&pdf);
    let own = size(reader.page(page)?);
    let full = points(own, (own[0].max(own[1]) * SHARP).min(LARGEST));
    let long = full[0].max(full[1]);
    let size = if most == 0 || most >= long { full } else { points(own, most as f32) };
    Ok((reader.draw(page, size, [0, 0, size[0], size[1]])?, size, full, page, pages))
}

// --- Letters that are not in the file ---

type Font = Option<(FontData, u32)>;

fn font(asked: &FontQuery) -> Font {
    match asked {
        FontQuery::Standard(one) => Some(one.get_font_data()),
        FontQuery::Fallback(one) => installed(one).or_else(|| Some(like(one).get_font_data())),
    }
}

fn like(asked: &FallbackFontQuery) -> StandardFont {
    asked.pick_standard_font()
}

/// The one of that name in Windows, or one with the signs of the language.
fn installed(asked: &FallbackFontQuery) -> Font {
    use resvg::usvg::fontdb::{Database, Family, Query, Source, Stretch, Style, Weight};
    static ALL: OnceLock<Database> = OnceLock::new();
    let all = ALL.get_or_init(|| {
        let mut all = Database::new();
        all.load_system_fonts();
        all
    });
    let signs: &[&str] = match asked.character_collection.as_ref().map(|c| &c.family) {
        Some(CidFamily::AdobeJapan1) => &["Yu Gothic", "MS Gothic"],
        Some(CidFamily::AdobeGB1) => &["Microsoft YaHei", "SimSun"],
        Some(CidFamily::AdobeCNS1) => &["Microsoft JhengHei", "MingLiU"],
        Some(CidFamily::AdobeKorea1) => &["Malgun Gothic", "Batang"],
        _ => &[],
    };
    let own = |name: &str| name.split([',', '-']).next().unwrap_or_default().trim().to_owned();
    let given = [&asked.font_family, &asked.font_name, &asked.post_script_name].into_iter().flatten();
    // "TimesNewRomanPS" is one name, and "Times New Roman" the same with its spaces.
    let names: Vec<String> = given.flat_map(|n| [own(n), spaced(&own(n))]).filter(|n| !n.is_empty()).chain(signs.iter().map(|s| (*s).to_owned())).collect();
    let families: Vec<Family> = names.iter().map(|n| Family::Name(n)).collect();
    let weight = if asked.is_bold { 700 } else { asked.font_weight.clamp(100, 900) as u16 };
    let style = if asked.is_italic { Style::Italic } else { Style::Normal };
    let face = all.face(all.query(&Query { families: &families, weight: Weight(weight), stretch: Stretch::Normal, style })?)?;
    let file = match &face.source {
        Source::File(path) | Source::SharedFile(path, _) => path,
        Source::Binary(_) => return None,
    };
    let bytes = std::fs::read(file).ok()?;
    Some((Arc::new(bytes), face.index))
}

/// "SegoeUI" as "Segoe UI".
fn spaced(name: &str) -> String {
    let mut out = String::new();
    let mut before = ' ';
    for c in name.trim_end_matches("MT").trim_end_matches("PS").chars() {
        if c.is_uppercase() && before.is_lowercase() {
            out.push(' ');
        }
        out.push(c);
        before = c;
    }
    out
}

#[cfg(test)]
pub mod tests;
