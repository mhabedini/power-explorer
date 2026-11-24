//! Joins the pieces of a stream into one file, beside its playing. The pieces are shared: one that
//! was played is not fetched again, and one fetched here is there for the player.

use super::ffmpeg::{self, AV_NOPTS_VALUE, Input, Writer};
use super::links;
use super::web::{self, Opened, Saved, Store};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// `may` is asked before each packet and can wait, so that the player goes first. False ends it, and
/// the pieces stay for the next time.
pub fn join(saved: &Saved, stop: &Arc<AtomicBool>, may: impl Fn() -> bool) -> Option<()> {
    let store = web::store();
    // Only one at a time writes the file.
    let _turn = store.take_turn(&saved.url)?;
    let Ok(Opened::Stream { list, url, kind }) = store.open(&saved.url, stop) else { return None };
    let mut input = Input::stream(list, &url, kind, saved.piece_folder(), links::pause_flag(&saved.url), stop).ok()?;
    let length = input.duration()?;
    let chosen: Vec<usize> =
        [ffmpeg::AVMEDIA_TYPE_VIDEO, ffmpeg::AVMEDIA_TYPE_AUDIO].into_iter().filter_map(|kind| input.best(kind)).collect();
    input.only(|i| chosen.contains(&i));
    let bases: HashMap<usize, f64> = chosen.iter().map(|&i| (i, ffmpeg::seconds(input.streams()[i].time_base))).collect();
    let start = input.start();
    // Only the names from a site are sure to say what is inside.
    let kind = if saved.notes.is_empty() { c"matroska" } else { kind_of(saved) };
    let mut writer = Writer::new(&saved.part().to_string_lossy(), kind, &input, &chosen, &saved.notes).ok()?;
    let (mut off, mut last, mut told) = (start, None::<f64>, 0.0);
    let mut failures = 0;
    loop {
        if !may() {
            return None;
        }
        let mut packet = match input.read() {
            Ok(p) => p,
            Err(ffmpeg::AVERROR_EOF) => break,
            Err(_) if stop.load(Relaxed) || failures > 50 => return None,
            Err(_) => {
                failures += 1;
                continue;
            }
        };
        let p = packet.get();
        let Some(&base) = bases.get(&(p.stream_index as usize)) else { continue };
        let stamp = if p.dts != AV_NOPTS_VALUE { p.dts } else { p.pts };
        if stamp != AV_NOPTS_VALUE {
            // The times may start anew where an advertisement was put in.
            let time = stamp as f64 * base - off;
            if let Some(before) = last.filter(|b| (time - b).abs() > 10.0) {
                off += time - before;
            } else {
                last = Some(time);
            }
        }
        packet.shift(-(off / base).round() as i64);
        writer.write(packet).ok()?;
        let now = last.unwrap_or(0.0);
        if now - told > 1.0 {
            told = now;
            store.note_share(&saved.url, (now / length).clamp(0.0, 0.99) as f32);
        }
    }
    // Pieces that could not be had leave it too short to be called whole.
    if last.unwrap_or(0.0) < length - (length * 0.02).max(12.0) || !writer.end() {
        return None;
    }
    store.end_stream(saved);
    Some(())
}

fn kind_of(saved: &Saved) -> &'static std::ffi::CStr {
    match saved.file.extension().map(|e| e.to_ascii_lowercase()).and_then(|e| e.into_string().ok()).as_deref() {
        Some("mp4") => c"mp4",
        Some("m4a") => c"ipod",
        Some("webm") => c"webm",
        _ => c"matroska",
    }
}

/// Makes one file of a film and its sound, or of a sound alone, as they are. `may` is asked before
/// each packet. When it says no, the error is empty and the parts stay for the next time.
pub fn pair(store: &Store, saved: &Saved, may: impl Fn() -> bool) -> Result<(), String> {
    let bad = |code: i32| format!("The picture and the sound could not be put together: {}", ffmpeg::meaning(code));
    let stop = Arc::new(AtomicBool::new(false));
    let mut all = saved.parts.iter().map(|p| Input::open(&p.file.to_string_lossy(), &stop));
    let mut input = all.next().ok_or("The files of this download are gone. Start it anew.")?.map_err(bad)?;
    if let Some(sound) = all.next() {
        input.beside(sound.map_err(bad)?);
    }
    let length = input.duration().unwrap_or(0.0);
    let kind = kind_of(saved);
    let chosen: Vec<usize> = (0..input.streams().len()).collect();
    let bases: Vec<f64> = input.streams().iter().map(|s| ffmpeg::seconds(s.time_base)).collect();
    let mut writer = Writer::new(&saved.part().to_string_lossy(), kind, &input, &chosen, &saved.notes).map_err(bad)?;
    let (mut last, mut told) = (0.0, 0.0);
    loop {
        if !may() {
            return Err(String::new());
        }
        let packet = match input.read() {
            Ok(p) => p,
            Err(ffmpeg::AVERROR_EOF) => break,
            Err(code) => return Err(bad(code)),
        };
        let p = packet.get();
        if p.pts != AV_NOPTS_VALUE {
            last = f64::max(last, p.pts as f64 * bases[p.stream_index as usize]);
        }
        writer.write(packet).map_err(|code| format!("The file could not be saved: {}", ffmpeg::meaning(code)))?;
        if last - told > 5.0 {
            told = last;
            store.note_share(&saved.url, (last / length.max(1.0)).clamp(0.0, 0.99) as f32);
        }
    }
    if last < length - (length * 0.02).max(12.0) || !writer.end() {
        return Err("The picture and the sound could not be put together: they are not whole.".into());
    }
    drop(input);
    store.end_stream(saved);
    crate::win::mark_from_web(&saved.file);
    Ok(())
}
