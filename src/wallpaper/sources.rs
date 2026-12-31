//! Where the pictures come from: places that let everyone have them, without an account. What each of them allows is in
//! docs/design/wallpapers.md.

use crate::media::{tags, web};
use eframe::egui::ColorImage;
use reqwest::Url;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;

/// So many at a time are asked for.
const PAGE: usize = 50;
/// No picture that is wanted is larger.
const MOST: usize = 40 << 20;
/// What a wide screen can show without a picture that is blown up.
const WIDE: u32 = 1900;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, Serialize, Deserialize)]
pub enum Source {
    #[default]
    Bing,
    Commons,
    Nasa,
    Museum,
}

/// A name, and what the source calls it.
type Theme = (&'static str, &'static str);

impl Source {
    pub const ALL: [Source; 4] = [Source::Bing, Source::Commons, Source::Nasa, Source::Museum];

    pub fn name(self) -> &'static str {
        match self {
            Source::Bing => "Daily",
            Source::Commons => "Nature and cities",
            Source::Nasa => "Space",
            Source::Museum => "Paintings",
        }
    }

    pub fn note(self) -> &'static str {
        match self {
            Source::Bing => "The pictures of the day from Bing. They may be used as a wallpaper, and for nothing else.",
            Source::Commons => "The best photos of Wikimedia Commons, chosen by its members. Free to use with the name of the photographer.",
            Source::Nasa => "From the archive of NASA. Free to use.",
            Source::Museum => "From the Cleveland Museum of Art. These paintings belong to everyone.",
        }
    }

    pub fn themes(self) -> &'static [Theme] {
        match self {
            Source::Bing => &[],
            Source::Commons => &[
                ("Landscapes", "landscapes"),
                ("Mountains", "mountains"),
                ("Lakes", "lakes"),
                ("Waterfalls", "waterfalls"),
                ("Beaches", "beaches"),
                ("Forests", "forests"),
                ("Sunsets", "sunsets"),
                ("Snow", "snow"),
                ("Cities", "cityscapes"),
                ("Bridges", "bridges"),
                ("Flowers", "flowers"),
                ("Birds", "birds in flight"),
            ],
            Source::Nasa => &[
                ("Nebulas", "nebula"),
                ("Galaxies", "galaxy"),
                ("Earth", "earth from space"),
                ("Planets", "planet"),
                ("The Moon", "moon surface"),
                ("Mars", "mars landscape"),
                ("Northern lights", "aurora"),
                ("Rockets", "rocket launch"),
            ],
            Source::Museum => &[("Landscapes", "landscape"), ("The sea", "sea"), ("Rivers", "river"), ("Flowers", "flowers"), ("Mountains", "mountain")],
        }
    }

    pub fn can_search(self) -> bool {
        self != Source::Bing
    }
}

/// A picture that can become the wallpaper.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Picture {
    pub source: Source,
    pub id: String,
    pub title: String,
    /// Who made it.
    pub by: String,
    pub license: String,
    /// Where more is written about it.
    pub page: String,
    /// For the list, for a large view, and for the desktop.
    pub small: String,
    pub middle: String,
    pub full: String,
    pub size: [u32; 2],
}

/// Some pictures, and how to ask for the next ones.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub pictures: Vec<Picture>,
    pub more: Option<String>,
}

/// What is looked for: one of the themes, or words of the user.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum What {
    Theme(usize),
    Words(String),
}

