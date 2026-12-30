//! The colour icons. They are vectors, drawn once for each size they are shown in, so they stay
//! sharp at every display scale. `assets/make_icons.py` writes the files, except for the logo and the icons
//! of the apps, which are drawings of their own.

use eframe::egui::{Color32, ColorImage, Context, Id, Rect, TextureHandle, TextureOptions, Ui, Vec2, pos2, vec2};
use resvg::{tiny_skia, usvg};

macro_rules! icons {
    ($($name:ident = $file:literal),* $(,)?) => {
        #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
        pub enum Icon { $($name),* }

        impl Icon {
            fn svg(self) -> &'static str {
                match self { $(Icon::$name => include_str!(concat!("../assets/icons/", $file, ".svg"))),* }
            }

            #[cfg(test)]
            const ALL: &'static [Icon] = &[$(Icon::$name),*];
        }
    };
}

icons! {
    Laptop = "laptop",
    Home = "home",
    Guide = "guide",
    Automatic = "automatic",
    Report = "report",
    Settings = "settings",
    Language = "language",
    Specs = "specs",
    Battery = "battery",
    Storage = "storage",
    Ownership = "ownership",
    Screen = "screen",
    Keyboard = "keyboard",
    Touchpad = "touchpad",
    Touchscreen = "touchscreen",
    Speakers = "speakers",
    Microphone = "microphone",
    Camera = "camera",
    Ports = "ports",
    Wireless = "wireless",
    Body = "body",
    Processor = "processor",
    Graphics = "graphics",
    Memory = "memory",
    DriveSpeed = "drivespeed",
    Files = "files",
    Logo = "logo",
    Contact = "contact",
    OwnApp = "own-app",
    Cup = "cup",
    AppFiles = "app-files",
    AppCheck = "app-check",
    AppSpace = "app-space",
    AppMusic = "app-music",
    AppVideo = "app-video",
    AppDownloads = "app-downloads",
    AppSearch = "app-search",
    AppIsland = "app-island",
    AppWallpaper = "app-wallpaper",
    AppArchives = "app-archives",
    AppViewer = "app-viewer",
}

fn render(icon: Icon, width: u32, height: u32) -> Option<ColorImage> {
    draw(icon.svg(), width, height)
}

fn draw(svg: &str, width: u32, height: u32) -> Option<ColorImage> {
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default(), &usvg::Resolvers::default()).ok()?;
    let mut pixels = tiny_skia::Pixmap::new(width, height)?;
    let scale = (width as f32 / tree.size().width()).min(height as f32 / tree.size().height());
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut pixels.as_mut());
    Some(ColorImage::from_rgba_premultiplied([width as usize, height as usize], pixels.data()))
}

/// For the taskbar.
pub fn for_window() -> eframe::egui::IconData {
    let image = render(Icon::Logo, 64, 64).unwrap_or_default();
    let [width, height] = image.resolution();
    let rgba = image.pixels().iter().flat_map(|p| p.to_srgba_unmultiplied()).collect();
    eframe::egui::IconData { rgba, width: width as u32, height: height as u32 }
}

fn texture(ctx: &Context, icon: Icon, width: u32, height: u32) -> Option<TextureHandle> {
    let key = Id::unique(("icon", icon, width, height));
    if let Some(ready) = ctx.data(|d| d.get_temp::<TextureHandle>(key)) {
        return Some(ready);
    }
    let image = render(icon, width, height)?;
    let handle = ctx.load_texture(format!("{icon:?}"), image, TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(key, handle.clone()));
    Some(handle)
}

