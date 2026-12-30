//! A picture of the film as a file, and the word about it over the film. It is written beside the film, which plays on.

use super::{Player, clock, glyph, write_png};
use crate::fluent::{self, Words};
use crate::media::engine::Engine;
use crate::media::library;
use crate::model::Status;
use crate::tray::{self, Ask};
use crate::ui;
use crate::win;
use eframe::egui::{self, Align, Color32, ColorImage, Layout, Rect, Sense, TextureHandle, TextureOptions, Ui, pos2, vec2};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

/// So long it is shown, and at least so long after the mouse has left it.
const LASTS: Duration = Duration::from_secs(7);
const STAYS: Duration = Duration::from_millis(2500);
const HIGH: f32 = 60.0;

type Written = Result<(PathBuf, ColorImage), String>;

pub(super) struct Stills {
    told: (Sender<Written>, Receiver<Written>),
    shown: Option<Shown>,
    /// For the picture tour, which leaves the user's pictures alone.
    pub(super) folder: Option<PathBuf>,
}

struct Shown {
    file: PathBuf,
    small: TextureHandle,
    since: Instant,
    until: Instant,
    /// Where it was drawn last.
    at: Rect,
}

impl Default for Stills {
    fn default() -> Self {
        Self { told: channel(), shown: None, folder: None }
    }
}

/// A new file for the picture of this moment. A second one of the same moment does not replace the first.
fn new_file(folder: &Path, name: &str) -> io::Result<PathBuf> {
    std::fs::create_dir_all(folder)?;
    let name: String = name.chars().map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { ' ' } else { c }).collect();
    let name: String = name.trim().chars().take(150).collect();
    for n in 1.. {
        let file = folder.join(if n == 1 { format!("{name}.png") } else { format!("{name} ({n}).png") });
        match std::fs::File::create_new(&file) {
            Ok(_) => return Ok(file),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && n < 1000 => {}
            Err(e) => return Err(e),
        }
    }
    unreachable!()
}

fn write(folder: &Path, name: &str, size: [usize; 2], rgba: &[u8]) -> Written {
    let written = new_file(folder, name).and_then(|file| match write_png(&file, size, rgba) {
        Ok(()) => Ok(file),
        Err(e) => {
            let _ = std::fs::remove_file(&file);
            Err(e)
        }
    });
    match written {
        Ok(file) => Ok((file, small(size, rgba))),
        Err(e) => Err(format!("The picture could not be saved: {e}")),
    }
}

/// The picture in a size that is quickly shown.
fn small([wide, high]: [usize; 2], rgba: &[u8]) -> ColorImage {
    let step = (high as f32 / 132.0).max(1.0);
    let size = [((wide as f32 / step) as usize).max(1), ((high as f32 / step) as usize).max(1)];
    let at = |n: usize, most: usize| ((n as f32 + 0.5) * step) as usize % most.max(1);
    let one = |i: usize| {
        let p = (at(i / size[0], high) * wide + at(i % size[0], wide)) * 4;
        rgba.get(p..p + 3).map_or(Color32::BLACK, |c| Color32::from_rgb(c[0], c[1], c[2]))
    };
    ColorImage::new(size, (0..size[0] * size[1]).map(one).collect())
}

