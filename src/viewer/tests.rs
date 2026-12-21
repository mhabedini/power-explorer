//! Files of all kinds are made here, whole and damaged, and read again.

use super::*;
use crate::media::ffmpeg::samples::{moving, still};
use crate::scratch::Scratch;
use crate::win::with_shell;
use std::path::Path;

const W: usize = 96;
const H: usize = 64;
const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const WHITE: [u8; 4] = [255; 4];
/// From the upper left, row by row.
const CORNERS: [[u8; 4]; 4] = [RED, GREEN, BLUE, WHITE];

/// Four fields, each of another colour, so that one sees which way up it is.
pub fn fields(w: usize, h: usize, colours: [[u8; 4]; 4]) -> Vec<u8> {
    (0..w * h).flat_map(|n| colours[usize::from(n % w >= w / 2) + 2 * usize::from(n / w >= h / 2)]).collect()
}

/// The colour in the middle of each field.
fn seen(p: &Picture) -> [[u8; 4]; 4] {
    let [w, h] = p.head.size.map(|n| n as usize);
    [[1, 1], [3, 1], [1, 3], [3, 3]].map(|[x, y]| {
        let at = (y * h / 4 * w + x * w / 4) * 4;
        p.pixels[at..at + 4].try_into().unwrap()
    })
}

fn is_like(p: &Picture, colours: [[u8; 4]; 4]) -> bool {
    seen(p).iter().flatten().zip(colours.iter().flatten()).all(|(a, b)| a.abs_diff(*b) < 48)
}

fn of(bytes: &[u8], name: &str) -> Result<Picture> {
    with_shell(|| read(&Arc::new(bytes.to_vec()), name, None, 0))
}

fn samples() -> Vec<(&'static str, Kind, Vec<u8>)> {
    let rgba = fields(W, H, CORNERS);
    let made = |name, format| still(name, format, (&rgba, W, H)).unwrap_or_else(|| panic!("{name:?} makes nothing"));
    vec![
        ("a.jpg", Kind::Jpeg, made(c"mjpeg", "yuvj444p")),
        ("a.png", Kind::Png, made(c"png", "rgb24")),
        ("a.bmp", Kind::Bmp, made(c"bmp", "bgr24")),
        ("a.tif", Kind::Tiff, made(c"tiff", "rgb24")),
        ("a.webp", Kind::WebP, made(c"libwebp", "bgra")),
        ("a.jxl", Kind::JpegXl, made(c"libjxl", "rgb24")),
        ("a.jp2", Kind::Jpeg2000, made(c"jpeg2000", "rgb24")),
        ("a.exr", Kind::Exr, made(c"exr", "gbrpf32le")),
        ("a.hdr", Kind::Hdr, made(c"hdr", "gbrpf32le")),
        ("a.pfm", Kind::Pfm, made(c"pfm", "gbrpf32le")),
        ("a.qoi", Kind::Qoi, made(c"qoi", "rgba")),
        ("a.pcx", Kind::Pcx, made(c"pcx", "rgb24")),
        ("a.ppm", Kind::Pnm, made(c"ppm", "rgb24")),
        ("a.pam", Kind::Pnm, made(c"pam", "rgba")),
        ("a.sgi", Kind::Old, made(c"sgi", "rgb24")),
        ("a.ras", Kind::Old, made(c"sunrast", "bgr24")),
        ("a.tga", Kind::Targa, made(c"targa", "bgr24")),
        ("a.psd", Kind::Photoshop, psd(&rgba)),
        ("a.dds", Kind::Dds, dds(&rgba)),
        ("a.svg", Kind::Svg, SVG.into()),
    ]
}

const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 96 64" width="96" height="64"><path fill="#f00" d="M0 0h48v32h-48z"/><path fill="#0f0" d="M48 0h48v32h-48z"/><path fill="#00f" d="M0 32h48v32h-48z"/><path fill="#fff" d="M48 32h48v32h-48z"/></svg>"##;

fn psd(rgba: &[u8]) -> Vec<u8> {
    let mut b = b"8BPS\0\x01\0\0\0\0\0\0\0\x03".to_vec();
    b.extend((H as u32).to_be_bytes());
    b.extend((W as u32).to_be_bytes());
    b.extend([0, 8, 0, 3]);
    // No table of colours, no notes, no layers, not packed.
    b.extend([0; 14]);
    (0..3).for_each(|c| b.extend(rgba.iter().skip(c).step_by(4)));
    b
}