/// Draws the icon in the middle of `rect`, on whole pixels.
pub fn paint(ui: &Ui, icon: Icon, rect: Rect) {
    let scale = ui.ctx().pixels_per_point();
    let size: Vec2 = (rect.size() * scale).round().max(vec2(1.0, 1.0));
    if let Some(t) = texture(ui.ctx(), icon, size.x as u32, size.y as u32) {
        let min = (rect.min.to_vec2() * scale).round() / scale;
        let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        ui.painter().image(t.id(), Rect::from_min_size(min.to_pos2(), size / scale), whole, Color32::WHITE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The icons that Windows shows for the program and its players, each size drawn for itself, see `build.rs`, and those
    /// of the extension for browsers.
    #[test]
    #[ignore = "writes files, only needed after changing their pictures"]
    fn draw_the_icons_of_windows() {
        for name in ["logo", "app-music", "app-video", "app-archives", "app-viewer"] {
            let svg = std::fs::read_to_string(format!("assets/icons/{name}.svg")).unwrap();
            let sizes = [16u32, 20, 24, 32, 40, 48, 64, 128, 256];
            let pictures = sizes.map(|n| {
                let mut out = Vec::new();
                let mut encoder = png::Encoder::new(&mut out, n, n);
                encoder.set_color(png::ColorType::Rgba);
                encoder.set_depth(png::BitDepth::Eight);
                let bytes: Vec<u8> = draw(&svg, n, n).unwrap().pixels().iter().flat_map(|p| p.to_srgba_unmultiplied()).collect();
                encoder.write_header().unwrap().write_image_data(&bytes).unwrap();
                out
            });
            if name == "logo" {
                for (_, picture) in sizes.iter().zip(&pictures).filter(|s| [16, 32, 48, 128].contains(s.0)) {
                    let n = u32::from_be_bytes(picture[16..20].try_into().unwrap());
                    std::fs::write(format!("assets/browser/icon{n}.png"), picture).unwrap();
                }
            }
            // The package of the right-click menu wants pictures of its own, see assets/menu/make.ps1.
            if name == "app-archives" {
                for n in [44u32, 150] {
                    let mut out = Vec::new();
                    let mut encoder = png::Encoder::new(&mut out, n, n);
                    encoder.set_color(png::ColorType::Rgba);
                    encoder.set_depth(png::BitDepth::Eight);
                    let bytes: Vec<u8> = draw(&svg, n, n).unwrap().pixels().iter().flat_map(|p| p.to_srgba_unmultiplied()).collect();
                    encoder.write_header().unwrap().write_image_data(&bytes).unwrap();
                    std::fs::write(format!("assets/menu/logo{n}.png"), out).unwrap();
                }
            }
            // An .ico: how many, then for each its size, its kind, and where its PNG is.
            let mut ico = [0u16, 1, sizes.len() as u16].map(u16::to_le_bytes).concat();
            let mut at = 6 + 16 * sizes.len() as u32;
            for (n, picture) in sizes.iter().zip(&pictures) {
                ico.extend([*n as u8, *n as u8, 0, 0, 1, 0, 32, 0]);
                ico.extend((picture.len() as u32).to_le_bytes());
                ico.extend(at.to_le_bytes());
                at += picture.len() as u32;
            }
            ico.extend(pictures.concat());
            std::fs::write(format!("assets/{name}.ico"), ico).unwrap();
        }
    }

    /// `TOOLBOX_SVG=folder cargo test try_out -- --ignored`: each drawing there at the sizes of Windows.
    #[test]
    #[ignore = "writes files, for judging a new drawing"]
    fn try_out() {
        for file in std::fs::read_dir(std::env::var("TOOLBOX_SVG").unwrap()).unwrap().flatten() {
            let path = file.path();
            if path.extension().is_some_and(|e| e == "svg") {
                let svg = std::fs::read_to_string(&path).unwrap();
                for n in [16, 20, 24, 32, 48, 256] {
                    let name = format!("{}-{n}.png", path.file_stem().unwrap().to_string_lossy());
                    crate::tour::write_png(&path.with_file_name(name), &draw(&svg, n, n).unwrap()).unwrap();
                }
            }
        }
    }

    #[test]
    fn every_icon_draws_something() {
        for icon in Icon::ALL {
            let image = render(*icon, 32, 32).unwrap();
            let painted = image.pixels().iter().filter(|p| p.a() > 0).count();
            assert!(painted > 150, "{icon:?} painted {painted} pixels");
        }
    }
}
