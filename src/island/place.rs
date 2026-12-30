//! Where the Island stands: on which screen, and where on it. Kept in shares of the screen, so that it finds the same
//! place again after a change of resolution or scale.

use super::Settings;
use super::face::{STAGE, TOP, REST, WIDE};
use eframe::egui::{Vec2, vec2};
use windows::Win32::Foundation::{LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::{DISPLAY_DEVICEW, EnumDisplayDevicesW, EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::EDD_GET_DEVICE_INTERFACE_NAME;
use windows::core::{BOOL, PCWSTR};

/// One screen, in pixels of the whole desktop.
#[derive(Clone, Copy, Debug)]
pub struct Screen {
    /// Made from the name that Windows has for the device, which stays the same when others come and go. The main
    /// screen is 0, whichever it is.
    pub key: u64,
    pub whole: RECT,
    /// Without the taskbar.
    pub work: RECT,
    /// Pixels in a point.
    pub scale: f32,
}

/// The edge that the Island hangs on. There it makes itself thin for windows, and the mouse finds it at the very end of
/// the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Top,
    Bottom,
}

/// Where the pill is on the stage, in points. The stage is where the open Island has room, so near a side of the screen
/// the pill is not in its middle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stand {
    /// How far the middle of the pill is from that of the stage.
    pub lean: f32,
    /// The top of the pill.
    pub top: f32,
    /// Nothing goes further down than this.
    pub floor: f32,
    pub edge: Option<Edge>,
}