impl Player {
    /// Writes the picture that is seen now to the user's pictures.
    pub(super) fn save_still(&mut self, ctx: &egui::Context) {
        let Some((size, rgba)) = self.engine().and_then(Engine::still) else { return };
        let title = self.current().map(library::title).unwrap_or_default();
        let name = format!("{title} {}", clock(self.engine().map_or(0.0, Engine::time)).replace(':', "-"));
        let folder = self.stills.folder.clone().unwrap_or_else(|| win::pictures().unwrap_or_else(std::env::temp_dir).join("Power Explorer"));
        let (tell, ctx) = (self.stills.told.0.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tell.send(write(&folder, &name, size, &rgba));
            ctx.request_repaint();
        });
    }

    /// Says over the film that a picture was saved, and opens it when asked to. In the far upper corner, as the title, the
    /// words of the film, the timeline with its small pictures, and the controls are elsewhere.
    pub(super) fn show_still(&mut self, ui: &mut Ui, screen: Rect) {
        let now = Instant::now();
        for written in self.stills.told.1.try_iter().collect::<Vec<_>>() {
            match written {
                Ok((file, picture)) => {
                    let small = ui.ctx().load_texture("still", picture, TextureOptions::LINEAR);
                    self.stills.shown = Some(Shown { file, small, since: now, until: now + LASTS, at: Rect::NOTHING });
                }
                Err(why) => self.message = Some((Status::Fail, why)),
            }
        }
        let Some(shown) = &mut self.stills.shown else { return };
        // The film below is not meant by a click on it.
        let over = ui.interact(shown.at, ui.scope_id().with("still"), Sense::click()).contains_pointer();
        if over {
            shown.until = shown.until.max(now + STAYS);
            self.stirred = now;
        }
        let left = shown.until.saturating_duration_since(now);
        if left.is_zero() {
            self.stills.shown = None;
            return;
        }
        // Its width is known once it was drawn.
        let width = shown.at.width().max(0.0);
        let strength = if width == 0.0 { 0.0 } else if win::animations() { (shown.since.elapsed().as_secs_f32() / 0.16).min(left.as_secs_f32() / 0.25).min(1.0) } else { 1.0 };
        let fades = Duration::from_millis(250);
        if strength < 1.0 { ui.ctx().request_repaint() } else { ui.ctx().request_repaint_after(left.saturating_sub(fades)) }

        // The folder that it is in, with the one around it, says enough of where.
        let places: Vec<String> = shown.file.parent().into_iter().flat_map(Path::iter).map(|p| p.to_string_lossy().into_owned()).collect();
        let place = places[places.len().saturating_sub(2)..].join("\\");
        let [wide, high] = shown.small.resolution();
        let look = (HIGH - 16.0) * vec2(wide as f32 / high.max(1) as f32, 1.0).min(vec2(2.4, 1.0));
        let area = Rect::from_min_size(pos2(screen.left() + 24.0, screen.top() + 24.0), vec2(screen.width() - 48.0, HIGH));
        let area = if width == 0.0 { area } else { ui::part(area, area.width() - width, width) };
        let near = if crate::i18n::rtl() { Layout::right_to_left(Align::Center) } else { Layout::left_to_right(Align::Center) };
        let (mut open, mut close) = (false, false);
        let mut card = ui.new_child(egui::UiBuilder::new().max_rect(area).layout(near));
        card.set_opacity(strength);
        let frame = egui::Frame::new()
            .fill(Color32::from_rgba_unmultiplied(0x1C, 0x1C, 0x1C, 242))
            .stroke(egui::Stroke::new(1.0, Color32::from_white_alpha(30)))
            .corner_radius(8)
            .inner_margin(egui::Margin::same(8));
        let drawn = frame.show(&mut card, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                let (at, _) = ui.allocate_exact_size(look, Sense::hover());
                let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                ui.painter().add(egui::epaint::RectShape::filled(at, 4.0, Color32::WHITE).with_texture(shown.small.id(), whole));
                let room = (screen.width() - 48.0 - look.x - 210.0).clamp(60.0, 320.0);
                let first = fluent::fitted(ui, &Words::ours("Picture saved"), 14.0, true, Color32::WHITE, room);
                let second = fluent::fitted(ui, &Words::Name(place), 12.0, false, Color32::from_gray(200), room);
                let (one, two) = (first.0.size(), second.0.size());
                let (texts, response) = ui.allocate_exact_size(vec2(one.x.max(two.x), HIGH - 16.0), Sense::hover());
                response.on_hover_text(shown.file.to_string_lossy());
                let top = texts.center().y - (one.y + two.y + 2.0) / 2.0;
                ui::draw_as_is(ui, Rect::from_min_size(pos2(ui::part(texts, 0.0, one.x).left(), top), one), first);
                ui::draw_as_is(ui, Rect::from_min_size(pos2(ui::part(texts, 0.0, two.x).left(), top + one.y + 2.0), two), second);
                open = ui::secondary(ui, "Open").clicked();
                ui.spacing_mut().item_spacing.x = 4.0;
                close = ui::quiet(ui, Some(glyph::CLOSE), "", "Close").clicked();
            });
        });
        shown.at = drawn.response.rect;
        if open {
            tray::ask(Ask::View(vec![shown.file.clone()]));
            self.full = false;
        }
        if open || close {
            self.stills.shown = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_picture_gets_a_file_of_its_own() {
        let folder = crate::scratch::Scratch::new("stills");
        let (size, rgba) = ([400, 300], [200u8, 20, 40, 255].repeat(400 * 300));
        let name = |w: Written| w.map(|(file, _)| file.file_name().unwrap().to_string_lossy().into_owned());
        assert_eq!(name(write(&folder, "A film: part 1? 1-02", size, &rgba)).unwrap(), "A film  part 1  1-02.png");
        assert_eq!(name(write(&folder, "A film: part 1? 1-02", size, &rgba)).unwrap(), "A film  part 1  1-02 (2).png");
        let (file, small) = write(&folder, "Other", size, &rgba).unwrap();
        assert!(std::fs::read(file).unwrap().starts_with(b"\x89PNG"));
        assert_eq!((small.resolution(), small.pixels()[77]), ([176, 132], Color32::from_rgb(200, 20, 40)));
        // Pictures that are smaller than the small one, and none at all.
        assert_eq!(super::small([3, 2], &rgba).resolution(), [3, 2]);
        assert_eq!(super::small([0, 0], &[]).resolution(), [1, 1]);
        // One that cannot be written leaves nothing behind.
        assert!(write(&folder.join("Other.png"), "x", size, &rgba).is_err());
    }
}
