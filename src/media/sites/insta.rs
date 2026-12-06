//! What Instagram shows of a public post to a visitor who is not signed in, and what the browser of
//! the user saw of any other.

use super::{Page, Part, Place, ask, headers, named, number, text};
use crate::media::web;
use serde_json::Value;

/// Instagram gives its pages to browsers only.
pub const AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Safari/537.36";
const CLOSED: &str = "Instagram shows this post only to those who are signed in. Open it in your browser, and press the button of the Power Explorer extension there.";

pub async fn post(code: &str) -> Result<Page, String> {
    // Links to private posts carry a key behind the code.
    if code.len() > 28 {
        return Err(CLOSED.into());
    }
    let request = headers(web::client().get(Place::Post(code.to_owned()).link()), &[
        ("user-agent", AGENT),
        ("accept", "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8"),
        ("accept-language", "en-US,en;q=0.9"),
        ("sec-fetch-mode", "navigate"),
        ("sec-fetch-dest", "document"),
        ("sec-fetch-site", "none"),
        ("upgrade-insecure-requests", "1"),
    ]);
    let (page, from) = ask(request, "Instagram").await?;
    if from.contains("/accounts/login") {
        return Err("Instagram wants visitors from your internet address to sign in for now. Try again later, or press the button of the Power Explorer extension on the post in your browser.".into());
    }
    read(&String::from_utf8_lossy(&page), code)
}

fn read(page: &str, code: &str) -> Result<Page, String> {
    let mut rest = page;
    // The post lies in one of many scripts that hold data.
    while let Some(at) = rest.find("xig_polaris_media") {
        let start = rest[..at].rfind("<script").unwrap_or(0);
        let open = rest[start..].find('>').map_or(at, |n| start + n + 1);
        let end = rest[at..].find("</script>").map_or(rest.len(), |n| at + n);
        if open < end
            && let Ok(data) = serde_json::from_str::<Value>(&rest[open..end])
            && let Some(post) = named(&data, "if_not_gated_logged_out").into_iter().find(|p| p["code"] == code)
        {
            return page_of(post, code);
        }
        rest = &rest[end..];
    }
    Err(CLOSED.into())
}

/// A post as the browser gave it. Only files of Instagram are taken from it.
pub fn given(post: &Value, code: &str) -> Result<Page, String> {
    let page = page_of(post, code)?;
    if page.parts.iter().any(|p| !is_its_own(&p.address) || !p.picture.is_empty() && !is_its_own(&p.picture)) {
        return Err(CLOSED.into());
    }
    Ok(Page { given: true, ..page })
}

fn is_its_own(address: &str) -> bool {
    let host = reqwest::Url::parse(address).ok().filter(|a| a.scheme() == "https").and_then(|a| Some(a.host_str()?.to_owned()));
    host.is_some_and(|h| h.ends_with(".cdninstagram.com") || h.ends_with(".fbcdn.net"))
}

fn page_of(post: &Value, code: &str) -> Result<Page, String> {
    let author = text(&post["user"]["username"]);
    let words = text(&post["caption"]["text"]);
    let first = words.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    // A name that says whose it is and what, and is not too long to read.
    let mut title: String = if first.is_empty() { format!("{author} {code}") } else { format!("{author} - {first}") };
    if title.chars().count() > 80 {
        title = title.chars().take(80).collect();
        title.truncate(title.rfind(' ').filter(|n| *n > 40).unwrap_or(title.len()));
    }
    let several = post["carousel_media"].as_array().filter(|c| !c.is_empty());
    let things: Vec<&Value> = several.map_or_else(|| vec![post], |c| c.iter().collect());
    let link = Place::Post(code.to_owned()).link();
    let parts: Vec<Part> = things
        .iter()
        .enumerate()
        .filter_map(|(i, thing)| {
            let film = best(&thing["video_versions"]);
            let picture = &thing["image_versions2"]["candidates"];
            let address = film.clone().or_else(|| best(picture))?;
            let place = address.split('?').next().unwrap_or("");
            let end = match (&film, place.rsplit('.').next()) {
                (Some(_), _) => "mp4",
                (None, Some(end @ ("png" | "webp" | "heic"))) => end,
                _ => "jpg",
            };
            let number = if things.len() > 1 { format!(" {}", i + 1) } else { String::new() };
            let name = web::clean_name(&title);
            let name = if name.is_empty() { format!("Instagram {code}") } else { name };
            Some(Part { link: super::with(&link, &(i + 1).to_string()), name: format!("{name}{number}.{end}"), address, film: film.is_some(), picture: small(picture) })
        })
        .collect();
    if parts.is_empty() {
        return Err("There is no film or picture in this post.".into());
    }
    let picture = parts[0].picture.clone();
    Ok(Page { title, author, picture, parts, ..Default::default() })
}

/// The address with the most points. Those of films do not tell, and the best comes first.
fn best(of: &Value) -> Option<String> {
    let mut all: Vec<&Value> = of.as_array()?.iter().filter(|v| text(&v["url"]).starts_with("https://")).collect();
    all.sort_by_key(|v| std::cmp::Reverse(number(&v["width"]) * number(&v["height"])));
    all.first().map(|v| text(&v["url"]))
}

