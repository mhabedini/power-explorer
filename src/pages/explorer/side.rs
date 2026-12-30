//! The side: Home, the pinned folders, the drives with their folders as a tree, and the apps.

use super::browse::Browse;
use super::{Do, Explorer, Wish, app_icon, app_name};
use crate::explorer::pins::{Drive, LINUX, Pin};
use crate::explorer::place::{self, Place};
use crate::fluent::{self, Words, line, within};
use crate::i18n::{self, tr};
use crate::icons::{self, Icon};
use crate::pages::Nav;
use crate::ui;
use eframe::egui::{self, Context, Id, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2, vec2};

const ROW: f32 = 31.0;

/// What a line of the side shows.
enum Sign {
    Of(Place),
    Icon(Icon),
}

struct Branch<'a> {
    name: Words,
    sign: Sign,
    depth: usize,
    /// It has folders below, which are shown now or not.
    open: Option<bool>,
    chosen: bool,
    /// Files can be let go on it.
    folder: Option<&'a str>,
}

struct Pressed {
    go: bool,
    aside: bool,
    menu: Option<egui::Pos2>,
    turn: bool,
}

impl Explorer {
    pub(super) fn side(&mut self, ui: &mut Ui, rect: Rect, tab: u64, browse: &mut Browse) {
        let ctx = ui.ctx().clone();
        let foot = rect.with_min_y(rect.bottom() - 44.0);
        within(ui, rect.with_max_y(foot.top()), ui::column(), |ui| {
            ui.set_clip_rect(rect.with_max_y(foot.top()).intersect(ui.clip_rect()));
            ScrollArea::vertical().id_salt(("side", tab)).auto_shrink(false).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                self.line_for(ui, tab, browse, Place::Home, None, 0, None);
                let pins: Vec<Pin> = self.quick.get().pins.clone();
                if !pins.is_empty() {
                    gap(ui);
                }
                for pin in &pins {
                    self.line_for(ui, tab, browse, Place::Folder(pin.path.clone()), Some(Words::Name(i18n::own_way(&pin.name))), 0, Some(pin.pinned));
                }
                gap(ui);
                self.tree(ui, &ctx, tab, browse);
                gap(ui);
                self.line_for(ui, tab, browse, Place::bin(), None, 0, None);
                self.line_for(ui, tab, browse, Place::network(), None, 0, None);
                if *self.linux.get() {
                    self.line_for(ui, tab, browse, Place::Shell(LINUX.into(), "Linux".into()), None, 0, None);
                }
                gap(ui);
                // Under a name of their own, as they are no folders.
                let (name, _) = ui.allocate_exact_size(vec2(wide(ui), 24.0), Sense::hover());
                line(ui, ui::part(name, 14.0, name.width() - 20.0).with_min_y(name.top() + 3.0), &Words::ours("Apps"), 12.0, true, ui::c().muted);
                for app in self.apps.clone().iter().filter(|a| a.nav != Nav::Settings) {
                    let branch = Branch { name: Words::ours(app_name(app.nav)), sign: Sign::Icon(app_icon(app.nav)), depth: 0, open: None, chosen: false, folder: None };
                    let (at, pressed) = self.branch(ui, Id::unique(("side app", app_name(app.nav))), &branch);
                    if app.live {
                        // Something is going on there.
                        ui.painter().circle_filled(ui::part(at, at.width() - 16.0, 8.0).center(), 3.5, ui::c().accent);
                    }
                    if pressed.go || pressed.aside {
                        self.wishes.push(Wish::Go(app.nav));
                    }
                }
                ui.add_space(8.0);
            });
        });
        ui.painter().hline(foot.x_range(), foot.top() + 2.0, Stroke::new(1.0, ui::c().line));
        within(ui, foot.with_min_y(foot.top() + 6.0), ui::column(), |ui| {
            let branch = Branch { name: Words::ours("Settings"), sign: Sign::Icon(Icon::Settings), depth: 0, open: None, chosen: false, folder: None };
            if self.branch(ui, Id::unique("side settings"), &branch).1.go {
                self.wishes.push(Wish::Go(Nav::Settings));
            }
        });
    }

    /// The drives, and the folders below those that are open.
    fn tree(&mut self, ui: &mut Ui, ctx: &Context, tab: u64, browse: &mut Browse) {
        let open = self.tree.contains_key(place::PC) || !self.tree.contains_key("closed");
        let branch = Branch { name: Words::ours("This PC"), sign: Sign::Of(Place::pc()), depth: 0, open: Some(open), chosen: browse.place == Place::pc(), folder: None };
        let (_, pressed) = self.branch(ui, Id::unique(("side", tab, place::PC)), &branch);
        if pressed.turn {
            // Open from the start, so only that it is closed is kept.
            if open {
                self.tree.remove(place::PC);
                self.tree.insert("closed".into(), Default::default());
            } else {
                self.tree.remove("closed");
            }
        }
        self.pressed(ctx, tab, browse, &Place::pc(), None, &pressed);
        if !open {
            return;
        }
        let drives: Vec<Drive> = self.drives.get().clone();
        for drive in &drives {
            self.folder(ui, ctx, tab, browse, &drive.root(), drive.name(), 1);
        }
        for device in self.devices.get().clone() {
            self.line_for(ui, tab, browse, device, None, 1, None);
        }
    }

    fn folder(&mut self, ui: &mut Ui, ctx: &Context, tab: u64, browse: &mut Browse, path: &str, name: Words, depth: usize) {
        let here = Place::Folder(path.to_owned());
        let below = self.tree.get_mut(path).map(|t| t.get().clone());
        let open = below.is_some();
        // One without folders in it has no arrow, once that is known.
        let known_empty = matches!(&below, Some(Some(all)) if all.is_empty());
        let branch = Branch { name, sign: Sign::Of(here.clone()), depth, open: (!known_empty).then_some(open), chosen: browse.place == here, folder: Some(path) };
        let (_, pressed) = self.branch(ui, Id::unique(("side", tab, path)), &branch);
        if pressed.turn {
            if open {
                // With all that is open below it.
                let within = format!("{}\\", path.trim_end_matches('\\')).to_lowercase();
                self.tree.retain(|p, _| p != path && !p.to_lowercase().starts_with(&within));
            } else {
                self.read_branch(ctx, path);
            }
        }
        self.pressed(ctx, tab, browse, &here, Some(false), &pressed);
        if let Some(Some(all)) = below {
            for (name, path) in all {
                self.folder(ui, ctx, tab, browse, &path, Words::Name(i18n::own_way(&name)), depth + 1);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn line_for(&mut self, ui: &mut Ui, tab: u64, browse: &mut Browse, place: Place, name: Option<Words>, depth: usize, pinned: Option<bool>) {
        let ctx = ui.ctx().clone();
        let sign = if place == Place::Home { Sign::Icon(Icon::Home) } else { Sign::Of(place.clone()) };
        let bin = place.is_bin();
        let folder = match &place {
            Place::Folder(path) => Some(path.clone()),
            _ if bin => Some(place::BIN.to_owned()),
            _ => None,
        };
        let branch = Branch { name: name.unwrap_or_else(|| Words::Name(place.name())), sign, depth, open: None, chosen: browse.place == place, folder: folder.as_deref() };
        let (at, pressed) = self.branch(ui, Id::unique(("side", tab, "top", place.name(), &place)), &branch);
        if pinned == Some(true) {
            let p = ui::c();
            ui::glyph(ui, ui::part(at, at.width() - 20.0, 12.0).center(), '\u{E718}', 10.0, p.muted);
        }
        self.pressed(&ctx, tab, browse, &place, pinned.or((folder.is_some() && !bin).then_some(false)), &pressed);
    }

    fn pressed(&mut self, ctx: &Context, tab: u64, browse: &mut Browse, place: &Place, pinned: Option<bool>, pressed: &Pressed) {
        if pressed.aside {
            self.wishes.push(Wish::Tab(place.clone(), false));
        } else if pressed.go {
            self.act(ctx, tab, browse, Do::GoTo(place.clone()));
        }
        if let Some(at) = pressed.menu {
            self.open_place_menu(ctx, tab, place, pinned, at);
        }
    }

    fn branch(&mut self, ui: &mut Ui, id: Id, branch: &Branch) -> (Rect, Pressed) {
        let p = ui::c();
        let (rect, _) = ui.allocate_exact_size(vec2(wide(ui), ROW), Sense::hover());
        let mut pressed = Pressed { go: false, aside: false, menu: None, turn: false };
        if !ui.is_rect_visible(rect) {
            return (rect, pressed);
        }
        let response = ui.interact(rect, id, Sense::click());
        let name = match &branch.name {
            Words::Ours(t) => tr(t),
            Words::Name(t) => t.clone(),
        };
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, branch.chosen, &name));
        let into = branch.folder.is_some_and(|f| self.offer(rect.intersect(ui.clip_rect()), f));
        if into {
            ui.painter().rect(rect, 5.0, ui::mix(p.ground, p.accent, 0.22), Stroke::new(1.0, p.accent), StrokeKind::Inside);
        } else if branch.chosen || response.hovered() {
            ui.painter().rect_filled(rect, 5.0, if branch.chosen { p.chosen } else { p.subtle });
        }
        if branch.chosen {
            let pill = Rect::from_center_size(ui::part(rect, 0.0, 3.0).center(), vec2(3.0, 16.0));
            ui.painter().rect_filled(pill, 1.5, p.accent);
        }
        let start = 6.0 + branch.depth as f32 * 14.0;
        if let Some(open) = branch.open {
            let arrow = ui::part(rect, start - 2.0, 20.0);
            let turn = ui.interact(arrow, id.with("arrow"), Sense::CLICK);
            turn.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, open, tr(if open { "Close" } else { "Open" })));
            let sign = if open { '\u{E70D}' } else if i18n::rtl() { '\u{E76B}' } else { '\u{E76C}' };
            ui::glyph(ui, arrow.center(), sign, 9.0, if turn.hovered() { p.ink } else { p.muted });
            pressed.turn = turn.clicked();
        }
        let icon = Rect::from_center_size(ui::part(rect, start + 20.0, 18.0).center(), Vec2::splat(18.0));
        match &branch.sign {
            Sign::Icon(i) => icons::paint(ui, *i, icon),
            Sign::Of(place) => {
                if let Some(t) = self.icon_of(ui.ctx(), place, 18.0) {
                    fluent::picture(ui, icon, &t, 0.0, egui::Color32::WHITE);
                }
            }
        }
        let text = ui::part(rect, start + 46.0, rect.width() - start - 46.0 - if branch.folder.is_some() && branch.depth == 0 { 22.0 } else { 8.0 }).with_min_y(rect.center().y - 9.5);
        let at = line(ui, text, &branch.name, 13.5, false, p.ink);
        if response.has_focus() {
            ui::focus_ring(ui, rect.shrink(2.0));
            // With the keys the tree opens and closes as in Explorer.
            let (into, out) = if i18n::rtl() { (egui::Key::ArrowLeft, egui::Key::ArrowRight) } else { (egui::Key::ArrowRight, egui::Key::ArrowLeft) };
            ui.memory_mut(|m| m.set_focus_lock_filter(id, egui::EventFilter { horizontal_arrows: branch.open.is_some(), ..Default::default() }));
            if let Some(open) = branch.open {
                pressed.turn |= ui.input(|i| i.key_pressed(if open { out } else { into }));
            }
        }
        pressed.go = response.clicked();
        pressed.aside = response.middle_clicked() || response.clicked() && ui.input(|i| i.modifiers.command);
        if response.double_clicked() && branch.open.is_some() {
            pressed.turn = true;
        }
        if response.secondary_clicked() {
            pressed.menu = response.interact_pointer_pos().or_else(|| ui.ctx().pointer_latest_pos());
        }
        if at.width() > text.width() - 12.0 {
            response.on_hover_ui(|ui| {
                ui::in_theme(|| {
                    ui::as_is(ui, &name, 13.0, false, ui::c().ink);
                });
            });
        }
        (rect, pressed)
    }
}

/// How wide the lines are, with room for the scroll bar beside them.
fn wide(ui: &Ui) -> f32 {
    ui.available_width() - 8.0
}

fn gap(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(wide(ui), 11.0), Sense::hover());
    ui.painter().hline(rect.shrink2(vec2(6.0, 0.0)).x_range(), rect.center().y, Stroke::new(1.0, ui::c().line));
}
