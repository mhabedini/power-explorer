//! What YouTube tells of a video or a playlist to a visitor who is not signed in.

use super::{Page, Part, Piece, Place, Titles, ask, headers, lock, named, number, text};
use crate::media::web;
use serde_json::{Value, json};
use std::sync::Mutex;

/// The browser on Apple's glasses. To this one YouTube gives plain addresses of the files.
pub const AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15";
const VERSION: &str = "1.02";
/// Films of a playlist that are taken, a hundred to a page.
const PAGES: usize = 5;

/// The number that YouTube gave this visitor.
static VISITOR: Mutex<String> = Mutex::new(String::new());

fn about(visitor: &str) -> Value {
    json!({ "client": {
        "clientName": "VISIONOS", "clientVersion": VERSION, "deviceMake": "Apple", "deviceModel": "RealityDevice17,1",
        "osName": "visionOS", "osVersion": "26.5.23O471", "userAgent": AGENT, "hl": "en", "timeZone": "UTC",
        "utcOffsetMinutes": 0, "visitorData": visitor,
    }})
}

async fn call(what: &str, body: Value) -> Result<Value, String> {
    let visitor = lock(&VISITOR).clone();
    let request = web::client().post(format!("https://www.youtube.com/youtubei/v1/{what}?prettyPrint=false")).body(body.to_string());
    let request = headers(request, &[
        ("content-type", "application/json"),
        ("user-agent", AGENT),
        ("origin", "https://www.youtube.com"),
        ("x-youtube-client-name", "101"),
        ("x-youtube-client-version", VERSION),
        ("x-goog-visitor-id", &visitor),
    ]);
    let (answer, _) = ask(request, "YouTube").await?;
    serde_json::from_slice(&answer).map_err(|_| "YouTube answered in a way that this program does not understand.".into())
}

pub async fn video(id: &str) -> Result<Page, String> {
    if lock(&VISITOR).is_empty() {
        // The number that YouTube gives to everyone who comes. Without it some videos are refused.
        let answer = call("visitor_id", json!({ "context": about("") })).await.unwrap_or_default();
        *lock(&VISITOR) = text(&answer["responseContext"]["visitorData"]);
    }
    let visitor = lock(&VISITOR).clone();
    let body = json!({ "context": about(&visitor), "videoId": id, "contentCheckOk": true, "racyCheckOk": true });
    let mut page = read(&call("player", body).await?)?;
    page.cut = page.stream.is_some() && (cfg!(test) && std::env::var_os("TOOLBOX_CUT").is_some() || is_cut(&page).await);
    Ok(page)
}

/// To some visitors YouTube gives only the first minute of the files, unless their browser proves
/// itself. They have the stream that Apple's own player shows, which goes on to the end.
async fn is_cut(page: &Page) -> bool {
    let Some(sound) = page.sounds.iter().max_by_key(|s| s.bits) else { return false };
    let half = sound.size / 2;
    let ask = web::client().get(&sound.address).header("user-agent", AGENT).header("range", format!("bytes={half}-{}", half + 99)).send();
    matches!(tokio::time::timeout(std::time::Duration::from_secs(8), ask).await, Ok(Ok(a)) if a.status() == 403)
}

fn refusal(status: &Value) -> Option<String> {
    let (kind, reason) = (text(&status["status"]), text(&status["reason"]));
    let has = |word: &str| reason.to_ascii_lowercase().contains(word);
    Some(match &*kind {
        "OK" | "LIVE_STREAM" => return None,
        _ if has("age") => "YouTube shows this video only to those who are signed in, because of its age limit. It cannot be downloaded here.".into(),
        _ if has("bot") => "YouTube does not answer this internet address without signing in. Try again later, or over another connection.".into(),
        _ if has("private") => "This video is private.".into(),
        _ if has("member") => "This video is only for members of the channel.".into(),
        _ if has("not available") && !has("live") => "YouTube does not give this video here. It is so with videos made for children, and with those that are closed in your country.".into(),
        _ if reason.is_empty() => "YouTube does not give this video.".into(),
        _ => format!("YouTube does not give this video. It says: {reason}"),
    })
}