impl Default for Stand {
    fn default() -> Self {
        Self { lean: 0.0, top: TOP, floor: STAGE.y - TOP, edge: Some(Edge::Top) }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Spot {
    /// The upper left corner of the stage.
    pub stage: (i32, i32),
    /// The part of the screen that the pill covers.
    pub under: RECT,
    pub stand: Stand,
    pub screen: Screen,
}

/// The pill, for finding out what is under it.
const PILL: f32 = 120.0;
/// It keeps this far from the sides.
const SIDE: f32 = 8.0;
/// The middle and the edges hold on to it a little.
const HOLD: f32 = 22.0;
/// A share of the screen is counted in these.
const PARTS: f32 = 10_000.0;

impl Screen {
    /// All that there are, the main one first.
    pub fn all() -> Vec<Screen> {
        unsafe extern "system" fn one(monitor: HMONITOR, _: HDC, _: *mut RECT, all: LPARAM) -> BOOL {
            let all = unsafe { &mut *(all.0 as *mut Vec<Screen>) };
            let mut about = MONITORINFOEXW::default();
            about.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
            let (mut across, mut down) = (96, 96);
            unsafe {
                if !GetMonitorInfoW(monitor, (&raw mut about).cast::<MONITORINFO>()).as_bool() {
                    return true.into();
                }
                let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut across, &mut down);
            }
            const MAIN: u32 = 1;
            let key = if about.monitorInfo.dwFlags & MAIN != 0 { 0 } else { key_of(&about.szDevice) };
            all.push(Screen { key, whole: about.monitorInfo.rcMonitor, work: about.monitorInfo.rcWork, scale: across as f32 / 96.0 });
            true.into()
        }
        let mut all: Vec<Screen> = Vec::new();
        let _ = unsafe { EnumDisplayMonitors(None, None, Some(one), LPARAM(&raw mut all as isize)) };
        all.sort_by_key(|s| s.key != 0);
        if all.is_empty() {
            // Between two states of the screens there may be none.
            let whole = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
            all.push(Screen { key: 0, whole, work: whole, scale: 1.0 });
        }
        all
    }

    /// The one with this point, or else the nearest.
    fn at(screens: &[Screen], x: i32, y: i32) -> &Screen {
        let away = |s: &Screen| {
            let far = |at: i32, from: i32, to: i32| i64::from((from - at).max(at - (to - 1)).max(0));
            far(x, s.whole.left, s.whole.right).pow(2) + far(y, s.whole.top, s.whole.bottom).pow(2)
        };
        screens.iter().min_by_key(|s| away(s)).unwrap_or(&screens[0])
    }

    fn across(&self) -> f32 {
        (self.whole.right - self.whole.left).max(1) as f32
    }

    /// How far down the top of the pill can go from its place at the upper edge.
    fn depth(&self) -> f32 {
        ((self.work.bottom - self.work.top) as f32 - (2.0 * TOP + REST) * self.scale).max(1.0)
    }
}

/// The name of the device behind a screen, as a number that stays the same.
fn key_of(name: &[u16]) -> u64 {
    let mut about = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
    let known = unsafe { EnumDisplayDevicesW(PCWSTR(name.as_ptr()), 0, &mut about, EDD_GET_DEVICE_INTERFACE_NAME) }.as_bool();
    let name = if known && about.DeviceID[0] != 0 { &about.DeviceID[..] } else { name };
    let letters = name.iter().take_while(|c| **c != 0);
    letters.fold(0xCBF2_9CE4_8422_2325u64, |hash, c| (hash ^ u64::from(*c)).wrapping_mul(0x0100_0000_01B3)).max(1)
}

/// Where it stands with these settings. A screen that is not there now is stood in for by the main one, until it is back.
pub fn spot(settings: &Settings, screens: &[Screen]) -> Spot {
    let screen = *screens.iter().find(|s| s.key == settings.screen).unwrap_or(&screens[0]);
    let (scale, work) = (screen.scale, screen.work);
    // The middle of the pill, and where the open Island would have its own.
    let middle = (screen.whole.left + screen.whole.right) as f32 / 2.0 + settings.aside as f32 / PARTS * screen.across();
    let within = |at: f32, half: f32| {
        let (from, to) = (work.left as f32 + (half + SIDE) * scale, work.right as f32 - (half + SIDE) * scale);
        if from < to { at.clamp(from, to) } else { (work.left + work.right) as f32 / 2.0 }
    };
    let middle = within(middle, PILL / 2.0);
    let wide = within(middle, WIDE / 2.0);
    let top = work.top as f32 + TOP * scale + (settings.down as f32 / PARTS).clamp(0.0, 1.0) * screen.depth();
    let edge = match settings.down {
        ..=0 => Some(Edge::Top),
        10_000.. => Some(Edge::Bottom),
        _ => None,
    };
    // The stage lies on the screen as a whole where it can.
    let highest = (work.bottom as f32 - STAGE.y * scale).max(work.top as f32);
    let stage = ((wide - STAGE.x * scale / 2.0).round() as i32, (top - TOP * scale).clamp(work.top as f32, highest).round() as i32);
    let points = |down: f32| (down - stage.1 as f32) / scale;
    let stand = Stand { lean: (middle - wide) / scale, top: points(top), floor: points(work.bottom as f32).min(STAGE.y) - TOP, edge };
    let left = middle - PILL * scale / 2.0;
    let under = RECT { left: left as i32, top: top as i32, right: (left + PILL * scale) as i32, bottom: (top + REST * scale) as i32 };
    Spot { stage, under, stand, screen }
}

/// Where the line lies over a film: at the edge that is nearest to its place, where the film leaves nothing of the
/// taskbar.
pub fn over_film(settings: &Settings, screens: &[Screen]) -> Spot {
    let screens: Vec<Screen> = screens.iter().map(|s| Screen { work: s.whole, ..*s }).collect();
    // Below, a film has its buttons. Only an Island that hangs there stays there.
    spot(&Settings { down: if settings.down >= 10_000 { 10_000 } else { 0 }, ..*settings }, &screens)
}

/// The settings with the pill so far from the mouse, in points, wherever that is.
pub fn pulled(settings: &Settings, screens: &[Screen], mouse: POINT, from: Vec2) -> Settings {
    let screen = Screen::at(screens, mouse.x, mouse.y);
    let scale = screen.scale;
    let half = (PILL / 2.0 + SIDE) * scale;
    let x = (mouse.x as f32 + from.x * scale).clamp(screen.work.left as f32 + half, (screen.work.right as f32 - half).max(screen.work.left as f32 + half));
    let aside = x - (screen.whole.left + screen.whole.right) as f32 / 2.0;
    let aside = if aside.abs() < HOLD * scale { 0.0 } else { aside };
    let down = mouse.y as f32 + (from.y - REST / 2.0) * scale - screen.work.top as f32 - TOP * scale;
    let depth = screen.depth();
    let down = match down {
        d if d < HOLD * scale => 0.0,
        d if d > depth - HOLD * scale => 1.0,
        d => d / depth,
    };
    Settings { aside: (aside / screen.across() * PARTS).round() as i32, down: (down * PARTS).round() as i32, screen: screen.key, ..*settings }
}

/// How far the middle of the pill is from the mouse, in points.
pub fn away(spot: &Spot, mouse: POINT) -> Vec2 {
    let u = spot.under;
    vec2((u.left + u.right) as f32 / 2.0 - mouse.x as f32, (u.top + u.bottom) as f32 / 2.0 - mouse.y as f32) / spot.screen.scale
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(key: u64, left: i32, top: i32, wide: i32, high: i32, scale: f32) -> Screen {
        let whole = RECT { left, top, right: left + wide, bottom: top + high };
        Screen { key, whole, work: RECT { bottom: whole.bottom - (48.0 * scale) as i32, ..whole }, scale }
    }

    /// A large one, one at its left that begins higher, and a small one below, each with another scale.
    fn desk() -> Vec<Screen> {
        vec![screen(0, 0, 0, 2560, 1440, 1.25), screen(7, -1920, -300, 1920, 1080, 1.0), screen(9, 400, 1440, 1366, 768, 1.5)]
    }

    #[test]
    fn over_a_film_it_goes_to_the_edge_of_the_screen() {
        for (down, edge) in [(0, Edge::Top), (4000, Edge::Top), (9000, Edge::Top), (10_000, Edge::Bottom)] {
            for key in [0, 7, 9] {
                let at = over_film(&Settings { down, screen: key, ..Settings::default() }, &desk());
                let whole = at.screen.whole;
                assert_eq!((at.stand.edge, at.screen.key), (Some(edge), key));
                let near = (TOP * at.screen.scale).round() as i32;
                match edge {
                    Edge::Top => assert!((at.under.top - whole.top - near).abs() <= 1, "{at:?}"),
                    Edge::Bottom => assert!((whole.bottom - at.under.bottom - near).abs() <= 1, "{at:?}"),
                }
            }
        }
    }

    #[test]
    fn as_it_was_before_it_could_go_anywhere() {
        let old: Settings = serde_json::from_str(r#"{"on":true,"by_click":false,"above":false,"aside":1500}"#).unwrap();
        let s = spot(&old, &desk());
        assert_eq!((s.stand.edge, s.stand.top, s.screen.key), (Some(Edge::Top), TOP, 0));
        assert_eq!((s.under.left + s.under.right) / 2, 1280 + 2560 * 15 / 100);
        assert_eq!(s.stage.1, 0);
    }

    #[test]
    fn it_goes_wherever_the_mouse_pulls_it() {
        let screens = desk();
        for (x, y, key) in [(1280, 700, 0), (300, 300, 0), (2300, 1000, 0), (-1000, 200, 7), (-300, -100, 7), (1000, 1800, 9)] {
            let to = pulled(&Settings::default(), &screens, POINT { x, y }, Vec2::ZERO);
            let s = spot(&to, &screens);
            assert_eq!(to.screen, key);
            let middle = ((s.under.left + s.under.right) / 2, (s.under.top + s.under.bottom) / 2);
            assert!((middle.0 - x).abs() <= 2 && (middle.1 - y).abs() <= 2, "{x} {y} became {middle:?}");
            // Taken up again, it is where it was let go.
            assert!(away(&s, POINT { x, y }).length() < 2.0);
        }
    }

    #[test]
    fn pill_and_open_island_stay_on_one_screen() {
        let screens = desk();
        for s in &screens {
            for (part_x, part_y) in (0..=20).flat_map(|x| (0..=20).map(move |y| (x, y))) {
                let mouse = POINT { x: s.whole.left + (s.whole.right - s.whole.left - 1) * part_x / 20, y: s.whole.top + (s.whole.bottom - s.whole.top - 1) * part_y / 20 };
                let spot = spot(&pulled(&Settings::default(), &screens, mouse, Vec2::ZERO), &screens);
                assert_eq!(spot.screen.key, s.key);
                let (u, w) = (spot.under, s.work);
                assert!(u.left >= w.left && u.right <= w.right && u.top >= w.top && u.bottom <= w.bottom, "{u:?} in {w:?}");
                // The widest one lies in the middle of the stage.
                let middle = spot.stage.0 as f32 + STAGE.x * s.scale / 2.0;
                assert!(middle - WIDE / 2.0 * s.scale >= w.left as f32 - 1.0 && middle + WIDE / 2.0 * s.scale <= w.right as f32 + 1.0);
                assert!(spot.stand.lean.abs() <= (WIDE - PILL) / 2.0 + 1.0, "{:?}", spot.stand);
                assert!(spot.stage.1 >= w.top && spot.stage.1 as f32 + (spot.stand.floor + TOP) * s.scale <= w.bottom as f32 + 1.0);
                assert!(spot.stand.top >= TOP - 1.0 && spot.stand.top + REST <= spot.stand.floor + 1.0, "{:?}", spot.stand);
            }
        }
    }

    #[test]
    fn the_edges_and_the_middle_hold_on_to_it() {
        let screens = desk();
        let to = |x, y| pulled(&Settings::default(), &screens, POINT { x, y }, Vec2::ZERO);
        assert_eq!((to(1290, 40).aside, to(1290, 40).down), (0, 0));
        assert_eq!(to(1290, 1439).down, 10_000);
        assert_eq!(spot(&to(1290, 1439), &screens).stand.edge, Some(Edge::Bottom));
        assert_eq!(spot(&to(1290, 700), &screens).stand.edge, None);
    }

    #[test]
    fn a_screen_that_is_gone_is_stood_in_for() {
        let screens = desk();
        let there = pulled(&Settings::default(), &screens, POINT { x: -900, y: 100 }, Vec2::ZERO);
        assert_eq!(spot(&there, &screens[..1]).screen.key, 0);
        // Its place is kept for when the screen is back.
        assert_eq!(spot(&there, &screens).screen.key, 7);
        let one = [screen(0, 0, 0, 320, 240, 2.0)];
        let tiny = spot(&there, &one);
        assert!(tiny.stage.1 >= 0 && tiny.stand.lean.abs() < 200.0, "a screen that is too small for it");
    }

    #[test]
    fn the_screens_of_this_computer_are_found() {
        let all = Screen::all();
        assert_eq!(all[0].key, 0);
        assert!(all.iter().all(|s| s.scale >= 1.0 && s.work.right > s.work.left && s.work.bottom > s.work.top));
    }
}
