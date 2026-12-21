//! What a file is. What is in it decides, and its name only helps where that says nothing.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Kind {
    Jpeg,
    Png,
    Gif,
    WebP,
    Bmp,
    Tiff,
    Icon,
    Avif,
    Heif,
    JpegXl,
    Jpeg2000,
    JpegXr,
    Photoshop,
    Targa,
    Dds,
    Exr,
    Hdr,
    Qoi,
    Pcx,
    Pnm,
    Pfm,
    /// Others that FFmpeg knows, all of them old.
    Old,
    Raw,
    Svg,
    Pdf,
}

/// The endings of pictures.
pub const PICTURES: [&str; 47] = [
    "jpg", "jpeg", "jpe", "jfif", "png", "apng", "gif", "webp", "bmp", "dib", "tif", "tiff", "ico", "cur", "avif", "heic", "heif", "hif", "jxl", "jp2", "j2k", "j2c", "jpc", "jpf", "jpx", "jxr", "wdp", "hdp", "psd", "tga",
    "dds", "exr", "hdr", "qoi", "pcx", "pnm", "pbm", "pgm", "ppm", "pam", "pfm", "sgi", "ras", "xbm", "xpm", "svg", "svgz",
];

/// The same of cameras that keep what the sensor saw.
pub const RAWS: [&str; 26] = [
    "cr2", "cr3", "crw", "nef", "nrw", "arw", "srf", "sr2", "dng", "raf", "orf", "rw2", "rwl", "pef", "srw", "x3f", "erf", "mrw", "3fr", "fff", "iiq", "mos", "mef", "dcr", "kdc", "gpr",
];

/// Pages to read. Drawings of Illustrator hold a PDF, unless they are very old.
pub const PAPERS: [&str; 2] = ["pdf", "ai"];

/// What programs and people write as plain text. Others are shown too when they turn out to be text.
pub const TEXTS: &[&str] = &[
    "txt", "text", "log", "nfo", "diz", "asc", "ans", "ini", "cfg", "conf", "config", "cnf", "properties", "prefs", "env", "editorconfig", "gitignore", "gitattributes", "gitmodules", "dockerignore", "npmrc", "reg", "inf", "url", "desktop",
    "service", "sfv", "md5", "sha1", "sha256", "sha512", "md", "markdown", "mdown", "mkd", "mdx", "rst", "adoc", "org", "tex", "bib", "json", "jsonc", "json5", "jsonl", "ndjson", "geojson", "webmanifest", "map", "ipynb", "xml", "xsd", "xsl",
    "xslt", "xaml", "resx", "csproj", "vbproj", "vcxproj", "props", "targets", "sln", "slnx", "plist", "rss", "atom", "opml", "gpx", "kml", "yml", "yaml", "toml", "lock", "csv", "tsv", "tab", "srt", "vtt", "ass", "ssa", "lrc", "sub", "m3u",
    "m3u8", "pls", "cue", "html", "htm", "xhtml", "xht", "shtml", "css", "scss", "sass", "less", "js", "mjs", "cjs", "jsx", "tsx", "cts", "vue", "svelte", "astro", "rs", "py", "pyw", "pyi", "c", "h", "cc", "cpp", "cxx", "hh", "hpp", "hxx", "ino",
    "cs", "csx", "vb", "fs", "fsx", "java", "kt", "kts", "scala", "groovy", "gradle", "go", "swift", "dart", "m", "mm", "rb", "php", "pl", "pm", "lua", "r", "jl", "hs", "ml", "clj", "ex", "exs", "erl", "zig", "nim", "pas", "asm", "s",
    "sh", "bash", "zsh", "fish", "bat", "cmd", "ps1", "psm1", "psd1", "vbs", "ahk", "sql", "graphql", "gql", "proto", "tf", "cmake", "mk", "diff", "patch",
];