/// Asks a source. `more` is what it said last time, or empty.
pub fn find(source: Source, what: &What, more: &str) -> Result<Found, String> {
    let theme = |i: usize| source.themes().get(i).map_or("", |t| t.1);
    match source {
        Source::Bing => {
            let mut found = Found::default();
            for from in ["0", "7"] {
                let got = json("https://www.bing.com/HPImageArchive.aspx", &[("format", "js"), ("idx", from), ("n", "8"), ("mkt", "en-US")])?;
                for p in of_bing(&got) {
                    if !found.pictures.iter().any(|k| k.id == p.id) {
                        found.pictures.push(p);
                    }
                }
            }
            Ok(found)
        }
        Source::Commons => {
            let limit = PAGE.to_string();
            let mut ask = vec![("action", "query"), ("format", "json"), ("formatversion", "2"), ("prop", "imageinfo"), ("iiprop", "url|size|mime|extmetadata"), ("iiurlwidth", "500"), ("iiextmetadatafilter", "LicenseShortName|Artist")];
            let group;
            match what {
                What::Theme(i) => {
                    group = format!("Category:Featured pictures of {}", theme(*i));
                    ask.extend([("generator", "categorymembers"), ("gcmtype", "file"), ("gcmlimit", &limit), ("gcmtitle", &group)]);
                    match more.strip_prefix("letter ") {
                        Some(letter) => ask.push(("gcmstartsortkeyprefix", letter)),
                        None if !more.is_empty() => ask.push(("gcmcontinue", more)),
                        None => {}
                    }
                }
                What::Words(words) => {
                    // Only those that were chosen as a featured or a quality picture.
                    group = format!("{words} filew:>{WIDE} haswbstatement:P6731=Q63348049|P6731=Q63348069");
                    ask.extend([("generator", "search"), ("gsrnamespace", "6"), ("gsrlimit", &limit), ("gsrsearch", &group), ("gsroffset", if more.is_empty() { "0" } else { more })]);
                }
            }
            let mut got = json("https://commons.wikimedia.org/w/api.php", &ask)?;
            // Its search is short of breath at times, and says so.
            for wait in [2, 4] {
                if got["error"].is_null() {
                    break;
                }
                std::thread::sleep(Duration::from_secs(wait));
                got = json("https://commons.wikimedia.org/w/api.php", &ask)?;
            }
            if got["error"].is_null() { Ok(of_commons(&got)) } else { Err(BUSY.into()) }
        }
        Source::Nasa => {
            let page = more.parse::<usize>().unwrap_or(1);
            let words = match what {
                What::Theme(i) => theme(*i),
                What::Words(w) => w,
            };
            let got = json("https://images-api.nasa.gov/search", &[("q", words), ("media_type", "image"), ("page_size", "100"), ("page", &page.to_string())])?;
            Ok(of_nasa(&got, page))
        }
        Source::Museum => {
            let skip = more.parse::<usize>().unwrap_or(0);
            let words = match what {
                What::Theme(i) => theme(*i),
                What::Words(w) => w,
            };
            let (skip_text, limit) = (skip.to_string(), (2 * PAGE).to_string());
            let ask = [("q", words), ("cc0", "1"), ("has_image", "1"), ("type", "Painting"), ("limit", &limit), ("skip", &skip_text), ("fields", "id,title,creators,images,url")];
            Ok(of_museum(&json("https://openaccess-api.clevelandart.org/api/artworks/", &ask)?, skip))
        }
    }
}

// --- What they answer ---

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().trim().to_owned()
}

/// Neither upright nor a narrow strip, and large enough.
fn suits([w, h]: [u32; 2], least: u32) -> bool {
    let shape = w as f32 / h.max(1) as f32;
    w >= least && (1.25..=2.45).contains(&shape)
}

fn of_bing(got: &Value) -> Vec<Picture> {
    let list = got["images"].as_array().map(Vec::as_slice).unwrap_or_default();
    let one = |i: &Value| {
        let base = i["urlbase"].as_str().filter(|b| b.starts_with("/th?id="))?;
        // Bing says itself which ones may be a wallpaper.
        if i["wp"].as_bool() == Some(false) {
            return None;
        }
        // "Snow globes in Salzburg, Austria (© Somebody/Getty Images)"
        let line = text(&i["copyright"]);
        let (what, by) = line.rsplit_once(" (©").map_or((&*line, ""), |(a, b)| (a, b.trim_end_matches(')').trim()));
        let at = |end: &str| format!("https://www.bing.com{base}{end}");
        Some(Picture {
            source: Source::Bing,
            id: base.trim_start_matches("/th?id=").split('_').next()?.to_owned(),
            title: what.to_owned(),
            by: by.to_owned(),
            license: "Only as a wallpaper".into(),
            page: Url::parse(&text(&i["copyrightlink"])).ok().filter(|u| u.scheme() == "https").map(Into::into).unwrap_or_default(),
            small: at("_UHD.jpg&w=480&h=270&rs=1&c=4"),
            middle: at("_UHD.jpg&w=1280&h=720&rs=1&c=4"),
            full: at("_UHD.jpg"),
            size: [3840, 2160],
        })
    };
    list.iter().filter_map(one).collect()
}