fn read(answer: &Value) -> Result<Page, String> {
    if let Some(why) = refusal(&answer["playabilityStatus"]) {
        return Err(why);
    }
    let (about, data) = (&answer["videoDetails"], &answer["streamingData"]);
    let stream = Some(text(&data["hlsManifestUrl"])).filter(|l| web_address(l));
    let live = about["isLive"].as_bool().unwrap_or(false).then(|| stream.clone()).flatten();
    let none = Vec::new();
    let list = |of: &Value| of.as_array().cloned().unwrap_or_default();
    let formats = data["adaptiveFormats"].as_array().unwrap_or(&none);
    // Of several languages the first one is what was filmed.
    let other = |f: &Value| f["isDrc"] == json!(true) || f["audioTrack"]["audioIsDefault"] == json!(false);
    let pieces: Vec<(bool, Piece)> = formats.iter().filter(|f| !other(f)).filter_map(piece).collect();
    let of = |film: bool| pieces.iter().filter(|p| p.0 == film).map(|p| p.1.clone()).collect::<Vec<_>>();
    let (films, sounds) = (of(true), of(false));
    if films.is_empty() && live.is_none() {
        return Err("YouTube did not give the files of this video. Try again later.".into());
    }
    let tracks = list(&answer["captions"]["playerCaptionsTracklistRenderer"]["captionTracks"]);
    let titles = tracks.iter().map(|t| Titles {
        code: text(&t["languageCode"]),
        name: words_of(&t["name"]),
        address: text(&t["baseUrl"]),
        heard: t["kind"] == json!("asr"),
    });
    let pictures = list(&about["thumbnail"]["thumbnails"]);
    let small = pictures.iter().find(|p| number(&p["width"]) >= 300).or(pictures.last());
    Ok(Page {
        title: text(&about["title"]),
        author: text(&about["author"]),
        seconds: number(&about["lengthSeconds"]),
        picture: small.map(|p| text(&p["url"])).unwrap_or_default(),
        films,
        sounds,
        titles: titles.filter(|t| web_address(&t.address)).collect(),
        live,
        stream,
        ..Default::default()
    })
}

fn web_address(address: &str) -> bool {
    address.starts_with("https://")
}

/// Text comes whole or in pieces.
fn words_of(of: &Value) -> String {
    let runs = of["runs"].as_array().map(|r| r.iter().map(|r| r["text"].as_str().unwrap_or("")).collect::<String>());
    runs.unwrap_or_else(|| text(&of["simpleText"]))
}

/// One file, and whether it is a film.
fn piece(of: &Value) -> Option<(bool, Piece)> {
    let (address, size, mime) = (text(&of["url"]), number(&of["contentLength"]), text(&of["mimeType"]));
    let (kind, rest) = mime.split_once(';').unwrap_or((&mime, ""));
    let (kind, end) = kind.split_once('/')?;
    if !web_address(&address) || size == 0 || !["mp4", "webm"].contains(&end) {
        return None;
    }
    let label = text(&of["qualityLabel"]);
    let told = label.split('p').next().and_then(|h| h.parse().ok());
    let sides = (number(&of["width"]) as u32).min(number(&of["height"]) as u32);
    let light = text(&of["colorInfo"]["transferCharacteristics"]);
    let piece = Piece {
        tag: number(&of["itag"]).to_string(),
        address,
        end: end.into(),
        codec: rest.split_once("codecs=\"").map_or("", |c| c.1).trim_end_matches('"').into(),
        size,
        height: told.unwrap_or(sides),
        frames: number(&of["fps"]) as u32,
        bits: number(&of["bitrate"]),
        bright: ["2084", "HLG", "ARIB_STD_B67"].iter().any(|b| light.contains(b)),
    };
    Some((kind == "video", piece))
}

/// The films of a playlist.
pub async fn list(id: &str) -> Result<Page, String> {
    let context = json!({ "client": { "clientName": "WEB", "clientVersion": "2.20251222.01.00", "hl": "en" } });
    let mut page = Page::default();
    let mut body = json!({ "context": context, "browseId": format!("VL{id}") });
    for n in 0..PAGES {
        let answer = match call("browse", body).await {
            Ok(answer) => answer,
            Err(_) if n > 0 => break,
            Err(why) => return Err(why),
        };
        if n == 0 {
            page.title = title_of_list(&answer);
        }
        let films = films_in(&answer);
        let before = page.parts.len();
        for film in films {
            if page.parts.iter().all(|p| p.link != film.link) {
                page.parts.push(film);
            }
        }
        let next = more(&answer);
        match next.filter(|_| page.parts.len() > before) {
            Some(next) => body = json!({ "context": context, "continuation": next }),
            None => break,
        }
    }
    if page.parts.is_empty() {
        return Err("There are no videos in this playlist, or it is private.".into());
    }
    page.picture = page.parts[0].picture.clone();
    Ok(page)
}