/// Office files: letters, tables and slides.
pub const LETTERS: [&str; 9] = ["docx", "docm", "dotx", "dotm", "doc", "dot", "odt", "ott", "rtf"];
pub const BOOKS: [&str; 8] = ["xlsx", "xlsm", "xltx", "xltm", "xlsb", "xls", "ods", "ots"];
pub const SLIDES: [&str; 11] = ["pptx", "pptm", "ppsx", "ppsm", "potx", "potm", "ppt", "pps", "pot", "odp", "otp"];

/// Databases of SQLite.
pub const BASES: [&str; 5] = ["db", "db3", "sqlite", "sqlite3", "s3db"];

/// Things in three dimensions.
pub const MODELS: [&str; 6] = ["stl", "obj", "glb", "gltf", "ply", "3mf"];

/// Books to read. Those of Kindle may have copy protection, which only shows when they are opened.
pub const NOVELS: [&str; 8] = ["epub", "kepub", "fb2", "fbz", "mobi", "azw", "azw3", "prc"];

/// Archives with one picture for each page.
pub const COMICS: [&str; 4] = ["cbz", "cbr", "cb7", "cbt"];

/// Pages of the web. Browsers save one with all that belongs to it in one file, too.
pub const SITES: [&str; 5] = ["html", "htm", "xhtml", "xht", "shtml"];
pub const ARCHIVED: [&str; 2] = ["mhtml", "mht"];
pub const MAILS: [&str; 2] = ["eml", "msg"];

/// Letters for other programs to write with.
pub const FONTS: [&str; 6] = ["ttf", "otf", "ttc", "otc", "woff", "woff2"];

/// Names without an ending that are known all the same.
const NAMES: [&str; 14] = ["readme", "license", "licence", "copying", "authors", "changelog", "changes", "notice", "todo", "makefile", "dockerfile", "gemfile", "rakefile", "hosts"];

/// The end of a name, in small letters.
pub fn ending(name: &str) -> String {
    name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default()
}

/// By the name alone, for lists, where no file is opened.
pub fn is_picture(name: &str) -> bool {
    let end = ending(name);
    PICTURES.contains(&end.as_str()) || RAWS.contains(&end.as_str())
}

/// What has pages: a PDF, or a comic.
pub fn is_paper(name: &str) -> bool {
    PAPERS.contains(&ending(name).as_str()) || is_comic(name)
}

pub fn is_comic(name: &str) -> bool {
    COMICS.contains(&ending(name).as_str())
}

pub fn is_novel(name: &str) -> bool {
    NOVELS.contains(&ending(name).as_str()) || name.to_lowercase().ends_with(".fb2.zip")
}

/// By the name alone. The ending of some code is that of films too, and there a film is meant.
pub fn is_text(name: &str) -> bool {
    let end = ending(name);
    if crate::media::library::is_media(name) {
        return false;
    }
    if end.is_empty() { NAMES.contains(&name.to_lowercase().as_str()) } else { TEXTS.contains(&end.as_str()) }
}

pub fn is_table(name: &str) -> bool {
    ["csv", "tsv", "tab"].contains(&ending(name).as_str())
}

pub fn is_markdown(name: &str) -> bool {
    ["md", "markdown", "mdown", "mkd", "mdx"].contains(&ending(name).as_str())
}

/// A table of Excel or the like, by its name.
pub fn is_book(name: &str) -> bool {
    BOOKS.contains(&ending(name).as_str())
}

pub fn is_office(name: &str) -> bool {
    let end = ending(name);
    LETTERS.contains(&end.as_str()) || BOOKS.contains(&end.as_str()) || SLIDES.contains(&end.as_str())
}

pub fn is_site(name: &str) -> bool {
    SITES.contains(&ending(name).as_str())
}

pub fn is_web_archive(name: &str) -> bool {
    ARCHIVED.contains(&ending(name).as_str())
}

pub fn is_mail(name: &str) -> bool {
    MAILS.contains(&ending(name).as_str())
}