fn of_commons(got: &Value) -> Found {
    let list = got["query"]["pages"].as_array().map(Vec::as_slice).unwrap_or_default();
    let one = |p: &Value| {
        let i = &p["imageinfo"][0];
        let size = [i["width"].as_u64()? as u32, i["height"].as_u64()? as u32];
        if !suits(size, WIDE) || i["mime"] != "image/jpeg" {
            return None;
        }
        let small = text(&i["thumburl"]).split('?').next()?.to_owned();
        // It wants to be asked only for some widths.
        let wide = |w: u32| if size[0] > w { small.replace("/500px-", &format!("/{w}px-")) } else { text(&i["url"]).split('?').next().unwrap_or_default().to_owned() };
        let title = text(&p["title"]);
        let title = title.strip_prefix("File:").unwrap_or(&title);
        Some(Picture {
            source: Source::Commons,
            id: p["pageid"].as_u64()?.to_string(),
            title: title.rsplit_once('.').map_or(title, |t| t.0).replace('_', " "),
            by: plain(&text(&i["extmetadata"]["Artist"]["value"])),
            license: plain(&text(&i["extmetadata"]["LicenseShortName"]["value"])),
            page: text(&i["descriptionurl"]),
            middle: wide(1280),
            full: wide(3840),
            small,
            size: if size[0] > 3840 { [3840, (size[1] as f32 * 3840.0 / size[0] as f32) as u32] } else { size },
        })
    };
    let next = &got["continue"];
    let more = next["gcmcontinue"].as_str().map(str::to_owned).or(next["gsroffset"].as_u64().map(|n| n.to_string()));
    let mut found: Vec<(u64, Picture)> = list.iter().filter_map(|p| Some((p["index"].as_u64().unwrap_or(0), one(p)?))).collect();
    found.sort_by_key(|f| f.0);
    Found { pictures: found.into_iter().map(|f| f.1).collect(), more }
}

fn of_nasa(got: &Value, page: usize) -> Found {
    let all = &got["collection"];
    let list = all["items"].as_array().map(Vec::as_slice).unwrap_or_default();
    let one = |item: &Value| {
        let data = &item["data"][0];
        // A few belong to somebody else, and say so.
        let about = text(&data["description"]);
        if about.contains('©') || about.to_ascii_lowercase().contains("copyright") {
            return None;
        }
        let mut sizes: Vec<(u32, u32, u64, String)> = Vec::new();
        for l in item["links"].as_array()? {
            let link = text(&l["href"]);
            let end = link.to_ascii_lowercase();
            if (end.ends_with(".jpg") || end.ends_with(".jpeg")) && link.starts_with("https://images-assets.nasa.gov/") {
                sizes.push((l["width"].as_u64().unwrap_or(0) as u32, l["height"].as_u64().unwrap_or(0) as u32, l["size"].as_u64().unwrap_or(0), link));
            }
        }
        sizes.sort();
        let best = sizes.iter().rev().find(|s| s.2 < 25_000_000)?;
        if !suits([best.0, best.1], WIDE) {
            return None;
        }
        let at_least = |w: u32| sizes.iter().find(|s| s.0 >= w).unwrap_or(best).3.clone();
        let id = text(&data["nasa_id"]);
        let who = [&data["photographer"], &data["secondary_creator"]].map(text).into_iter().find(|t| !t.is_empty());
        let center = text(&data["center"]);
        Some(Picture {
            source: Source::Nasa,
            title: text(&data["title"]),
            by: who.unwrap_or_else(|| if center.is_empty() { "NASA".into() } else { format!("NASA/{center}") }),
            license: "NASA".into(),
            page: Url::parse("https://images.nasa.gov/details/").and_then(|u| u.join(&id)).map(Into::into).unwrap_or_default(),
            small: at_least(480),
            middle: at_least(1200),
            full: best.3.clone(),
            size: [best.0, best.1],
            id,
        })
    };
    let total = all["metadata"]["total_hits"].as_u64().unwrap_or(0) as usize;
    let pictures = list.iter().filter_map(one).collect();
    Found { pictures, more: (page * 100 < total.min(10_000) && !list.is_empty()).then(|| (page + 1).to_string()) }
}

