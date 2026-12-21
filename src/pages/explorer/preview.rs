//! What is in the chosen file, beside the list: its picture, text, film or the list of an archive, and what
//! Windows knows of it.

use super::Explorer;
use super::browse::Browse;
use super::playing::may_be_code;
use crate::explorer::list::{Entry, kind};
use crate::files::size_text;
use crate::fluent::{self, Words, line, within};
use crate::i18n::{self, own_way, tr};
use crate::media::library::is_media;
use crate::pages::archives::{is_archive, look::Look};
use crate::pages::viewer::{self, sheets::Sheets, stage::Stage, texts::Texts};
use std::time::Duration;
use crate::{ui, win};
use eframe::egui::{self, Color32, Rect, ScrollArea, Ui, Vec2, pos2, vec2};

#[derive(Default)]
pub struct Preview {
    picture: Stage,
    pub(super) pages: Sheets,
    pub(super) texts: Texts,
}

/// Where something is shown.
#[derive(Clone, Copy, PartialEq)]
enum At {
    /// In the pane beside the list. With `true` the quick look stands over it.
    Side(bool),
    Large,
}

impl Explorer {
    pub(super) fn preview(&mut self, ui: &mut Ui, rect: Rect, browse: &mut Browse) {
        let p = ui::c();
        let picked = browse.picked();
        let entry = match &picked[..] {
            [] => {
                ui::glyph(ui, rect.center() - vec2(0.0, 26.0), '\u{E8A0}', 36.0, ui::mix(p.card, p.ink, 0.36));
                return ui::centered(ui, rect.center() + vec2(0.0, 14.0), "Choose a file to see it here", 13.0, false, p.muted);
            }
            [one] => one.clone(),
            many => {
                let size: u64 = many.iter().map(|e| e.size).sum();
                ui::glyph(ui, rect.center() - vec2(0.0, 26.0), '\u{E8C8}', 36.0, ui::mix(p.card, p.ink, 0.36));
                ui::centered(ui, rect.center() + vec2(0.0, 14.0), &format!("{} chosen", many.len()), 15.0, true, p.ink);
                if size > 0 {
                    ui::centered(ui, rect.center() + vec2(0.0, 36.0), &size_text(size), 13.0, false, p.muted);
                }
                return;
            }
        };
        let facts = 172.0f32.min(rect.height() * 0.5);
        let stage = rect.with_max_y(rect.bottom() - facts - 10.0);
        // What is only passed by is not read.
        const PASSED: Duration = Duration::from_millis(150);
        let at = At::Side(self.large.is_some());
        if self.stage(ui, stage, &entry, &mut browse.preview, PASSED, at) {
            self.wishes.extend(picture_wish(browse, &entry));
        }
        let below = rect.with_min_y(rect.bottom() - facts);
        within(ui, below, ui::column(), |ui| {
            ui.set_clip_rect(below.intersect(ui.clip_rect()));
            ScrollArea::vertical().id_salt("facts").auto_shrink(false).show(ui, |ui| self.facts_of(ui, &entry, browse));
        });
    }

    /// The keys while the quick look is open.
    pub(super) fn large_keys(&mut self, ctx: &egui::Context, tab: u64, browse: &mut Browse) {
        use egui::{Key, Modifiers};
        // While something is typed there, all keys are letters.
        if self.large.as_mut().is_some_and(|l| l.pages.is_typing(ctx) || l.pages.keys(ctx, false) || l.texts.is_typing(ctx) || l.texts.keys(ctx, false)) {
            return;
        }
        if self.playing.keys(ctx) {
            return;
        }
        let any = |keys: &[Key]| ctx.input_mut(|i| keys.iter().any(|k| i.consume_key(Modifiers::NONE, *k)));
        let (back, on) = if i18n::farsi() { (Key::ArrowRight, Key::ArrowLeft) } else { (Key::ArrowLeft, Key::ArrowRight) };
        if any(&[Key::Space, Key::Escape]) {
            self.large = None;
            self.playing.pause();
        } else if any(&[on, Key::ArrowDown, Key::PageDown]) {
            browse.step_one(true);
        } else if any(&[back, Key::ArrowUp, Key::PageUp]) {
            browse.step_one(false);
        } else if any(&[Key::Enter]) {
            self.large = None;
            self.playing.pause();
            self.act(ctx, tab, browse, super::Do::Open);
        }
    }