fn dds(rgba: &[u8]) -> Vec<u8> {
    let mut b = b"DDS ".to_vec();
    let mut head = [0u32; 31];
    (head[0], head[1], head[2], head[3], head[4]) = (124, 0x100F, H as u32, W as u32, W as u32 * 4);
    (head[18], head[19], head[21], head[22], head[23], head[24], head[25], head[26]) = (32, 0x41, 32, 0xFF, 0xFF00, 0xFF_0000, 0xFF00_0000, 0x1000);
    b.extend(head.iter().flat_map(|n| n.to_le_bytes()));
    b.extend(rgba);
    b
}

/// What the sensor of a camera saw, as the simplest DNG there is.
fn dng(w: usize, h: usize, held: u16) -> Vec<u8> {
    let rgba = fields(w, h, CORNERS);
    // Red and green in one row, green and blue in the next.
    let raw: Vec<u8> = (0..w * h).flat_map(|n| {
        let part = [[0, 1], [1, 2]][n / w % 2][n % w % 2];
        (u16::from(rgba[n * 4 + part]) * 200 + 200).to_le_bytes()
    }).collect();
    let count = 25u16;
    let data = 8 + 2 + u32::from(count) * 12 + 4;
    let matrix: Vec<u8> = [32405, -15371, -4985, -9693, 18760, 416, 556, -2040, 10572].iter().flat_map(|n: &i32| [n.to_le_bytes(), 10000i32.to_le_bytes()].concat()).collect();
    let neutral: Vec<u8> = [1u32; 6].iter().flat_map(|n| n.to_le_bytes()).collect();
    let (matrix_at, neutral_at) = (data, data + matrix.len() as u32);
    let raw_at = neutral_at + neutral.len() as u32;
    let mut b = b"II*\0\x08\0\0\0".to_vec();
    b.extend(count.to_le_bytes());
    let mut tag = |id: u16, kind: u16, count: u32, value: u32| {
        b.extend(id.to_le_bytes());
        b.extend(kind.to_le_bytes());
        b.extend(count.to_le_bytes());
        b.extend(value.to_le_bytes());
    };
    tag(254, 4, 1, 0);
    tag(256, 4, 1, w as u32);
    tag(257, 4, 1, h as u32);
    tag(258, 3, 1, 16);
    tag(259, 3, 1, 1);
    tag(262, 3, 1, 32803);
    tag(271, 2, 4, u32::from_le_bytes(*b"Ours"));
    tag(272, 2, 4, u32::from_le_bytes(*b"One\0"));
    tag(273, 4, 1, raw_at);
    tag(274, 3, 1, held.into());
    tag(277, 3, 1, 1);
    tag(278, 4, 1, h as u32);
    tag(279, 4, 1, raw.len() as u32);
    tag(284, 3, 1, 1);
    tag(33421, 3, 2, 0x0002_0002);
    tag(33422, 1, 4, u32::from_le_bytes([0, 1, 1, 2]));
    tag(50706, 1, 4, u32::from_le_bytes([1, 4, 0, 0]));
    tag(50707, 1, 4, u32::from_le_bytes([1, 1, 0, 0]));
    tag(50708, 2, 4, u32::from_le_bytes(*b"One\0"));
    tag(50710, 1, 3, u32::from_le_bytes([0, 1, 2, 0]));
    tag(50711, 3, 1, 1);
    tag(50717, 4, 1, 51_200);
    tag(50721, 10, 9, matrix_at);
    tag(50728, 5, 3, neutral_at);
    tag(50778, 3, 1, 21);
    b.extend([0; 4]);
    b.extend(matrix);
    b.extend(neutral);
    b.extend(raw);
    b
}