fn of_museum(got: &Value, skip: usize) -> Found {
    let list = got["data"].as_array().map(Vec::as_slice).unwrap_or_default();
    let one = |p: &Value| {
        let print = &p["images"]["print"];
        let number = |v: &Value| v.as_str().and_then(|t| t.parse().ok()).or(v.as_u64().map(|n| n as u32)).unwrap_or(0);
        let size = [number(&print["width"]), number(&print["height"])];
        if !suits(size, WIDE) {
            return None;
        }
        let web = text(&p["images"]["web"]["url"]);
        Some(Picture {
            source: Source::Museum,
            id: p["id"].as_u64()?.to_string(),
            title: text(&p["title"]),
            by: text(&p["creators"][0]["description"]),
            license: "CC0".into(),
            page: text(&p["url"]),
            small: web.clone(),
            middle: web,
            full: text(&print["url"]),
            size,
        })
    };
    let total = got["info"]["total"].as_u64().unwrap_or(0) as usize;
    let next = skip + 2 * PAGE;
    Found { pictures: list.iter().filter_map(one).collect(), more: (next < total).then(|| next.to_string()) }
}

/// The words of a piece of a web page.
fn plain(html: &str) -> String {
    let (mut out, mut inside) = (String::new(), false);
    for c in html.chars() {
        match c {
            '<' => (inside, _) = (true, out.push(' ')),
            '>' if inside => inside = false,
            _ if !inside => out.push(c),
            _ => {}
        }
    }
    for (code, c) in [("&nbsp;", " "), ("&quot;", "\""), ("&#39;", "'"), ("&#039;", "'"), ("&lt;", "<"), ("&gt;", ">"), ("&amp;", "&")] {
        out = out.replace(code, c);
    }
    let words = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if words.chars().count() > 90 { words.chars().take(89).collect::<String>().trim_end().to_owned() + "…" } else { words }
}

// --- The way there ---

const BUSY: &str = "This source is busy. Try again in a moment.";

fn json(address: &str, ask: &[(&str, &str)]) -> Result<Value, String> {
    let url = Url::parse_with_params(address, ask).map_err(|e| e.to_string())?;
    serde_json::from_slice(&fetch(url.as_str(), 8 << 20)?).map_err(|_| "This source does not answer as it should.".into())
}

/// Waits for it, so only on a thread of its own.
fn fetch(url: &str, most: usize) -> Result<Vec<u8>, String> {
    let gone = |_| "The pictures cannot be reached. Is there a connection to the internet?".to_owned();
    web::runtime().block_on(async {
        let ask = || web::client().get(url).header(reqwest::header::USER_AGENT, "WindowsToolbox/0.1 (desktop program)").send();
        let mut answer = tokio::time::timeout(Duration::from_secs(25), ask()).await.map_err(|_| BUSY)?.map_err(gone)?;
        if matches!(answer.status().as_u16(), 429 | 503) {
            // It says how long it wants to be left alone.
            let wait = answer.headers().get("retry-after").and_then(|v| v.to_str().ok()?.parse().ok()).unwrap_or(3);
            if wait > 10 {
                return Err(BUSY.into());
            }
            tokio::time::sleep(Duration::from_secs(wait)).await;
            answer = tokio::time::timeout(Duration::from_secs(25), ask()).await.map_err(|_| BUSY)?.map_err(gone)?;
        }
        if !answer.status().is_success() {
            return Err(BUSY.into());
        }
        let mut all = Vec::new();
        while let Some(chunk) = tokio::time::timeout(Duration::from_secs(25), answer.chunk()).await.map_err(|_| BUSY)?.map_err(gone)? {
            all.extend_from_slice(&chunk);
            if all.len() > most {
                return Err("This picture is too large.".into());
            }
        }
        Ok(all)
    })
}