    /// What is chosen, large over the window, until Space is pressed again.
    pub(super) fn show_large(&mut self, ctx: &egui::Context, tab: u64, browse: &mut Browse) {
        let Some(mut large) = self.large.take() else { return };
        let picked = browse.picked();
        let [entry] = &picked[..] else { return };
        let p = ui::c();
        const TOP: f32 = 50.0;
        let size = (ctx.content_rect().size() * vec2(0.86, 0.88)).round();
        let frame = egui::Frame::new().fill(p.card).stroke(egui::Stroke::new(1.0, fluent::edge(0.5))).corner_radius(fluent::ROUND);
        let (mut close, mut open) = (false, false);
        let shown = egui::Modal::new(egui::Id::unique("quick look")).frame(frame).backdrop_color(Color32::from_black_alpha(120)).show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
            let top = rect.with_max_y(rect.top() + TOP);
            let mut used = 0.0;
            within(ui, top.shrink2(vec2(8.0, 0.0)), ui::from_far(), |ui| {
                close = fluent::icon_button(ui, '\u{E711}', "Close (Space)", false).clicked();
                open = ui::quiet(ui, Some('\u{E8A7}'), "Open", "Open it (Enter)").clicked();
                used = ui.min_rect().width();
            });
            let words = ui::part(top, 18.0, top.width() - used - 40.0);
            line(ui, words.with_min_y(top.top() + 7.0), &Words::Name(own_way(&entry.name)), 14.5, true, p.ink);
            let mut about = vec![kind(entry)];
            if !entry.dir {
                about.push(tr(&size_text(entry.size)));
            }
            if let Some(head) = large.picture.head() {
                about.push(i18n::numerals(&format!("{} × {}", head.full[0], head.full[1])));
            }
            if let Some(plan) = large.pages.plan() {
                about.push(tr(&format!("Page {} of {}", large.pages.page() + 1, plan.pages.len())));
            }
            if large.texts.facts().is_some() {
                about.extend(large.texts.known_of().into_iter().filter(|f| matches!(f.0, "Lines" | "Rows" | "Slides")).map(|(name, n)| format!("{}: {n}", tr(name))));
            }
            let more = self.facts_here(entry);
            about.extend(more.into_iter().filter_map(|(name, fact)| match name {
                "Points" | "Length" => Some(fact),
                "Files" => Some(format!("{}: {fact}", tr(name))),
                _ => None,
            }));
            // Each stays together, whatever the direction of the others.
            let about: Vec<String> = about.iter().map(|a| own_way(a)).collect();
            line(ui, words.with_min_y(top.top() + 28.0), &Words::Name(about.join("  ·  ")), 12.0, false, p.muted);
            let stage = rect.with_min_y(top.bottom()).shrink(10.0);
            open |= self.stage(ui, stage, entry, &mut large, Duration::ZERO, At::Large);
        });
        if open {
            self.playing.close();
            return self.act(ctx, tab, browse, super::Do::Open);
        }
        if close || shown.should_close() {
            self.playing.pause();
        } else if self.wishes.is_empty() {
            // It stays, unless something in it has led to another app.
            self.large = Some(large);
        }
    }

    /// True when a picture was clicked twice.
    fn stage(&mut self, ui: &mut Ui, rect: Rect, entry: &Entry, preview: &mut Preview, wait: Duration, at: At) -> bool {
        let is_here = !entry.dir && !entry.far && entry.id.is_none() && entry.size > 0;
        if is_here && crate::viewer::is_paper(&entry.name) {
            preview.picture.close();
            preview.pages.open(std::path::Path::new(&entry.path), entry.time);
            if matches!(preview.pages.trouble(), None | Some(crate::viewer::Trouble::Locked)) {
                preview.pages.show(ui, rect, wait);
                return false;
            }
        } else if preview.pages.file().is_some() {
            preview.pages.close();
        }
        // A comic without pictures is still an archive.
        if is_here && is_archive(&entry.name) && !crate::viewer::is_novel(&entry.name) {
            if preview.pages.file().is_none() {
                preview.close();
            }
            self.inside.open(entry);
            if let Some(why) = self.inside.trouble() {
                return self.face_with(ui, rect, entry, why);
            }
            // It is one list, that stands at both places for as long as the quick look is open.
            let mut place = ui.new_child(egui::UiBuilder::new().id_salt(("archive", at == At::Large)).max_rect(rect));
            if self.inside.show(&mut place, rect, wait.max(Duration::from_millis(100))) {
                self.wishes.push(super::Wish::Archive(entry.path.clone().into()));
            }
            return false;
        }
        // What has a name that says nothing may be a text too. Only its beginning is read to know.
        let is_unknown = !crate::viewer::is_shown(&entry.name) && matches!(Look::of(&entry.name), Look::Text | Look::Else(crate::downloads::Kind::Other)) || may_be_code(&entry.name);
        if is_here && (crate::viewer::is_written(&entry.name) || is_unknown) {
            preview.picture.close();
            preview.texts.open(std::path::Path::new(&entry.path), entry.time);
            if preview.texts.trouble().is_none() {
                ui.painter().rect_filled(rect, 6.0, ui::mix(ui::c().card, ui::c().ground, 0.5));
                preview.texts.show(ui, rect.shrink(1.0), wait);
                if let Some(file) = preview.texts.leads_to.take() {
                    self.wishes.push(super::Wish::View(vec![file], 0));
                }
                return false;
            }
        } else if preview.texts.file().is_some() {
            preview.texts.close();
        }
        if is_here && is_media(&entry.name) {
            preview.picture.close();
            if at == At::Side(true) {
                // It goes on in the quick look.
                return self.face_with(ui, rect, entry, None);
            }
            let mut playing = std::mem::take(&mut self.playing);
            playing.open(ui.ctx(), entry);
            if playing.show(ui, rect, at == At::Large, |ui, rect| self.face_of_file(ui, rect, entry)) {
                self.wishes.push(super::Wish::Play(vec![entry.path.clone()]));
            }
            self.playing = playing;
            return false;
        }
        if is_here && crate::viewer::is_picture(&entry.name) {
            preview.picture.open(std::path::Path::new(&entry.path), entry.time);
            // What the Viewer cannot read may still have a face in Windows.
            if preview.picture.trouble().is_none() {
                return preview.picture.show(ui, rect, wait);
            }
        } else if preview.picture.file().is_some() || preview.pages.file().is_some() {
            preview.picture.close();
        }
        // Nobody expects each program to be a text, so that is not told.
        let of_text = preview.texts.trouble().filter(|_| crate::viewer::is_written(&entry.name));
        let why = preview.picture.trouble().or(preview.pages.trouble()).or(of_text).map(|t| t.text().to_owned());
        self.face_with(ui, rect, entry, why)
    }

    /// Its face, and below it why there is no more to see.
    fn face_with(&mut self, ui: &mut Ui, rect: Rect, entry: &Entry, why: Option<String>) -> bool {
        let below = 44.0;
        let room = if why.is_some() { rect.with_max_y(rect.bottom() - below) } else { rect };
        self.face_of_file(ui, room, entry);
        if let Some(why) = why {
            ui::centered_in(ui, pos2(rect.center().x, rect.bottom() - below / 2.0), &why, 12.5, ui::c().muted, rect.width());
        }
        false
    }

    /// A small picture of what is in it, or its icon.
    fn face_of_file(&mut self, ui: &mut Ui, rect: Rect, entry: &Entry) {
        let ctx = ui.ctx().clone();
        let side = rect.width().min(rect.height());
        if !entry.dir
            && let Some(picture) = self.pictures.inside(&ctx, entry, rect.width().max(256.0))
        {
            let size = picture.resolution_vec2();
            let scale = (rect.width() / size.x).min(rect.height() / size.y).min(1.0);
            let at = Rect::from_center_size(rect.center(), size * scale);
            return fluent::picture(ui, at, &picture, 5.0, Color32::WHITE);
        }
        if let Some(icon) = self.pictures.icon(&ctx, entry, (side * 0.6).clamp(48.0, 128.0)) {
            let at = Rect::from_center_size(rect.center(), Vec2::splat((side * 0.6).clamp(48.0, 128.0)));
            ui.painter().image(icon.id(), at, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
    }

    /// What is known of a film, a song or an archive.
    fn facts_here(&mut self, entry: &Entry) -> Vec<(&'static str, String)> {
        if self.playing.file() == Some(&entry.path) {
            self.playing.facts()
        } else if self.inside.is_of(&entry.path) {
            self.inside.facts()
        } else {
            Vec::new()
        }
    }

    fn facts_of(&mut self, ui: &mut Ui, entry: &Entry, browse: &mut Browse) {
        let p = ui::c();
        let wide = ui.available_width();
        let (g, rtl) = ui::as_is_galley(ui, &own_way(&entry.name), 14.0, true, p.ink, wide - 6.0);
        let (rect, _) = ui.allocate_exact_size(vec2(wide, g.size().y + 4.0), egui::Sense::hover());
        ui::draw_as_is(ui, rect.with_max_x(rect.left() + wide - 6.0), (g, rtl));
        let mut facts: Vec<(&str, String)> = vec![("Kind", kind(entry))];
        if !entry.dir {
            facts.push(("Size", tr(&size_text(entry.size))));
        }
        let more = if let Some(head) = browse.preview.picture.head() {
            viewer::facts(head)
        } else if let Some(plan) = browse.preview.pages.plan() {
            viewer::facts_of_pages(plan)
        } else if browse.preview.texts.facts().is_some() {
            browse.preview.texts.known_of()
        } else {
            self.facts_here(entry)
        };
        facts.extend(more.into_iter().filter(|f| f.0 != "Kind"));
        if entry.time > 0 {
            facts.push(("Changed", i18n::numerals(&win::local_time(entry.time))));
        }
        if entry.far {
            facts.push(("Place", tr("In the cloud, not on this computer")));
        }
        viewer::show_facts(ui, &facts, 84.0);
    }
}

impl Preview {
    fn close(&mut self) {
        if self.picture.file().is_some() {
            self.picture.close();
        }
        if self.pages.file().is_some() {
            self.pages.close();
        }
        if self.texts.file().is_some() {
            self.texts.close();
        }
    }
}

/// Opens it in the Viewer, with those beside it.
pub(super) fn picture_wish(browse: &Browse, entry: &Entry) -> Option<super::Wish> {
    let all = browse.shown(crate::viewer::is_written(&entry.name));
    let at = all.iter().position(|e| e.path == entry.path)?;
    Some(super::Wish::View(all.into_iter().map(|e| e.path.clone().into()).collect(), at))
}