#[test]
fn every_kind_is_read() {
    let mut lost = Vec::new();
    for (name, kind, bytes) in samples() {
        let file = name;
        // The name does not have to help, but for the one kind that has no mark.
        let name = if kind == Kind::Targa { name } else { "a" };
        match of(&bytes, name) {
            Ok(p) if p.head.kind == kind && p.head.full == [W as u32, H as u32] && is_like(&p, CORNERS) => {
                assert!(!p.head.cut && !p.head.moves && p.head.pages == 1, "{kind:?}: {:?}", p.head);
            }
            Ok(p) => lost.push(format!("{file}: {:?} {:?}", p.head, seen(&p))),
            Err(why) => lost.push(format!("{file}: {why:?}")),
        }
    }
    assert!(lost.is_empty(), "{}", lost.join("\n"));
}

/// The end is missing, or a part in the middle is wrong. It must say so or show what is left, and never fall or hang.
#[test]
fn damaged_ones_end_well() {
    let mut kinds = 0;
    let begun = std::time::Instant::now();
    for (name, kind, bytes) in samples() {
        kinds += 1;
        let long = bytes.len();
        for part in [1, 4, 12, 20, 40, long / 4, long / 2, long * 9 / 10, long - 1] {
            let _ = of(&bytes[..part.min(long)], name);
        }
        for step in 0..12 {
            let mut wrong = bytes.clone();
            let at = (long - 1) * step / 11;
            wrong[at] ^= 0xFF;
            let to = (at + 6).min(long);
            wrong[at..to].fill(0xFF);
            let _ = of(&wrong, name);
        }
        let one = begun.elapsed();
        assert!(one < std::time::Duration::from_secs(60), "{kind:?} takes too long");
    }
    assert_eq!(kinds, 20);
    // Of one that did not arrive whole, the upper part is shown.
    let jpg = still(c"mjpeg", "yuvj444p", (&fields(960, 640, CORNERS), 960, 640)).unwrap();
    let half = of(&jpg[..jpg.len() * 7 / 10], "a.jpg").unwrap();
    assert_eq!(half.head.full, [960, 640]);
    assert!(half.pixels[0] > 200 && half.pixels[1] < 50);
}

#[test]
fn a_camera_can_be_held_any_way() {
    let rgba = fields(W, H, CORNERS);
    let jpg = still(c"mjpeg", "yuvj444p", (&rgba, W, H)).unwrap();
    // Where red, green, blue and white of the file are seen.
    let (r, g, b, w) = (RED, GREEN, BLUE, WHITE);
    for (held, colours) in [(1, [r, g, b, w]), (2, [g, r, w, b]), (3, [w, b, g, r]), (4, [b, w, r, g]), (5, [r, b, g, w]), (6, [b, r, w, g]), (7, [w, g, b, r]), (8, [g, w, r, b])] {
        let p = of(&shot::tests::with_block(&jpg, held), "a.jpg").unwrap();
        let size = if held >= 5 { [H as u32, W as u32] } else { [W as u32, H as u32] };
        assert_eq!((p.head.size, p.head.full), (size, size), "{held}");
        assert!(is_like(&p, colours), "{held}: {:?}", seen(&p));
        assert_eq!(p.head.shot.camera, "Canon X1");
    }
}

#[test]
fn what_shines_through_does() {
    let half = [255, 0, 0, 128];
    let rgba = fields(W, H, [half, [0; 4], BLUE, WHITE]);
    // Lessened by how much shines through.
    let wanted = [[128, 0, 0, 128], [0; 4], BLUE, WHITE];
    let all = [("a.png", c"png", "rgba"), ("a.webp", c"libwebp", "bgra"), ("a.jxl", c"libjxl", "rgba"), ("a.qoi", c"qoi", "rgba"), ("a.tga", c"targa", "bgra"), ("a.tif", c"tiff", "rgba")];
    for (name, encoder, format) in all {
        let p = of(&still(encoder, format, (&rgba, W, H)).unwrap(), name).unwrap();
        assert!(!p.head.opaque && is_like(&p, wanted), "{name}: {:?} {:?}", p.head, seen(&p));
    }
    let p = of(&dds(&rgba), "a.dds").unwrap();
    assert!(!p.head.opaque && is_like(&p, wanted), "{:?}", seen(&p));
}

#[test]
fn icons_give_their_largest() {
    let icon = std::fs::read("assets/logo.ico").unwrap();
    let p = of(&icon, "a.ico").unwrap();
    assert_eq!((p.head.full, p.head.pages, p.head.kind), ([256, 256], 9, Kind::Icon));
    let small = with_shell(|| read(&Arc::new(icon), "a.ico", Some(0), 0)).unwrap();
    assert_eq!(small.head.full, [16, 16]);
}