/// A picture to look at.
pub fn look(url: &str, side: u32) -> Option<ColorImage> {
    tags::picture_in(fetch(url, 12 << 20).ok()?, side)
}

/// The file for the desktop. Nothing else than a picture gets that far.
pub fn file(picture: &Picture) -> Result<Vec<u8>, String> {
    let bytes = fetch(&picture.full, MOST)?;
    if !bytes.starts_with(&[0xFF, 0xD8, 0xFF]) || tags::picture_in(bytes.clone(), 64).is_none() {
        return Err("This is not a picture that Windows can show.".into());
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Value {
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn bing_gives_the_pictures_of_the_day() {
        let got = of_bing(&read(r#"{"images":[
            {"urlbase":"/th?id=OHR.SantaStockings_EN-US6378140542","copyright":"Snow globes (large) in Salzburg, Austria (© George Pachantouris/Getty Images)","copyrightlink":"https://www.bing.com/search?q=Christmas","wp":true},
            {"urlbase":"/th?id=OHR.Other_EN-US1","copyright":"Not for this","wp":false},
            {"urlbase":"//elsewhere.example/x","copyright":"Nor this"}]}"#));
        assert_eq!(got.len(), 1);
        assert_eq!((&*got[0].id, &*got[0].title, &*got[0].by), ("OHR.SantaStockings", "Snow globes (large) in Salzburg, Austria", "George Pachantouris/Getty Images"));
        assert_eq!(got[0].full, "https://www.bing.com/th?id=OHR.SantaStockings_EN-US6378140542_UHD.jpg");
    }

    #[test]
    fn commons_gives_wide_photos_with_their_makers() {
        let one = |id: u32, w: u32, h: u32, mime: &str| format!(r#"{{"pageid":{id},"index":{},"title":"File:A_lake {id}.jpg","imageinfo":[{{"width":{w},"height":{h},"mime":"{mime}",
            "url":"https://upload.wikimedia.org/a/A.jpg?utm=1","thumburl":"https://thumb.wikimedia.org/a/A.jpg/500px-A.jpg?utm=1","descriptionurl":"https://commons.wikimedia.org/wiki/File:A.jpg",
            "extmetadata":{{"Artist":{{"value":"<a href=\"x\">Ann &amp; Bob</a>"}},"LicenseShortName":{{"value":"CC BY-SA 4.0"}}}}}}]}}"#, 10 - id);
        let list = [one(1, 7680, 4320, "image/jpeg"), one(2, 2400, 1600, "image/jpeg"), one(3, 2000, 3000, "image/jpeg"), one(4, 9000, 2000, "image/jpeg"), one(5, 4000, 3000, "image/tiff")];
        let got = of_commons(&read(&format!(r#"{{"continue":{{"gcmcontinue":"file|x"}},"query":{{"pages":[{}]}}}}"#, list.join(","))));
        assert_eq!(got.pictures.iter().map(|p| &*p.id).collect::<Vec<_>>(), ["2", "1"], "in the order of the source");
        let large = &got.pictures[1];
        assert_eq!((&*large.title, &*large.by, &*large.license, large.size), ("A lake 1", "Ann & Bob", "CC BY-SA 4.0", [3840, 2160]));
        assert_eq!(large.full, "https://thumb.wikimedia.org/a/A.jpg/3840px-A.jpg");
        assert_eq!(got.pictures[0].full, "https://upload.wikimedia.org/a/A.jpg", "it is not made larger");
        assert_eq!(got.more.as_deref(), Some("file|x"));
    }

    #[test]
    fn nasa_and_the_museum_give_what_is_free() {
        let item = |about: &str, w: u32| format!(r#"{{"data":[{{"title":"A nebula","nasa_id":"PIA1","center":"JPL","description":"{about}"}}],"links":[
            {{"href":"https://images-assets.nasa.gov/image/PIA1/PIA1~orig.jpg","width":{w},"height":{},"size":2000000}},
            {{"href":"https://images-assets.nasa.gov/image/PIA1/PIA1~thumb.jpg","width":640,"height":360,"size":54000}},
            {{"href":"https://images-assets.nasa.gov/image/PIA1/PIA1~orig.tif","width":9000,"height":5000,"size":99000000}}]}}"#, w * 9 / 16);
        let list = [item("Clouds of gas.", 4000), item("Copyright by Somebody", 4000), item("Small", 1000)].join(",");
        let got = of_nasa(&read(&format!(r#"{{"collection":{{"items":[{list}],"metadata":{{"total_hits":250}}}}}}"#)), 1);
        assert_eq!((got.pictures.len(), got.more.as_deref()), (1, Some("2")));
        let p = &got.pictures[0];
        assert!(p.full.ends_with("~orig.jpg") && p.small.ends_with("~thumb.jpg") && p.by == "NASA/JPL" && p.page == "https://images.nasa.gov/details/PIA1");
        let got = of_museum(&read(r#"{"info":{"total":150},"data":[
            {"id":7,"title":"The Lock","url":"https://clevelandart.org/art/7","creators":[{"description":"Camille Pissarro (French)"}],"images":{"web":{"url":"w"},"print":{"url":"p","width":"3400","height":"2400"}}},
            {"id":8,"title":"Upright","creators":[],"images":{"print":{"url":"p","width":"2400","height":"3400"}}}, {"id":9,"title":"None","images":null}]}"#), 0);
        assert_eq!((got.pictures.len(), got.more.as_deref()), (1, Some("100")));
        assert_eq!((&*got.pictures[0].by, got.pictures[0].size), ("Camille Pissarro (French)", [3400, 2400]));
        assert!(of_museum(&Value::Null, 100).more.is_none() && of_nasa(&Value::Null, 1).pictures.is_empty() && of_commons(&Value::Null).more.is_none());
    }

    /// How long somebody waits for the first pictures of a page:
    /// `cargo test --profile quick first_pictures -- --ignored --nocapture`.
    #[test]
    #[ignore = "asks the internet"]
    fn first_pictures() {
        let all: Vec<_> = Source::ALL.into_iter().map(|source| {
            std::thread::spawn(move || {
                let begun = std::time::Instant::now();
                let list = find(source, &What::Theme(0), "").unwrap().pictures;
                let listed = begun.elapsed().as_secs_f32();
                let ones: Vec<_> = list.into_iter().take(8).map(|p| {
                    std::thread::spawn(move || {
                        let bytes = fetch(&p.small, 12 << 20).map(|b| (b.len(), tags::picture_in(b, 480).is_some()));
                        (begun.elapsed().as_secs_f32(), bytes)
                    })
                }).collect();
                (source, listed, ones.into_iter().map(|t| t.join().unwrap()).collect::<Vec<_>>())
            })
        }).collect();
        for t in all {
            let (source, listed, ones) = t.join().unwrap();
            println!("{source:?}: list after {listed:.1} s, then {ones:.1?}");
        }
    }

    /// Asks the real ones, or only the one that `TOOLBOX_SOURCE` names: `cargo test --profile quick asks_the_sources -- --ignored --nocapture`.
    #[test]
    #[ignore = "asks the internet"]
    fn asks_the_sources() {
        for source in Source::ALL {
            if std::env::var("TOOLBOX_SOURCE").is_ok_and(|s| s != format!("{source:?}")) {
                continue;
            }
            let count = source.themes().len().max(1);
            for i in 0..count {
                // As slowly as somebody who looks around.
                std::thread::sleep(Duration::from_millis(700));
                let begun = std::time::Instant::now();
                let got = find(source, &What::Theme(i), "").unwrap();
                println!("{source:?} {}: {} pictures, more {}, {:.1} s", source.themes().get(i).map_or("", |t| t.0), got.pictures.len(), got.more.is_some(), begun.elapsed().as_secs_f32());
                assert!(got.pictures.len() >= 4, "{source:?} {i}");
                if i == 0 {
                    let p = &got.pictures[0];
                    println!("   {p:?}");
                    let size = |url: &str| look(url, 480).map(|i| i.resolution());
                    println!("   {:?} {:?}", size(&p.small), size(&p.middle));
                    assert!(size(&p.small).is_some() && size(&p.middle).is_some());
                }
            }
        }
    }
}