fn small(of: &Value) -> String {
    let all = of.as_array().map(Vec::as_slice).unwrap_or_default();
    let fits = all.iter().filter(|p| number(&p["width"]) >= 240).min_by_key(|p| number(&p["width"]));
    fits.or(all.first()).map(|p| text(&p["url"])).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn page(post: Value) -> String {
        let data = json!({ "require": [["x", { "data": { "xig_polaris_media": { "code": "abc", "if_not_gated_logged_out": post } } }]] });
        format!("<html><script>var xig_polaris_media;</script><p>x</p><script type=\"application/json\" data-sjs>{data}</script></html>")
    }

    fn picture(n: &str) -> Value {
        json!({ "candidates": [
            { "url": format!("https://c.example/{n}s.jpg?x=1"), "width": 320, "height": 320 },
            { "url": format!("https://c.example/{n}.jpg?x=1"), "width": 1080, "height": 1080 }] })
    }

    #[test]
    fn a_reel_is_read() {
        let post = json!({ "code": "abc", "user": { "username": "some.one" }, "caption": { "text": "\nA cat: in a hat\nmore" },
            "image_versions2": picture("a"), "video_versions": [{ "type": 101, "url": "https://c.example/best.mp4?x" }, { "type": 102, "url": "https://c.example/b.mp4" }] });
        let page = read(&page(post), "abc").unwrap();
        assert_eq!((&*page.title, &*page.author, &*page.picture), ("some.one - A cat: in a hat", "some.one", "https://c.example/as.jpg?x=1"));
        let part = &page.parts[0];
        assert_eq!((&*part.name, &*part.link, part.film), ("some.one - A cat  in a hat.mp4", "https://www.instagram.com/p/abc/#1", true));
        assert_eq!((page.parts.len(), &*part.address), (1, "https://c.example/best.mp4?x"));
    }

    #[test]
    fn a_post_with_several_things_is_read() {
        let post = json!({ "code": "abc", "user": { "username": "one" }, "caption": null, "image_versions2": picture("x"), "carousel_media": [
            { "image_versions2": picture("a") }, { "image_versions2": picture("b"), "video_versions": [{ "url": "https://c.example/b.mp4" }] }] });
        let page = read(&page(post), "abc").unwrap();
        let all: Vec<_> = page.parts.iter().map(|p| (&*p.name, &*p.address, p.film)).collect();
        assert_eq!(all, [("one abc 1.jpg", "https://c.example/a.jpg?x=1", false), ("one abc 2.mp4", "https://c.example/b.mp4", true)]);
        // To play it, the film is meant.
        assert_eq!(page.part("https://www.instagram.com/p/abc/").unwrap().name, "one abc 2.mp4");
        assert_eq!(page.part("https://www.instagram.com/p/abc/#1").unwrap().name, "one abc 1.jpg");
        assert!(page.part("https://www.instagram.com/p/abc/#3").is_none());
    }

    #[test]
    fn a_post_from_the_browser_is_taken() {
        let post = |host: &str| json!({ "user": { "username": "a.friend" }, "caption": { "text": "Our day 🎉" }, "image_versions2": { "candidates": [] }, "video_versions": [], "carousel_media": [
            { "image_versions2": { "candidates": [{ "url": format!("https://{host}/1.jpg?x=1"), "width": 1080, "height": 1350 }] }, "video_versions": [] },
            { "image_versions2": { "candidates": [] }, "video_versions": [{ "url": format!("https://{host}/2.mp4?x=1"), "width": 720, "height": 1280 }] }] });
        let page = given(&post("scontent-x.cdninstagram.com"), "GIVEN1").unwrap();
        assert!(page.given && page.parts.len() == 2);
        for bad in ["evil.example", "cdninstagram.com.evil.example", "127.0.0.1", "a@evil.example"] {
            assert!(given(&post(bad), "GIVEN1").is_err(), "{bad}");
        }
        // The whole way, as the browser sends it, with the name of its owner in the link.
        let link = "https://www.instagram.com/a.friend/reel/GIVEN1/?igsh=x";
        super::super::take_given(link, Some(&post("evil.example")));
        assert!(super::super::known("https://www.instagram.com/p/GIVEN1/").is_none());
        super::super::take_given(link, Some(&post("scontent-x.fbcdn.net")));
        let kept = super::super::known("https://www.instagram.com/p/GIVEN1/#2").unwrap();
        assert_eq!(kept.name_for("https://www.instagram.com/p/GIVEN1/#2"), "a.friend - Our day 2.mp4");
        super::super::take_given("https://www.youtube.com/watch?v=dQw4w9WgXcQ", Some(&post("scontent-x.fbcdn.net")));
        assert!(super::super::known("https://www.youtube.com/watch?v=dQw4w9WgXcQ").is_none());
    }

    #[test]
    fn a_closed_post_says_so() {
        assert_eq!(read(&page(Value::Null), "abc").unwrap_err(), CLOSED);
        assert_eq!(read("<html>xig_polaris_media", "abc").unwrap_err(), CLOSED);
        assert_eq!(read(&page(json!({ "code": "other" })), "abc").unwrap_err(), CLOSED);
    }
}