/// Through the encoders of Windows: several pages, and kinds that FFmpeg cannot write.
fn by_windows(file: &Path, container: &GUID, pages: &[&[u8]]) -> windows::core::Result<()> {
    unsafe {
        let factory = factory()?;
        let stream = factory.CreateStream()?;
        stream.InitializeFromFilename(&windows::core::HSTRING::from(file), windows::Win32::Foundation::GENERIC_WRITE.0)?;
        let encoder = factory.CreateEncoder(container, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        for page in pages {
            let mut frame = None;
            encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
            let frame: IWICBitmapFrameEncode = frame.unwrap();
            frame.Initialize(None)?;
            frame.SetSize(W as u32, H as u32)?;
            let from = factory.CreateBitmapFromMemory(W as u32, H as u32, &GUID_WICPixelFormat32bppRGBA, W as u32 * 4, page)?;
            let plain = factory.CreateFormatConverter()?;
            let mut format = GUID_WICPixelFormat24bppBGR;
            frame.SetPixelFormat(&mut format)?;
            plain.Initialize(&from, &format, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
            frame.WriteSource(&plain, std::ptr::null())?;
            frame.Commit()?;
        }
        encoder.Commit()
    }
}

#[test]
fn pages_and_kinds_of_windows() {
    let folder = Scratch::new("viewer kinds");
    let (one, two) = (fields(W, H, CORNERS), fields(W, H, [WHITE, BLUE, GREEN, RED]));
    with_shell(|| {
        let tiff = folder.join("a.tif");
        by_windows(&tiff, &GUID_ContainerFormatTiff, &[&one, &two]).unwrap();
        let bytes = Arc::new(std::fs::read(&tiff).unwrap());
        let first = read(&bytes, "a.tif", None, 0).unwrap();
        let second = read(&bytes, "a.tif", Some(1), 0).unwrap();
        assert_eq!((first.head.page, first.head.pages, second.head.page), (0, 2, 1));
        assert!(is_like(&first, CORNERS) && is_like(&second, [WHITE, BLUE, GREEN, RED]));
        let jxr = folder.join("a.jxr");
        by_windows(&jxr, &GUID_ContainerFormatWmp, &[&one]).unwrap();
        let p = of(&std::fs::read(&jxr).unwrap(), "a").unwrap();
        assert!(p.head.kind == Kind::JpegXr && is_like(&p, CORNERS), "{:?} {:?}", p.head, seen(&p));
        // Only where the add-ons of Windows are.
        let heic = folder.join("a.heic");
        match by_windows(&heic, &GUID_ContainerFormatHeif, &[&one]) {
            Ok(()) => {
                let p = of(&std::fs::read(&heic).unwrap(), "a").unwrap();
                assert!(p.head.kind == Kind::Heif && is_like(&p, CORNERS), "{:?} {:?}", p.head, seen(&p));
                println!("HEIC was read");
            }
            Err(e) => println!("no HEIC could be made: {e}"),
        }
    });
}

#[test]
fn raw_files_of_cameras() {
    let rgba = fields(1920, 1280, CORNERS);
    let jpg = still(c"mjpeg", "yuvj420p", (&rgba, 1920, 1280)).unwrap();
    // A large JPG inside is taken, turned as the file around it says.
    let file = [shot::tests::block(6), vec![0; 100], jpg].concat();
    let p = of(&file, "a.nef").unwrap();
    assert!(p.head.of_camera && p.head.full == [1280, 1920] && p.head.kind == Kind::Raw, "{:?}", p.head);
    assert!(is_like(&p, [BLUE, RED, WHITE, GREEN]), "{:?}", seen(&p));
    // Without one, the add-on of Windows makes a picture of what the sensor saw.
    match of(&dng(640, 480, 1), "a.dng") {
        Ok(p) => {
            println!("DNG: {:?} {:?}", p.head, seen(&p));
            assert!(!p.head.of_camera && is_brightest(&p, [0, 1, 2]));
            let p = of(&dng(640, 480, 6), "a.dng").unwrap();
            println!("DNG, held upright: {:?} {:?}", p.head, seen(&p));
            assert!(p.head.full[1] > p.head.full[0] && is_brightest(&p, [2, 0, 3]), "it is turned once");
        }
        Err(why) => println!("no RAW was read: {why:?}"),
    }
}

/// Which colour is strongest in the first three fields. White has none.
fn is_brightest(p: &Picture, wanted: [usize; 3]) -> bool {
    seen(p).iter().zip(wanted).all(|(c, w)| if w == 3 { c[0].abs_diff(c[1]) < 60 } else { (0..3).all(|n| n == w || c[w] > c[n]) })
}

/// A profile in which red and green have changed places. Whoever heeds it shows them so.
fn odd_profile() -> Vec<u8> {
    let fixed = |n: f64| ((n * 65536.0).round() as i32).to_be_bytes();
    let xyz = |v: [f64; 3]| [b"XYZ \0\0\0\0".to_vec(), v.iter().flat_map(|n| fixed(*n)).collect()].concat();
    let (red, green, blue) = ([0.4361, 0.2225, 0.0139], [0.3851, 0.7169, 0.0971], [0.1431, 0.0606, 0.7141]);
    let curve = [&b"curv\0\0\0\0\0\0\0\x01"[..], &[2, 51, 0, 0]].concat();
    let desc = [&b"desc\0\0\0\0\0\0\0\x04odd\0"[..], &[0; 78]].concat();
    let parts: Vec<(&[u8; 4], Vec<u8>)> = vec![
        (b"desc", desc),
        (b"cprt", b"text\0\0\0\0none\0\0\0\0".to_vec()),
        (b"wtpt", xyz([0.9642, 1.0, 0.8249])),
        (b"rXYZ", xyz(green)),
        (b"gXYZ", xyz(red)),
        (b"bXYZ", xyz(blue)),
        (b"rTRC", curve.clone()),
        (b"gTRC", curve.clone()),
        (b"bTRC", curve),
    ];
    let mut table = (parts.len() as u32).to_be_bytes().to_vec();
    let mut data = Vec::new();
    let from = 128 + 4 + parts.len() * 12;
    for (name, part) in parts {
        table.extend(name);
        table.extend(((from + data.len()) as u32).to_be_bytes());
        table.extend((part.len() as u32).to_be_bytes());
        data.extend(part);
        data.resize(data.len().next_multiple_of(4), 0);
    }
    let mut head = vec![0; 128];
    head[..4].copy_from_slice(&((from + data.len()) as u32).to_be_bytes());
    head[8] = 2;
    head[12..24].copy_from_slice(b"mntrRGB XYZ ");
    head[36..40].copy_from_slice(b"acsp");
    for (at, n) in [(68, 0.9642), (72, 1.0), (76, 0.8249)] {
        head[at..at + 4].copy_from_slice(&fixed(n));
    }
    [head, table, data].concat()
}

#[test]
fn the_colour_profile_is_heeded() {
    let rgba = fields(W, H, CORNERS);
    let wanted = [GREEN, RED, BLUE, WHITE];
    let png = |profile: Option<Vec<u8>>| {
        let mut info = png::Info::with_size(W as u32, H as u32);
        (info.color_type, info.bit_depth, info.icc_profile) = (png::ColorType::Rgba, png::BitDepth::Eight, profile.map(Into::into));
        let mut out = Vec::new();
        png::Encoder::with_info(&mut out, info).unwrap().write_header().unwrap().write_image_data(&rgba).unwrap();
        out
    };
    assert!(is_like(&of(&png(None), "a.png").unwrap(), CORNERS));
    let bytes = png(Some(odd_profile()));
    let p = of(&bytes, "a.png").unwrap();
    assert!(is_like(&p, wanted), "through Windows: {:?}", seen(&p));
    let p = with_shell(|| through_ffmpeg(&Arc::new(bytes), Kind::Png, 0)).unwrap();
    assert_eq!(p.pixels[..3].iter().map(|c| *c > 128).collect::<Vec<_>>(), [false, true, false], "through FFmpeg");
    let jpg = still(c"mjpeg", "yuvj444p", (&rgba, W, H)).unwrap();
    let profile = odd_profile();
    let mut with = jpg[..2].to_vec();
    with.extend([0xFF, 0xE2]);
    with.extend((profile.len() as u16 + 16).to_be_bytes());
    with.extend(b"ICC_PROFILE\0\x01\x01");
    with.extend(profile);
    with.extend(&jpg[2..]);
    let p = of(&with, "a.jpg").unwrap();
    assert!(is_like(&p, wanted), "{:?}", seen(&p));
}

#[test]
fn some_move() {
    let folder = Scratch::new("viewer moves");
    let (one, two) = (fields(W, H, CORNERS), fields(W, H, [WHITE, BLUE, GREEN, RED]));
    let pictures = [(&one[..], W, H), (&two[..], W, H)];
    let all = [
        ("a.gif", c"gif", c"gif", "rgb8", Kind::Gif),
        ("a.png", c"apng", c"apng", "rgb24", Kind::Png),
        ("a.webp", c"webp", c"libwebp_anim", "bgra", Kind::WebP),
        ("a.avif", c"avif", c"libaom-av1", "yuv444p", Kind::Avif),
    ];
    for (name, muxer, encoder, format, kind) in all {
        let file = folder.join(name);
        assert!(moving(&file.to_string_lossy(), muxer, encoder, format, &pictures), "{name} cannot be made");
        let bytes = Arc::new(std::fs::read(&file).unwrap());
        let first = of(&bytes, "a").unwrap();
        assert!(first.head.kind == kind && first.head.moves && is_like(&first, CORNERS), "{name}: {:?} {:?}", first.head, seen(&first));
        let mut shown = Vec::new();
        with_shell(|| play(&bytes, "a", 48, |size, pixels, wait| {
            assert_eq!(size, [48, 32], "{name}");
            shown.push((pixels[(8 * 48 + 12) * 4 + 1] > 128, wait));
            shown.len() < 5
        })).unwrap();
        assert_eq!(shown.iter().map(|s| s.0).collect::<Vec<_>>(), [false, true, false, true, false], "{name} goes round");
        assert!(shown.iter().all(|s| (0.05..0.2).contains(&s.1)), "{name}: {shown:?}");
        // One picture alone does not.
        let still = folder.join(format!("still {name}"));
        assert!(moving(&still.to_string_lossy(), muxer, encoder, format, &pictures[..1]));
        let p = of(&std::fs::read(&still).unwrap(), "a").unwrap();
        assert!(!p.head.moves && is_like(&p, CORNERS), "{name} alone: {:?} {:?}", p.head, seen(&p));
    }
}

#[test]
fn drawings_stay_sharp_and_alone() {
    let of = |text: &str, most| with_shell(|| read(&Arc::new(text.as_bytes().to_vec()), "a.svg", None, most));
    let large = of(SVG, 960).unwrap();
    assert_eq!((large.head.full, large.head.size), ([96, 64], [960, 640]));
    assert!(is_like(&large, CORNERS));
    let words = r#"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="50"><text x="5" y="35" font-size="30">Words سلام</text></svg>"#;
    let dark = |p: &Picture, from: usize, to: usize| p.pixels.chunks_exact(4).enumerate().filter(|(n, c)| (from..to).contains(&(n % 200)) && c[3] > 128).count();
    let p = of(words, 0).unwrap();
    assert!(dark(&p, 0, 100) > 200 && dark(&p, 105, 200) > 60, "letters are drawn");
    // Files beside it are not looked at, though they are there.
    let beside = std::path::absolute("assets/browser/icon128.png").unwrap().to_string_lossy().replace('\\', "/");
    let outside = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64"><image href="{beside}" width="64" height="64"/><image href="file:///{beside}" width="64" height="64"/></svg>"#);
    let p = of(&outside, 0).unwrap();
    assert!(p.pixels.iter().all(|b| *b == 0));
    // What is inside of it is.
    let inside = r#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><image width="8" height="8" href="data:image/svg+xml;utf8,&lt;svg xmlns='http://www.w3.org/2000/svg' width='8' height='8'>&lt;path fill='red' d='M0 0h8v8h-8z'/>&lt;/svg>"/></svg>"#;
    assert_eq!(of(inside, 0).unwrap().pixels[..4], RED);
    // Words that stand for ten others each, nine deep.
    let mut bomb = String::from("<!DOCTYPE svg [<!ENTITY a0 'aaaaaaaaaa'>");
    (1..10).for_each(|n| bomb += &format!("<!ENTITY a{n} '{}'>", format!("&a{};", n - 1).repeat(10)));
    bomb += "]><svg xmlns='http://www.w3.org/2000/svg' width='9' height='9'><text>&a9;</text></svg>";
    assert!(of(&bomb, 0).is_err());
    assert!(of("<svg xmlns='http://www.w3.org/2000/svg' width='0' height='5'/>", 0).is_err());
}

#[test]
fn a_tga_begins_where_it_says() {
    let point = |c: [u8; 4]| [c[2], c[1], c[0]];
    let (r, g, b, w) = (point(RED), point(GREEN), point(BLUE), point(WHITE));
    // Two by two points, with the first at the lower left, the lower right, the upper left and the upper right.
    for (marks, order) in [(0u8, [b, w, r, g]), (16, [w, b, g, r]), (32, [r, g, b, w]), (48, [g, r, w, b])] {
        let mut file = vec![0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 2, 0, 24, marks];
        file.extend(order.concat());
        let p = of(&file, "a.tga").unwrap();
        assert_eq!(p.pixels, [RED, GREEN, BLUE, WHITE].concat(), "{marks}");
        assert!(p.head.opaque && !p.head.cut);
        assert!(of(&file[..file.len() - 4], "a.tga").unwrap().head.cut);
    }
    // With a table of colours, packed.
    let mut file = vec![0, 1, 9, 0, 0, 2, 0, 24, 0, 0, 0, 0, 3, 0, 2, 0, 8, 32];
    file.extend([r, b].concat());
    file.extend([0x82, 0, 0x02, 1, 0, 1]);
    assert_eq!(of(&file, "a.tga").unwrap().pixels, [RED, RED, RED, BLUE, RED, BLUE].concat());
}

#[test]
fn sizes_fit() {
    assert_eq!(fit([4000, 3000], 1000), [1000, 750]);
    assert_eq!(fit([4000, 3000], 0), [4000, 3000]);
    assert_eq!(fit([100, 50], 1000), [100, 50], "it is not made larger");
    assert_eq!(fit([100_000, 1], 100), [100, 1]);
    let [w, h] = fit([20_000, 10_000], 0).map(u64::from);
    assert!(w * h <= MOST_SHOWN + 20_000 && w * h > MOST_SHOWN * 9 / 10 && w.abs_diff(h * 2) < 3);
    assert_eq!(check([30_000, 30_000]), Err(Trouble::TooLarge));
}

/// Files for the picture tour, into the folder `TOOLBOX_PICTURES`.
#[test]
#[ignore = "writes files, only needed for the picture tour"]
fn write_samples() {
    let folder = std::path::PathBuf::from(std::env::var("TOOLBOX_PICTURES").unwrap());
    let to = |name: &str, bytes: &[u8]| std::fs::write(folder.join(name), bytes).unwrap();
    let ball = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 200"><defs><radialGradient id="a"><stop offset="0" stop-color="#ffd75e"/><stop offset="1" stop-color="#e8590c" stop-opacity="0.35"/></radialGradient></defs><circle cx="100" cy="100" r="90" fill="url(#a)"/><text x="100" y="112" font-size="34" text-anchor="middle">Sun خورشید</text></svg>"##;
    to("20 Drawing.svg", ball.as_bytes());
    let ball = with_shell(|| read(&Arc::new(ball.as_bytes().to_vec()), "a.svg", None, 640)).unwrap();
    let [w, h] = ball.head.size.map(|n| n as usize);
    let rgba: Vec<u8> = ball.pixels.chunks_exact(4).flat_map(|p| eframe::egui::Color32::from_rgba_premultiplied(p[0], p[1], p[2], p[3]).to_srgba_unmultiplied()).collect();
    to("30 See-through.webp", &still(c"libwebp", "bgra", (&rgba, w, h)).unwrap());
    to("40 Light.exr", &still(c"exr", "gbrpf32le", (&rgba, w, h)).unwrap());
    to("50 Small.qoi", &still(c"qoi", "rgba", (&fields(24, 24, CORNERS), 24, 24)).unwrap());
    let frames: Vec<Vec<u8>> = (0..12).map(|n| fields(320, 200, std::array::from_fn(|c| CORNERS[(c + n) % 4]))).collect();
    let frames: Vec<_> = frames.iter().map(|f| (&f[..], 320, 200)).collect();
    assert!(moving(&folder.join("60 Moving.gif").to_string_lossy(), c"gif", c"gif", "rgb8", &frames));
    let pages = [fields(W, H, CORNERS), fields(W, H, [WHITE, BLUE, GREEN, RED])];
    with_shell(|| by_windows(&folder.join("70 Two pages.tif"), &GUID_ContainerFormatTiff, &[&pages[0], &pages[1]])).unwrap();
    to("12 Book.pdf", &crate::viewer::pdf::tests::sample());
    to("15 Locked.pdf", &crate::viewer::pdf::tests::locked("secret"));
    to("80 Damaged.png", b"\x89PNG\r\n\x1a\nno picture at all");
    let photo = still(c"mjpeg", "yuvj420p", (&fields(1200, 800, CORNERS), 1200, 800)).unwrap();
    to("90 Held upright.jpg", &shot::tests::with_block(&photo, 6));
}

/// How long a photo takes and how much a very large one: `TOOLBOX_PICTURE`, or one that is made here.
#[test]
#[ignore = "measures"]
fn how_fast_it_is() {
    use super::super::worker::{once, prepare, tests::wish};
    let folder = Scratch::new("viewer runs");
    let photo = std::env::var("TOOLBOX_PICTURE").map(Into::into).unwrap_or_else(|_| {
        // Twelve million points, with something to do in each.
        let rgba: Vec<u8> = (0..4000u32 * 3000).flat_map(|n| [(n * 7 % 251) as u8, (n / 4000 % 256) as u8, (n % 4000 / 16) as u8, 255]).collect();
        let file = folder.join("photo.jpg");
        std::fs::write(&file, still(c"mjpeg", "yuvj420p", (&rgba, 4000, 3000)).unwrap()).unwrap();
        file
    });
    for (what, most, waits) in [("alone", 1536, false), ("with one that waits", 1536, true), ("all of it", 0, true)] {
        if waits {
            prepare();
            std::thread::sleep(std::time::Duration::from_millis(900));
        }
        let begun = std::time::Instant::now();
        let (head, _) = once(&wish(&photo, most), false).unwrap();
        println!("{what}: {:?} for {:?} of {:?}", begun.elapsed(), head.size, head.full);
    }
    // Two hundred million points in a file that is small.
    let file = folder.join("large.png");
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(&file).unwrap()), 20_000, 10_000);
    encoder.set_color(png::ColorType::Rgb);
    let mut writer = encoder.write_header().unwrap();
    let mut to = writer.stream_writer().unwrap();
    (0..10_000u32).for_each(|y| std::io::Write::write_all(&mut to, &vec![(y / 40) as u8; 60_000]).unwrap());
    to.finish().unwrap();
    for most in [1536, 0] {
        let begun = std::time::Instant::now();
        println!("200 million points, {most}: {:?} after {:?}", once(&wish(&file, most), false).map(|r| r.0.size), begun.elapsed());
    }
}

/// The codecs of Windows for phones and cameras are add-ons of their own, which could want more rights than the process has that reads.
#[test]
fn what_windows_reads_it_reads_with_few_rights() {
    use super::super::worker::{once, tests::wish};
    let folder = Scratch::new("viewer rights");
    let _ = with_shell(|| by_windows(&folder.join("a.heic"), &GUID_ContainerFormatHeif, &[&fields(W, H, CORNERS)]));
    std::fs::write(folder.join("a.dng"), dng(640, 480, 1)).unwrap();
    for name in ["a.heic", "a.dng"] {
        let Ok(bytes) = std::fs::read(folder.join(name)) else { continue };
        let here = with_shell(|| read(&Arc::new(bytes), name, None, 0));
        let there = once(&wish(&folder.join(name), 0), false);
        println!("{name}: {:?} {:?}", here.as_ref().map(|p| p.head.full), there.as_ref().map(|p| p.0.full));
        assert_eq!(here.is_ok(), there.is_ok(), "{name}");
    }
}
