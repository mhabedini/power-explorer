//! The media keys of the keyboard, and what Windows shows of the player: in its quick settings, on
//! the lock screen, and through them in the Island.

use crate::tray::{self, Ask};
use serde::{Deserialize, Serialize};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};
use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Media::{
    MediaPlaybackStatus, MediaPlaybackType, PlaybackPositionChangeRequestedEventArgs, SystemMediaTransportControls as Controls,
    SystemMediaTransportControlsButton as Button, SystemMediaTransportControlsButtonPressedEventArgs, SystemMediaTransportControlsTimelineProperties,
};
use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream, RandomAccessStreamReference};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::WinRT::ISystemMediaTransportControlsInterop;
use windows::core::HSTRING;

/// What someone pressed outside the window.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Press {
    Play,
    Pause,
    Next,
    Back,
    /// To this second.
    To(f64),
}

/// What a player plays.
#[derive(Clone, Debug, PartialEq)]
pub struct Now {
    pub film: bool,
    pub path: String,
    pub title: String,
    pub artist: String,
    pub playing: bool,
    /// Seconds.
    pub at: f64,
    pub length: f64,
}

#[derive(Default)]
pub struct Keys {
    tell: Option<Sender<Option<Now>>>,
    told: Option<(Now, Instant)>,
}

impl Keys {
    /// Tells Windows what plays now, as often as this is called, but only what it does not know.
    pub fn tell(&mut self, now: Option<Now>) {
        let news = match (&now, &self.told) {
            (None, None) => false,
            (Some(new), Some((old, since))) => {
                let place = old.at + if old.playing { since.elapsed().as_secs_f64() } else { 0.0 };
                // Windows counts on by itself. It is told after a jump, and now and then.
                let same = Now { at: old.at, ..new.clone() } == *old;
                !same || (new.at - place).abs() > 1.5 || new.playing && since.elapsed() > Duration::from_secs(20)
            }
            _ => true,
        };
        if !news {
            return;
        }
        let tell = self.tell.get_or_insert_with(|| {
            let (send, orders) = channel();
            std::thread::spawn(move || {
                let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
                // A Windows without media features has no such keys.
                let _ = follow(&orders);
            });
            send
        });
        let _ = tell.send(now.clone());
        self.told = now.map(|n| (n, Instant::now()));
    }
}

fn span(seconds: f64) -> TimeSpan {
    TimeSpan { Duration: (seconds.max(0.0) * 1e7) as i64 }
}

fn follow(orders: &Receiver<Option<Now>>) -> windows::core::Result<()> {
    let window = HWND(tray::handle().unwrap_or_default() as _);
    let controls: Controls = unsafe { windows::core::factory::<Controls, ISystemMediaTransportControlsInterop>()?.GetForWindow(window)? };
    controls.SetIsPlayEnabled(true)?;
    controls.SetIsPauseEnabled(true)?;
    controls.SetIsNextEnabled(true)?;
    controls.SetIsPreviousEnabled(true)?;
    controls.ButtonPressed(&TypedEventHandler::new(|_, args: windows::core::Ref<SystemMediaTransportControlsButtonPressedEventArgs>| {
        let press = match args.ok()?.Button()? {
            Button::Play => Press::Play,
            Button::Pause | Button::Stop => Press::Pause,
            Button::Next => Press::Next,
            Button::Previous => Press::Back,
            _ => return Ok(()),
        };
        tray::ask(Ask::Media(press));
        Ok(())
    }))?;
    controls.PlaybackPositionChangeRequested(&TypedEventHandler::new(|_, args: windows::core::Ref<PlaybackPositionChangeRequestedEventArgs>| {
        tray::ask(Ask::Media(Press::To(args.ok()?.RequestedPlaybackPosition()?.Duration as f64 / 1e7)));
        Ok(())
    }))?;
    let screen = controls.DisplayUpdater()?;
    let mut words: Option<(String, String, String)> = None;
    while let Ok(mut now) = orders.recv() {
        // Only the last of several counts.
        while let Ok(next) = orders.try_recv() {
            now = next;
        }
        let Some(now) = now else {
            words = None;
            controls.SetPlaybackStatus(MediaPlaybackStatus::Closed)?;
            screen.ClearAll()?;
            screen.Update()?;
            controls.SetIsEnabled(false)?;
            continue;
        };
        controls.SetIsEnabled(true)?;
        controls.SetPlaybackStatus(if now.playing { MediaPlaybackStatus::Playing } else { MediaPlaybackStatus::Paused })?;
        let new = (now.path.clone(), now.title.clone(), now.artist.clone());
        if words.as_ref() != Some(&new) {
            let other = words.as_ref().is_none_or(|w| w.0 != now.path);
            if other {
                screen.ClearAll()?;
            }
            let (title, artist) = (HSTRING::from(&now.title), HSTRING::from(&now.artist));
            if now.film {
                screen.SetType(MediaPlaybackType::Video)?;
                screen.VideoProperties()?.SetTitle(&title)?;
                screen.VideoProperties()?.SetSubtitle(&artist)?;
            } else {
                screen.SetType(MediaPlaybackType::Music)?;
                screen.MusicProperties()?.SetTitle(&title)?;
                screen.MusicProperties()?.SetArtist(&artist)?;
            }
            // The words first, as the picture may take a moment.
            screen.Update()?;
            if other && let Some(picture) = super::tags::cover(&now.path).and_then(|p| packed(&p)) {
                screen.SetThumbnail(&picture)?;
                screen.Update()?;
            }
            words = Some(new);
        }
        let line = SystemMediaTransportControlsTimelineProperties::new()?;
        line.SetStartTime(span(0.0))?;
        line.SetMinSeekTime(span(0.0))?;
        line.SetEndTime(span(now.length))?;
        line.SetMaxSeekTime(span(now.length))?;
        line.SetPosition(span(now.at))?;
        controls.UpdateTimelineProperties(&line)?;
    }
    Ok(())
}

/// A picture as a file in memory, which is what Windows takes.
fn packed(image: &eframe::egui::ColorImage) -> Option<RandomAccessStreamReference> {
    let mut file = Vec::new();
    let [w, h] = image.resolution();
    let mut encoder = png::Encoder::new(&mut file, w as u32, h as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_compression(png::Compression::Fast);
    encoder.write_header().ok()?.write_image_data(image.as_raw()).ok()?;
    let stream = InMemoryRandomAccessStream::new().ok()?;
    let writer = DataWriter::CreateDataWriter(&stream).ok()?;
    writer.WriteBytes(&file).ok()?;
    writer.StoreAsync().ok()?.join().ok()?;
    writer.DetachStream().ok()?;
    stream.Seek(0).ok()?;
    RandomAccessStreamReference::CreateFromStream(&stream).ok()
}