/// What to say to get the next page.
fn more(answer: &Value) -> Option<String> {
    // One of these may lie in another.
    named(answer, "continuationCommand").into_iter().find_map(|c| Some(text(&c["token"])).filter(|t| !t.is_empty()).or_else(|| more(c)))
}

fn title_of_list(answer: &Value) -> String {
    let about = named(answer, "playlistMetadataRenderer");
    about.first().map(|m| text(&m["title"])).unwrap_or_default()
}

fn films_in(answer: &Value) -> Vec<Part> {
    let part = |id: String, name: String| {
        (id.len() == 11 && !name.is_empty()).then(|| Part {
            link: Place::Video(id.clone()).link(),
            name,
            film: true,
            picture: format!("https://i.ytimg.com/vi/{id}/mqdefault.jpg"),
            ..Default::default()
        })
    };
    let new = named(answer, "lockupViewModel").into_iter().filter(|l| text(&l["contentType"]).ends_with("VIDEO"));
    let new = new.filter_map(|l| part(text(&l["contentId"]), text(&l["metadata"]["lockupMetadataViewModel"]["title"]["content"])));
    let old = named(answer, "playlistVideoRenderer").into_iter().filter_map(|v| part(text(&v["videoId"]), words_of(&v["title"])));
    new.chain(old).collect()
}