pub fn is_font(name: &str) -> bool {
    FONTS.contains(&ending(name).as_str())
}

pub fn is_model(name: &str) -> bool {
    MODELS.contains(&ending(name).as_str())
}

pub fn is_base(name: &str) -> bool {
    BASES.contains(&ending(name).as_str())
}

/// What people write in, and what mostly has another program that it is opened with.
pub fn is_written(name: &str) -> bool {
    is_text(name) || is_office(name) || is_novel(name) || is_web_archive(name) || is_mail(name) || is_font(name) || is_base(name) || is_model(name)
}

/// Whatever the Viewer opens.
pub fn is_shown(name: &str) -> bool {
    is_picture(name) || is_paper(name) || is_written(name)
}

/// The Viewer is what somebody wants for it who hands it to the whole program. Lists of songs are texts, but are played.
pub fn is_for_viewer(name: &str) -> bool {
    is_shown(name) && !crate::media::library::is_playlist(name)
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Jpeg => "JPG",
            Self::Png => "PNG",
            Self::Gif => "GIF",
            Self::WebP => "WebP",
            Self::Bmp => "BMP",
            Self::Tiff => "TIFF",
            Self::Icon => "Icon",
            Self::Avif => "AVIF",
            Self::Heif => "HEIC",
            Self::JpegXl => "JPEG XL",
            Self::Jpeg2000 => "JPEG 2000",
            Self::JpegXr => "JPEG XR",
            Self::Photoshop => "PSD",
            Self::Targa => "TGA",
            Self::Dds => "DDS",
            Self::Exr => "EXR",
            Self::Hdr => "HDR",
            Self::Qoi => "QOI",
            Self::Pcx => "PCX",
            Self::Pnm => "PNM",
            Self::Pfm => "PFM",
            Self::Old => "Picture",
            Self::Raw => "Camera RAW",
            Self::Svg => "Drawing (SVG)",
            Self::Pdf => "PDF",
        }
    }

    /// `None` when it is none of these.
    pub fn of(bytes: &[u8], name: &str) -> Option<Self> {
        let end = ending(name);
        let raw = RAWS.contains(&end.as_str());
        let starts = |with: &[u8]| bytes.starts_with(with);
        let at = |from: usize, what: &[u8]| bytes.get(from..).is_some_and(|b| b.starts_with(what));
        Some(match () {
            _ if starts(b"FUJIFILMCCD-RAW") || starts(b"FOVb") || starts(b"\0MRM") || starts(b"IIU\0") || starts(b"IIRO") || starts(b"IIRS") || starts(b"MMOR") => Self::Raw,
            _ if starts(b"II\x1A\0\0\0HEAPCCDR") => Self::Raw,
            _ if starts(&[0xFF, 0xD8, 0xFF]) => Self::Jpeg,
            // Something else may stand before it.
            _ if memchr::memmem::find(&bytes[..bytes.len().min(1024)], b"%PDF-").is_some() => Self::Pdf,
            _ if starts(b"\x89PNG\r\n\x1A\n") => Self::Png,
            _ if starts(b"GIF87a") || starts(b"GIF89a") => Self::Gif,
            _ if starts(b"RIFF") && at(8, b"WEBP") => Self::WebP,
            // Most cameras keep theirs as a TIFF. That of Canon says so.
            _ if starts(b"II*\0") || starts(b"MM\0*") => if raw || at(8, b"CR") { Self::Raw } else { Self::Tiff },
            // Large ones, with places of 64 bits.
            _ if starts(b"II+\0") || starts(b"MM\0+") => Self::Tiff,
            _ if starts(&[b'I', b'I', 0xBC]) => Self::JpegXr,
            _ if at(4, b"ftyp") => return boxed(bytes),
            _ if starts(&[0xFF, 0x0A]) || at(4, b"JXL \r\n\x87\n") => Self::JpegXl,
            _ if at(4, b"jP  \r\n\x87\n") || starts(&[0xFF, 0x4F, 0xFF, 0x51]) => Self::Jpeg2000,
            _ if starts(b"8BPS") => Self::Photoshop,
            _ if starts(b"DDS ") => Self::Dds,
            _ if starts(&[0x76, 0x2F, 0x31, 0x01]) => Self::Exr,
            _ if starts(b"#?RADIANCE") || starts(b"#?RGBE") => Self::Hdr,
            _ if starts(b"qoif") => Self::Qoi,
            _ if starts(b"BM") && bytes.len() > 26 => Self::Bmp,
            _ if starts(&[0, 0, 1, 0]) || starts(&[0, 0, 2, 0]) && end != "tga" => Self::Icon,
            _ if starts(b"PF") || starts(b"Pf") => if at(2, b"\n") || at(2, b" ") { Self::Pfm } else { return None },
            _ if starts(b"P") && bytes.get(1).is_some_and(|b| (b'1'..=b'7').contains(b)) && bytes.get(2).is_some_and(u8::is_ascii_whitespace) => Self::Pnm,
            _ if starts(&[0x0A]) && bytes.get(1).is_some_and(|b| *b <= 5) && at(2, &[1]) => Self::Pcx,
            _ if starts(&[0x01, 0xDA]) || starts(&[0x59, 0xA6, 0x6A, 0x95]) || starts(b"/* XPM") => Self::Old,
            _ if end == "xbm" && starts(b"#define") => Self::Old,
            _ if is_drawing(bytes) => Self::Svg,
            // Packed, and only the name tells what is in it.
            _ if starts(&[0x1F, 0x8B]) && end == "svgz" => Self::Svg,
            // It has no mark at its start, and the one at its end came later.
            _ if end == "tga" || bytes.len() > 44 && bytes[bytes.len() - 18..].starts_with(b"TRUEVISION-XFILE.") => Self::Targa,
            _ if raw => Self::Raw,
            _ => return None,
        })
    }
}