/// Subtitles in YouTube's own form as an SRT file.
pub fn srt(of: &Value) -> Option<String> {
    let mut lines: Vec<(u64, u64, String)> = Vec::new();
    for event in of["events"].as_array()? {
        let words: String = event["segs"].as_array().into_iter().flatten().filter_map(|s| s["utf8"].as_str()).collect();
        let words = words.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\r\n");
        let from = number(&event["tStartMs"]);
        if words.is_empty() {
            continue;
        }
        // Those that a machine wrote run into the next.
        if let Some(last) = lines.last_mut() {
            last.1 = last.1.min(from.max(last.0));
        }
        lines.push((from, from + number(&event["dDurationMs"]).max(500), words));
    }
    let time = |ms: u64| format!("{:02}:{:02}:{:02},{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000);
    let text: String = lines.iter().enumerate().map(|(i, l)| [(i + 1).to_string(), format!("{} --> {}", time(l.0), time(l.1)), l.2.clone(), String::new(), String::new()].join("\r\n")).collect();
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer() -> Value {
        let film = |itag: u32, mime: &str, label: &str, w: u32, h: u32| {
            json!({ "itag": itag, "url": format!("https://r1.example/{itag}"), "mimeType": mime, "qualityLabel": label, "width": w,
                "height": h, "fps": 30, "contentLength": "5000", "bitrate": 100 })
        };
        let sound = |itag: u32, more: Value| {
            let mut one = json!({ "itag": itag, "url": format!("https://r1.example/{itag}"), "mimeType": "audio/mp4; codecs=\"mp4a.40.2\"",
                "contentLength": "700", "bitrate": 130 });
            one.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            one
        };
        json!({
            "playabilityStatus": { "status": "OK" },
            "videoDetails": { "title": "Some film", "author": "Someone", "lengthSeconds": "61", "thumbnail": { "thumbnails": [
                { "url": "https://i.example/s.jpg", "width": 120 }, { "url": "https://i.example/m.jpg", "width": 320 }] } },
            "streamingData": { "adaptiveFormats": [
                film(137, "video/mp4; codecs=\"avc1.640028\"", "1080p", 1080, 1920),
                film(136, "video/mp4; codecs=\"avc1.640028\"", "", 720, 1280),
                { "itag": 1, "mimeType": "video/mp4", "contentLength": "5" },
                sound(140, json!({ "isDrc": true, "bitrate": 900 })),
                sound(140, json!({ "audioTrack": { "audioIsDefault": false }, "bitrate": 800 })),
                sound(140, json!({ "audioTrack": { "audioIsDefault": true } })),
            ] },
            "captions": { "playerCaptionsTracklistRenderer": { "captionTracks": [
                { "baseUrl": "https://t.example/?lang=en", "languageCode": "en", "name": { "runs": [{ "text": "English" }] } },
                { "baseUrl": "https://t.example/?lang=fa", "languageCode": "fa", "kind": "asr", "name": { "simpleText": "Persian" } }] } },
        })
    }

    #[test]
    fn a_video_is_read() {
        let page = read(&answer()).unwrap();
        assert_eq!((&*page.title, &*page.author, page.seconds), ("Some film", "Someone", 61));
        assert_eq!(page.picture, "https://i.example/m.jpg");
        assert_eq!(page.films.iter().map(|f| (&*f.tag, f.height)).collect::<Vec<_>>(), [("137", 1080), ("136", 720)]);
        assert_eq!((page.sounds.len(), page.sounds[0].bits, &*page.sounds[0].codec), (1, 130, "mp4a.40.2"));
        assert_eq!(page.titles.iter().map(|t| (&*t.code, &*t.name, t.heard)).collect::<Vec<_>>(), [("en", "English", false), ("fa", "Persian", true)]);
        assert!(page.live.is_none());
    }

    #[test]
    fn a_refusal_says_why() {
        let why = |status: &str, reason: &str| {
            let mut a = answer();
            a["playabilityStatus"] = json!({ "status": status, "reason": reason });
            read(&a).unwrap_err()
        };
        assert!(why("LOGIN_REQUIRED", "Sign in to confirm your age").contains("age limit"));
        assert!(why("LOGIN_REQUIRED", "Sign in to confirm you\u{2019}re not a bot").contains("without signing in"));
        assert!(why("LOGIN_REQUIRED", "This video is private").contains("private"));
        assert!(why("UNPLAYABLE", "Not in your country").ends_with("It says: Not in your country"));
        assert_eq!(why("ERROR", ""), "YouTube does not give this video.");
        let mut empty = answer();
        empty["streamingData"] = json!({});
        assert!(read(&empty).is_err());
        empty["videoDetails"]["isLive"] = json!(true);
        empty["streamingData"] = json!({ "hlsManifestUrl": "https://m.example/a.m3u8" });
        assert_eq!(read(&empty).unwrap().live.unwrap(), "https://m.example/a.m3u8");
    }

    #[test]
    fn a_playlist_is_read() {
        let answer = json!({ "x": [
            { "lockupViewModel": { "contentId": "aaaaaaaaaaa", "contentType": "LOCKUP_CONTENT_TYPE_VIDEO",
                "metadata": { "lockupMetadataViewModel": { "title": { "content": "One" } } } } },
            { "lockupViewModel": { "contentId": "PLx", "contentType": "LOCKUP_CONTENT_TYPE_PLAYLIST" } },
            { "playlistVideoRenderer": { "videoId": "bbbbbbbbbbb", "title": { "runs": [{ "text": "Tw" }, { "text": "o" }] } } },
        ], "m": { "playlistMetadataRenderer": { "title": "Mine" } },
            "c": { "continuationCommand": { "innertubeCommand": { "continuationCommand": { "token": "next" } } } } });
        assert_eq!(more(&answer).as_deref(), Some("next"));
        let films: Vec<_> = films_in(&answer).into_iter().map(|p| (p.link, p.name)).collect();
        assert_eq!(films[0], ("https://www.youtube.com/watch?v=aaaaaaaaaaa".into(), "One".into()));
        assert_eq!((films.len(), &*films[1].1, title_of_list(&answer)), (2, "Two", "Mine".into()));
    }

    #[test]
    fn subtitles_become_an_srt_file() {
        let words = json!({ "events": [
            { "tStartMs": 0, "dDurationMs": 9000 },
            { "tStartMs": 1360, "dDurationMs": 5000, "segs": [{ "utf8": "We are" }, { "utf8": " here\n" }] },
            { "tStartMs": 3000, "dDurationMs": 10, "segs": [{ "utf8": "\n" }] },
            { "tStartMs": 3661000, "segs": [{ "utf8": "Two\nlines" }] },
        ] });
        let text = srt(&words).unwrap();
        assert!(text.starts_with("1\r\n00:00:01,360 --> 00:00:06,360\r\nWe are here\r\n\r\n2\r\n01:01:01,000 --> 01:01:01,500\r\nTwo\r\nlines"), "{text}");
        assert_eq!(crate::media::subs::parse(&text).len(), 2);
        assert!(srt(&json!({ "events": [] })).is_none());
    }
}