/// Pictures in the boxes of an MP4: which one is said in the first.
fn boxed(bytes: &[u8]) -> Option<Kind> {
    let long = u32::from_be_bytes(bytes.get(..4)?.try_into().ok()?).clamp(16, 256) as usize;
    let brands: Vec<&[u8]> = bytes.get(8..long.min(bytes.len()))?.chunks_exact(4).collect();
    let has = |names: &[&[u8; 4]]| brands.iter().any(|b| names.iter().any(|n| *b == *n));
    match () {
        _ if has(&[b"crx "]) => Some(Kind::Raw),
        _ if has(&[b"avif", b"avis"]) => Some(Kind::Avif),
        _ if has(&[b"heic", b"heix", b"heim", b"heis", b"hevc", b"hevx", b"mif1", b"msf1"]) => Some(Kind::Heif),
        _ => None,
    }
}

/// An XML whose first element is a drawing. Comments and the like may come before it.
fn is_drawing(bytes: &[u8]) -> bool {
    const FAR: usize = 16 << 10;
    let head = &bytes[..bytes.len().min(FAR)];
    let text = match head {
        [0xFF, 0xFE, rest @ ..] => rest.iter().step_by(2).copied().collect(),
        [0xFE, 0xFF, rest @ ..] => rest.iter().skip(1).step_by(2).copied().collect(),
        [0xEF, 0xBB, 0xBF, rest @ ..] => rest.to_vec(),
        _ => head.to_vec(),
    };
    let mut rest = text.trim_ascii_start();
    let after = |text: &[u8], what: &[u8]| memchr::memmem::find(text, what).map(|n| n + what.len());
    loop {
        let skip = match () {
            _ if rest.starts_with(b"<!--") => after(rest, b"-->"),
            _ if rest.starts_with(b"<?") => after(rest, b"?>"),
            // It may bring words of its own in brackets.
            _ if rest.starts_with(b"<!") => match (after(rest, b"["), after(rest, b">")) {
                (Some(open), Some(close)) if open < close => after(rest, b"]>").or_else(|| after(rest, b"] >")),
                (_, close) => close,
            },
            _ => break,
        };
        let Some(skip) = skip else { return false };
        rest = rest[skip..].trim_ascii_start();
    }
    let Some(name) = rest.strip_prefix(b"<") else { return false };
    let long = name.iter().position(|b| b.is_ascii_whitespace() || matches!(b, b'>' | b'/')).unwrap_or(name.len());
    &name[..long] == b"svg" || name[..long].ends_with(b":svg")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_in_a_file_decides() {
        let of = |bytes: &[u8], name| Kind::of(bytes, name);
        assert_eq!(of(b"\x89PNG\r\n\x1A\n....", "a.jpg"), Some(Kind::Png), "a wrong name does not matter");
        assert_eq!(of(b"II*\0\x08\0\0\0", "a.tif"), Some(Kind::Tiff));
        assert_eq!(of(b"II*\0\x08\0\0\0", "a.NEF"), Some(Kind::Raw));
        assert_eq!(of(b"II*\0\x10\0\0\0CR\x02\0", "a"), Some(Kind::Raw));
        assert_eq!(of(b"\0\0\0\x1Cftypavif\0\0\0\0mif1avifmiaf", "a"), Some(Kind::Avif));
        assert_eq!(of(b"\0\0\0\x18ftypheic\0\0\0\0mif1heic", "a.jpg"), Some(Kind::Heif));
        assert_eq!(of(b"\0\0\0\x18ftypcrx \0\0\0\x01crx isom", "a"), Some(Kind::Raw));
        assert_eq!(of(b"\0\0\0\x18ftypmp42\0\0\0\0isommp42", "film.mp4"), None);
        assert_eq!(of(b"P6 3 2 255\n", "a"), Some(Kind::Pnm));
        assert_eq!(of(b"Paris is a town", "a.txt"), None);
        assert_eq!(of(b"\n\n%PDF-1.7\n", "a.jpg"), Some(Kind::Pdf));
        assert_eq!(of(b"", "a.jpg"), None);
        assert_eq!(of(b"nothing", "a.jpg"), None);
    }

    #[test]
    fn drawings_are_told_from_other_xml() {
        let of = |text: &str| Kind::of(text.as_bytes(), "a") == Some(Kind::Svg);
        assert!(of("<svg xmlns='http://www.w3.org/2000/svg'/>"));
        assert!(of("\u{FEFF}<?xml version='1.0'?>\n<!-- made <by> hand -->\n<!DOCTYPE svg PUBLIC \"-//W3C//DTD SVG 1.1//EN\" [ <!ENTITY a \"b\"> ]>\n<svg:svg/>"));
        assert!(!of("<html><svg/></html>") && !of("<svgs/>") && !of("<!-- <svg> ") && !of("svg"));
        let wide: Vec<u8> = [0xFF, 0xFE].into_iter().chain("<svg/>".encode_utf16().flat_map(u16::to_le_bytes)).collect();
        assert_eq!(Kind::of(&wide, "a"), Some(Kind::Svg));
    }

    #[test]
    fn names_are_enough_for_lists() {
        assert!(is_picture("a.JPG") && is_picture("x.Cr3") && is_picture("a.b.svgz"));
        assert!(is_paper("A.Pdf") && is_shown("a.pdf") && is_shown("a.png") && !is_shown("a.exe"));
        assert!(is_text("A.TXT") && is_text("README") && is_text("Makefile") && is_text(".gitignore") && is_shown("a.rs"));
        // TypeScript and films share an ending.
        assert!(!is_text("a.ts") && !is_text("a.mts") && !is_text("a.svg") && !is_text("a") && !is_text("txt"));
        assert!(is_table("a.CSV") && is_markdown("a.md") && !is_markdown("a.txt"));
        assert!(!is_picture("jpg") && !is_picture("a.pdf") && !is_picture("a.vst"));
    }
}
