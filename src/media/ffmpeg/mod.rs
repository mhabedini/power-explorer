//! FFmpeg: opens the containers and decodes the sound, pictures and subtitles of practically every
//! media file. Its libraries lie in a folder of the program and are loaded when first needed, so
//! the rest of the program works without them.
//!
//! What is here only wraps FFmpeg's own objects, so that each is freed once and used by one thread
//! at a time. [`layout`] is made from FFmpeg's headers.

pub mod layout;
mod encode;
mod gaps;
mod places;
mod source;

use crate::win::wide;
pub use encode::Encoder;
#[cfg(test)]
pub use encode::samples;
pub use layout::*;
pub use gaps::Map;
use gaps::Clock;
use places::{Found, Places};
pub use source::Body;
use source::Source;
use std::fs::File;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, OnceLock};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::core::{PCSTR, PCWSTR};

/// The libraries, each after the ones it needs.
pub const FILES: [&str; 5] = ["avutil-61.dll", "swresample-7.dll", "swscale-10.dll", "avcodec-63.dll", "avformat-63.dll"];
/// The folder beside the program that holds them.
pub const FOLDER: &str = "ffmpeg";

macro_rules! functions {
    ($($file:literal { $(fn $name:ident($($arg:ty),*) $(-> $ret:ty)?;)* })*) => {
        /// The functions of FFmpeg that the player uses.
        // Some only make samples for the tests.
        #[cfg_attr(not(test), allow(dead_code))]
        pub struct Lib { $($(pub $name: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)*)* }

        impl Lib {
            /// `modules` are the loaded [`FILES`].
            unsafe fn find(modules: &[HMODULE]) -> Option<Self> {
                Some(Self { $($($name: unsafe {
                    let at = FILES.iter().position(|f| f.starts_with($file))?;
                    let name = concat!(stringify!($name), "\0");
                    let address = GetProcAddress(modules[at], PCSTR(name.as_ptr()))?;
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "C" fn($($arg),*) $(-> $ret)?>(address)
                },)*)* })
            }
        }
    };
}

functions! {
    "avutil" {
        fn avutil_version() -> u32;
        fn av_log_set_level(c_int);
        fn av_frame_alloc() -> *mut AVFrame;
        fn av_frame_free(*mut *mut AVFrame);
        fn av_frame_get_buffer(*mut AVFrame, c_int) -> c_int;
        fn av_frame_move_ref(*mut AVFrame, *mut AVFrame);
        fn av_frame_get_side_data(*const AVFrame, c_int) -> *const FrameNote;
        fn av_buffer_ref(*mut c_void) -> *mut c_void;
        fn av_buffer_unref(*mut *mut c_void);
        fn av_hwdevice_ctx_create(*mut *mut c_void, c_int, *const c_char, *mut c_void, c_int) -> c_int;
        fn av_hwframe_transfer_data(*mut AVFrame, *const AVFrame, c_int) -> c_int;
        fn av_strerror(c_int, *mut c_char, usize) -> c_int;
        fn av_pix_fmt_desc_get(c_int) -> *const AVPixFmtDescriptor;
        fn av_channel_layout_default(*mut AVChannelLayout, c_int);
        fn av_display_rotation_get(*const i32) -> f64;
        fn av_dict_get(*const c_void, *const c_char, *const AVDictionaryEntry, c_int) -> *const AVDictionaryEntry;
        fn av_dict_set(*mut *mut c_void, *const c_char, *const c_char, c_int) -> c_int;
        fn av_dict_free(*mut *mut c_void);
        fn av_malloc(usize) -> *mut c_void;
        fn av_freep(*mut c_void);
    }
    "swresample" {
        fn swresample_version() -> u32;
        fn swr_alloc_set_opts2(*mut *mut c_void, *const AVChannelLayout, c_int, c_int, *const AVChannelLayout, c_int, c_int, c_int, *mut c_void) -> c_int;
        fn swr_init(*mut c_void) -> c_int;
        fn swr_convert(*mut c_void, *const *mut u8, c_int, *const *const u8, c_int) -> c_int;
        fn swr_get_out_samples(*mut c_void, c_int) -> c_int;
        fn swr_get_delay(*mut c_void, i64) -> i64;
        fn swr_free(*mut *mut c_void);
    }
    "swscale" {
        fn swscale_version() -> u32;
        fn sws_alloc_context() -> *mut c_void;
        fn sws_scale_frame(*mut c_void, *mut AVFrame, *const AVFrame) -> c_int;
        fn sws_free_context(*mut *mut c_void);
    }
    "avcodec" {
        fn avcodec_version() -> u32;
        fn av_packet_alloc() -> *mut AVPacket;
        fn av_packet_free(*mut *mut AVPacket);
        fn av_new_packet(*mut AVPacket, c_int) -> c_int;
        fn av_packet_rescale_ts(*mut AVPacket, AVRational, AVRational);
        fn av_packet_ref(*mut AVPacket, *const AVPacket) -> c_int;
        fn av_packet_side_data_get(*const AVPacketSideData, c_int, c_int) -> *const AVPacketSideData;
        fn av_codec_iterate(*mut *mut c_void) -> *const AVCodec;
        fn av_codec_is_decoder(*const AVCodec) -> c_int;
        fn avcodec_find_decoder(c_int) -> *const AVCodec;
        fn avcodec_find_encoder_by_name(*const c_char) -> *const AVCodec;
        fn avcodec_send_frame(*mut AVCodecContext, *const AVFrame) -> c_int;
        fn avcodec_receive_packet(*mut AVCodecContext, *mut AVPacket) -> c_int;
        fn avcodec_get_hw_config(*const AVCodec, c_int) -> *const AVCodecHWConfig;
        fn avcodec_descriptor_get(c_int) -> *const AVCodecDescriptor;
        fn avcodec_alloc_context3(*const AVCodec) -> *mut AVCodecContext;
        fn avcodec_free_context(*mut *mut AVCodecContext);
        fn avcodec_parameters_alloc() -> *mut AVCodecParameters;
        fn avcodec_parameters_copy(*mut AVCodecParameters, *const AVCodecParameters) -> c_int;
        fn avcodec_parameters_free(*mut *mut AVCodecParameters);
        fn avcodec_parameters_to_context(*mut AVCodecContext, *const AVCodecParameters) -> c_int;
        fn avcodec_parameters_from_context(*mut AVCodecParameters, *const AVCodecContext) -> c_int;
        fn avcodec_open2(*mut AVCodecContext, *const AVCodec, *mut *mut c_void) -> c_int;
        fn avcodec_send_packet(*mut AVCodecContext, *const AVPacket) -> c_int;
        fn avcodec_receive_frame(*mut AVCodecContext, *mut AVFrame) -> c_int;
        fn avcodec_flush_buffers(*mut AVCodecContext);
        fn avcodec_decode_subtitle2(*mut AVCodecContext, *mut AVSubtitle, *mut c_int, *const AVPacket) -> c_int;
        fn avsubtitle_free(*mut AVSubtitle);
    }
    "avformat" {
        fn avformat_version() -> u32;
        fn avformat_alloc_context() -> *mut AVFormatContext;
        fn avformat_open_input(*mut *mut AVFormatContext, *const c_char, *const c_void, *mut *mut c_void) -> c_int;
        fn avformat_find_stream_info(*mut AVFormatContext, *mut *mut c_void) -> c_int;
        fn avformat_close_input(*mut *mut AVFormatContext);
        fn av_find_input_format(*const c_char) -> *const c_void;
        fn avformat_alloc_output_context2(*mut *mut AVFormatContext, *const c_void, *const c_char, *const c_char) -> c_int;
        fn avformat_new_stream(*mut AVFormatContext, *const c_void) -> *mut AVStream;
        fn avformat_write_header(*mut AVFormatContext, *mut *mut c_void) -> c_int;
        fn av_interleaved_write_frame(*mut AVFormatContext, *mut AVPacket) -> c_int;
        fn av_write_trailer(*mut AVFormatContext) -> c_int;
        fn avformat_free_context(*mut AVFormatContext);
        fn avio_open(*mut *mut AVIOContext, *const c_char, c_int) -> c_int;
        fn avio_closep(*mut *mut AVIOContext) -> c_int;
        fn av_find_best_stream(*mut AVFormatContext, c_int, c_int, c_int, *mut *const AVCodec, c_int) -> c_int;
        fn av_read_frame(*mut AVFormatContext, *mut AVPacket) -> c_int;
        fn avio_alloc_context(*mut u8, c_int, c_int, *mut c_void, Option<unsafe extern "C" fn(*mut c_void, *mut u8, c_int) -> c_int>, *const c_void, Option<unsafe extern "C" fn(*mut c_void, i64, c_int) -> i64>) -> *mut AVIOContext;
        fn avio_context_free(*mut *mut AVIOContext);
        fn avformat_index_get_entries_count(*const AVStream) -> c_int;
        fn avformat_index_get_entry(*mut AVStream, c_int) -> *const AVIndexEntry;
        fn av_add_index_entry(*mut AVStream, i64, i64, c_int, c_int, c_int) -> c_int;
        fn avformat_seek_file(*mut AVFormatContext, c_int, i64, i64, i64, c_int) -> c_int;
    }
}

/// Where the libraries are looked for: beside the program, or where a setup that runs without
/// installing has unpacked them.
fn folders() -> Vec<PathBuf> {
    let beside = std::env::current_exe().ok().and_then(|e| Some(e.parent()?.join(FOLDER)));
    let mut all: Vec<PathBuf> = crate::payload::unpacked().into_iter().chain(beside).collect();
    if cfg!(test) {
        all.push(Path::new(env!("CARGO_MANIFEST_DIR")).join("ffmpeg").join("bin"));
    }
    all
}

fn load(folder: &Path) -> Option<Lib> {
    // The whole path is given, and what a library needs is taken from its own folder or from
    // Windows, so nothing planted elsewhere is loaded.
    let modules: Vec<HMODULE> = FILES
        .iter()
        .map(|file| {
            let path = wide(&folder.join(file).to_string_lossy());
            unsafe { LoadLibraryExW(PCWSTR(path.as_ptr()), None, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32).ok() }
        })
        .collect::<Option<_>>()?;
    let lib = unsafe { Lib::find(&modules)? };
    // The layouts hold for these versions only.
    let versions = unsafe {
        [
            ((lib.avutil_version)(), AVUTIL),
            ((lib.swresample_version)(), SWRESAMPLE),
            ((lib.swscale_version)(), SWSCALE),
            ((lib.avcodec_version)(), AVCODEC),
            ((lib.avformat_version)(), AVFORMAT),
        ]
    };
    if versions.iter().any(|(has, wants)| has >> 16 != *wants) {
        return None;
    }
    unsafe { (lib.av_log_set_level)(AV_LOG_QUIET) };
    Some(lib)
}

/// FFmpeg, loaded once for the life of the program. `None` when its libraries are missing.
pub fn find() -> Option<&'static Lib> {
    static ONCE: OnceLock<Option<Lib>> = OnceLock::new();
    ONCE.get_or_init(|| folders().iter().find_map(|f| load(f))).as_ref()
}

/// For what can only exist once FFmpeg is loaded.
fn lib() -> &'static Lib {
    find().expect("FFmpeg is loaded")
}

fn text(t: *const c_char) -> Option<String> {
    let t = (!t.is_null()).then(|| unsafe { CStr::from_ptr(t) }.to_string_lossy().trim().to_owned())?;
    (!t.is_empty()).then_some(t)
}

/// What an error number of FFmpeg means, in English.
pub fn meaning(code: i32) -> String {
    let mut buffer = [0 as c_char; 128];
    unsafe { (lib().av_strerror)(code, buffer.as_mut_ptr(), buffer.len()) };
    text(buffer.as_ptr()).unwrap_or_default()
}

/// Seconds that one step of `base` lasts.
pub fn seconds(base: AVRational) -> f64 {
    if base.den == 0 { 0.0 } else { base.num as f64 / base.den as f64 }
}

// --- Packets and frames ---

/// A piece of a stream as it lies in the file.
pub struct Packet(*mut AVPacket);
unsafe impl Send for Packet {}

impl Packet {
    pub fn new() -> Self {
        Self(unsafe { (lib().av_packet_alloc)() })
    }

    pub fn get(&self) -> &AVPacket {
        unsafe { &*self.0 }
    }

    /// It holds only zeros, as in a part of the file that never arrived.
    pub fn is_blank(&self) -> bool {
        let p = self.get();
        p.size >= 32 && !p.data.is_null() && unsafe { std::slice::from_raw_parts(p.data, p.size as usize) }.iter().all(|b| *b == 0)
    }

    /// Moves its times by `by` steps of its stream.
    pub fn shift(&mut self, by: i64) {
        let p = unsafe { &mut *self.0 };
        for time in [&mut p.pts, &mut p.dts] {
            if *time != AV_NOPTS_VALUE {
                *time = time.saturating_add(by);
            }
        }
    }
}

impl Drop for Packet {
    fn drop(&mut self) {
        unsafe { (lib().av_packet_free)(&mut self.0) };
    }
}

/// A decoded picture, or a stretch of sound.
pub struct Frame(*mut AVFrame);
unsafe impl Send for Frame {}

impl Frame {
    pub fn new() -> Self {
        Self(unsafe { (lib().av_frame_alloc)() })
    }

    pub fn get(&self) -> &AVFrame {
        unsafe { &*self.0 }
    }

    pub fn is_empty(&self) -> bool {
        self.get().buf[0].is_null()
    }

    /// Moves what this holds into a frame of its own.
    pub fn take(&mut self) -> Frame {
        let out = Frame::new();
        unsafe { (lib().av_frame_move_ref)(out.0, self.0) };
        out
    }

    /// The bytes of one plane, `rows` rows of `width` bytes, and how far apart the rows are. Rows
    /// that are stored from the bottom up are turned over into `room`.
    pub fn plane<'a>(&'a self, i: usize, width: usize, rows: usize, room: &'a mut Vec<u8>) -> Option<(&'a [u8], usize)> {
        let f = self.get();
        let (data, pitch) = (f.data[i], f.linesize[i] as isize);
        if data.is_null() || rows == 0 || pitch.unsigned_abs() < width {
            return None;
        }
        unsafe {
            if pitch > 0 {
                let len = pitch as usize * (rows - 1) + width;
                return Some((std::slice::from_raw_parts(data, len), pitch as usize));
            }
            room.clear();
            for row in 0..rows as isize {
                room.extend_from_slice(std::slice::from_raw_parts(data.offset(row * pitch), width));
            }
        }
        Some((room, width))
    }

    /// The colour profile that came with a picture.
    pub fn profile(&self) -> Option<&[u8]> {
        const PROFILE: c_int = 15;
        let note = unsafe { (lib().av_frame_get_side_data)(self.0, PROFILE).as_ref() }?;
        (!note.data.is_null() && note.size > 0).then(|| unsafe { std::slice::from_raw_parts(note.data, note.size) })
    }

    /// The angle to turn the picture by, clockwise, as the camera was held: 0, 90, 180 or 270.
    fn angle(matrix: *const i32) -> u32 {
        let turned = unsafe { (lib().av_display_rotation_get)(matrix) };
        if turned.is_nan() { 0 } else { ((-turned / 90.0).round() as i32).rem_euclid(4) as u32 * 90 }
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        unsafe { (lib().av_frame_free)(&mut self.0) };
    }
}

// --- A file ---

/// What a decoder must know of a stream, apart from the file.
pub struct Parameters {
    raw: *mut AVCodecParameters,
    pub base: AVRational,
}
unsafe impl Send for Parameters {}
unsafe impl Sync for Parameters {}

impl Parameters {
    fn of(stream: &AVStream) -> Self {
        unsafe {
            let raw = (lib().avcodec_parameters_alloc)();
            (lib().avcodec_parameters_copy)(raw, stream.codecpar);
            Self { raw, base: stream.time_base }
        }
    }

    pub fn get(&self) -> &AVCodecParameters {
        unsafe { &*self.raw }
    }

    fn side_data(&self, kind: i32) -> Option<&AVPacketSideData> {
        let p = self.get();
        unsafe { (lib().av_packet_side_data_get)(p.coded_side_data, p.nb_coded_side_data, kind).as_ref() }
    }

    pub fn angle(&self) -> u32 {
        self.side_data(AV_PKT_DATA_DISPLAYMATRIX).filter(|d| d.size >= 36).map_or(0, |d| Frame::angle(d.data.cast()))
    }

    /// Protected against copying.
    pub fn is_locked(&self) -> bool {
        self.side_data(AV_PKT_DATA_ENCRYPTION_INIT_INFO).is_some()
    }

    /// The name of the format, as in "HEVC (High Efficiency Video Coding)".
    pub fn format(&self) -> Option<String> {
        let d = unsafe { (lib().avcodec_descriptor_get)(self.get().codec_id).as_ref()? };
        text(d.long_name).or_else(|| text(d.name))
    }

    pub fn can_be_decoded(&self) -> bool {
        unsafe { !(lib().avcodec_find_decoder)(self.get().codec_id).is_null() }
    }

    pub fn is_aac(&self) -> bool {
        const AAC: i32 = 0x15002;
        self.get().codec_id == AAC
    }

    /// Subtitles in words, not in pictures.
    pub fn is_text(&self) -> bool {
        unsafe { (lib().avcodec_descriptor_get)(self.get().codec_id).as_ref() }.is_some_and(|d| d.props & AV_CODEC_PROP_TEXT_SUB != 0)
    }
}

impl Drop for Parameters {
    fn drop(&mut self) {
        unsafe { (lib().avcodec_parameters_free)(&mut self.raw) };
    }
}

/// An open media file.
pub struct Input {
    raw: *mut AVFormatContext,
    /// The file. Only FFmpeg uses it during a call to FFmpeg.
    source: *mut Source,
    io: *mut AVIOContext,
    /// For a film that lost its index: a way to find places in this stream of it.
    places: Option<(usize, Places<File>)>,
    /// Where the last jump went, when that is after the place asked for.
    late: Option<f64>,
    /// Set for a stream of pieces.
    pieces: Option<*mut Pieces>,
    /// The sound of a film, when that is a file of its own.
    beside: Option<Box<Beside>>,
}
unsafe impl Send for Input {}

/// Another file that is read along with this one.
struct Beside {
    input: Input,
    /// Streams of the first file. Those of this one are counted after them.
    first: usize,
    /// The next packet of each, with its time, and whether there are more.
    next: [Option<(f64, Packet)>; 2],
    ended: [bool; 2],
    /// Something is wanted from each.
    wanted: [bool; 2],
}

/// Asked by FFmpeg while it waits.
unsafe extern "C" fn stopped(source: *mut c_void) -> c_int {
    unsafe { &*(source as *const Source) }.halted() as c_int
}

/// What FFmpeg reads through. `source` is freed with [`close`].
fn reader(source: Source) -> (*mut AVIOContext, *mut Source) {
    let can_jump = source.is_whole();
    let source = Box::into_raw(Box::new(source));
    unsafe {
        let buffer = (lib().av_malloc)(source::PART) as *mut u8;
        let jump = if can_jump { Some(source::seek as unsafe extern "C" fn(_, _, _) -> _) } else { None };
        let io = (lib().avio_alloc_context)(buffer, source::PART as c_int, 0, source as *mut c_void, Some(source::read), null(), jump);
        (io, source)
    }
}

/// `io` and `source` are from [`reader`] and not used again.
unsafe fn close(mut io: *mut AVIOContext, source: *mut Source) {
    unsafe {
        (lib().av_freep)((&raw mut (*io).buffer) as *mut c_void);
        (lib().avio_context_free)(&mut io);
        drop(Box::from_raw(source));
    }
}

type Open = unsafe extern "C" fn(*mut AVFormatContext, *mut *mut AVIOContext, *const c_char, c_int, *mut *mut c_void) -> c_int;
type Close = unsafe extern "C" fn(*mut AVFormatContext, *mut AVIOContext) -> c_int;

/// The pieces of a stream, which FFmpeg asks for one after another.
struct Pieces {
    /// Where they are kept.
    folder: Option<PathBuf>,
    paused: Arc<AtomicBool>,
    halt: Vec<Arc<AtomicBool>>,
    /// Those that are open.
    open: Vec<(*mut AVIOContext, *mut Source)>,
    /// How FFmpeg itself does it, for pieces under a lock.
    open_other: Option<Open>,
    close_other: Option<Close>,
}

unsafe extern "C" fn open_piece(of: *mut AVFormatContext, io: *mut *mut AVIOContext, url: *const c_char, flags: c_int, options: *mut *mut c_void) -> c_int {
    unsafe {
        let pieces = &mut *((*of).opaque as *mut Pieces);
        let Some(name) = text(url) else { return AVERROR_ENOENT };
        if !crate::media::links::is_web(&name) {
            // Nothing on this computer is given to a stream.
            let known = ["crypto+http", "crypto:http", "data:"].iter().any(|k| name.starts_with(k));
            return match pieces.open_other.filter(|_| known) {
                Some(open) => open(of, io, url, flags, options),
                None => AVERROR_EACCES,
            };
        }
        let number = |key: &CStr| {
            let notes = if options.is_null() { null_mut() } else { *options };
            let entry = (lib().av_dict_get)(notes, key.as_ptr(), null(), 0);
            entry.as_ref().and_then(|e| text(e.value)).and_then(|v| v.parse::<u64>().ok())
        };
        let range = (number(c"offset").unwrap_or(0), number(c"end_offset").filter(|e| *e > 0));
        let Ok(body) = crate::media::web::piece(&name, range, pieces.folder.as_deref(), pieces.paused.clone()) else { return AVERROR_EIO };
        let made = reader(Source::of(body, pieces.halt.clone()));
        pieces.open.push(made);
        *io = made.0;
        0
    }
}

unsafe extern "C" fn close_piece(of: *mut AVFormatContext, io: *mut AVIOContext) -> c_int {
    unsafe {
        let pieces = &mut *((*of).opaque as *mut Pieces);
        match pieces.open.iter().position(|p| p.0 == io) {
            Some(i) => {
                let (io, source) = pieces.open.swap_remove(i);
                close(io, source);
                0
            }
            None => pieces.close_other.map_or(0, |close| close(of, io)),
        }
    }
}

impl Input {
    /// Opens a file and looks at its streams. Setting `stop` ends any wait for the drive.
    pub fn open(path: &str, stop: &Arc<AtomicBool>) -> Result<Self, i32> {
        find().ok_or(AVERROR_DECODER_NOT_FOUND)?;
        // Said to be a file, so that no name is taken for an address. A file that points to other
        // places gets nothing from the network.
        let mut input = Self::with(Source::open(path, stop)?, &format!("file:{path}"), None, None)?;
        if let Some((stream, _)) = input.main_stream() {
            input.make_places(path, stream);
        }
        Ok(input)
    }

    /// Opens something that arrives while it plays.
    pub fn arriving(body: Box<dyn Body>, name: &str, stop: &Arc<AtomicBool>) -> Result<Self, i32> {
        find().ok_or(AVERROR_DECODER_NOT_FOUND)?;
        Self::with(Source::of(body, vec![stop.clone()]), name, None, None)
    }

    /// The same for what is known already. `kind` is what FFmpeg calls it, and nothing else is tried.
    pub fn known(body: Box<dyn Body>, kind: Option<&CStr>) -> Result<Self, i32> {
        find().ok_or(AVERROR_DECODER_NOT_FOUND)?;
        Self::with(Source::of(body, Vec::new()), "picture", kind, None)
    }

    /// Opens a stream of pieces from the list of them. `folder` keeps the pieces. While `paused` no
    /// new one is fetched.
    pub fn stream(list: Vec<u8>, url: &str, kind: &CStr, folder: Option<PathBuf>, paused: Arc<AtomicBool>, stop: &Arc<AtomicBool>) -> Result<Self, i32> {
        find().ok_or(AVERROR_DECODER_NOT_FOUND)?;
        let halt = vec![stop.clone()];
        let pieces = Pieces { folder, paused, halt: halt.clone(), open: Vec::new(), open_other: None, close_other: None };
        Self::with(Source::of(Box::new(std::io::Cursor::new(list)), halt), url, Some(kind), Some(pieces))
    }

    fn with(from: Source, name: &str, kind: Option<&CStr>, pieces: Option<Pieces>) -> Result<Self, i32> {
        let lib = lib();
        let name = CString::new(name).map_err(|_| AVERROR_ENOENT)?;
        let (io, source) = reader(from);
        let pieces = pieces.map(|p| Box::into_raw(Box::new(p)));
        unsafe {
            let mut raw = (lib.avformat_alloc_context)();
            (*raw).pb = io;
            (*raw).interrupt_callback = AVIOInterruptCB { callback: Some(stopped), opaque: source as *mut c_void };
            let mut options = null_mut();
            let mut set = |key: &CStr, value: &CStr| (lib.av_dict_set)(&mut options, key.as_ptr(), value.as_ptr(), 0);
            if let Some(pieces) = pieces {
                ((*pieces).open_other, (*pieces).close_other) = ((*raw).io_open, (*raw).io_close2);
                (*raw).opaque = pieces as *mut c_void;
                (*raw).io_open = Some(open_piece);
                (*raw).io_close2 = Some(close_piece);
                // No "file", so that a stream cannot reach what is on this computer.
                set(c"protocol_whitelist", c"http,https,tls,tcp,crypto,data");
                if kind == Some(c"hls") {
                    set(c"http_persistent", c"0");
                    set(c"http_multiple", c"0");
                    set(c"allowed_extensions", c"ALL");
                    set(c"extension_picky", c"0");
                }
            } else {
                set(c"protocol_whitelist", c"file,crypto,data");
            }
            let kind = kind.map_or(null(), |k| (lib.av_find_input_format)(k.as_ptr()));
            let code = (lib.avformat_open_input)(&mut raw, name.as_ptr(), kind, &mut options);
            (lib.av_dict_free)(&mut options);
            // From here on it is all freed with this. After a failure FFmpeg has set `raw` to null.
            let input = Self { raw, source, io, places: None, late: None, pieces, beside: None };
            if code < 0 {
                return Err(code);
            }
            let code = (lib.avformat_find_stream_info)(raw, null_mut());
            if code < 0 && input.streams().is_empty() {
                return Err(code);
            }
            (*source).start_over();
            (*source).measure(input.duration(), input.main_stream().is_some_and(|m| m.1));
            Ok(input)
        }
    }

    /// The stream that jumps go by, and whether it is moving pictures.
    fn main_stream(&self) -> Option<(usize, bool)> {
        let streams = self.streams();
        let first = |kind: i32| {
            let fits = |s: &&AVStream| unsafe { (*s.codecpar).codec_type } == kind && s.disposition & AV_DISPOSITION_ATTACHED_PIC == 0;
            streams.iter().position(|s| fits(s))
        };
        first(AVMEDIA_TYPE_VIDEO).map(|i| (i, true)).or(first(AVMEDIA_TYPE_AUDIO).map(|i| (i, false)))
    }

    /// The clusters of a Matroska film.
    fn clusters(&self, path: &str, stream: usize) -> Option<Places<File>> {
        let format = unsafe { (*self.raw).iformat.as_ref() }.and_then(|f| text(f.name))?;
        if !format.contains("matroska") {
            return None;
        }
        let mut places = Places::of(File::open(path).ok()?, unsafe { (*self.source).size() }, self.duration()?)?;
        places.halt = unsafe { (*self.source).halt.clone() };
        // Both must count time in the same units.
        let base = seconds(unsafe { (**(*self.raw).streams.add(stream)).time_base });
        ((base * places.second as f64 - 1.0).abs() < 1e-6).then_some(places)
    }

    /// What is needed to look for missing parts of a film, once it is opened and before the first
    /// jump. `None` for sound alone, where zeros may be silence, and for pictures that are not packed,
    /// where they may be black.
    pub fn map(&self, path: &str) -> Option<Map> {
        let (stream, _) = self.main_stream().filter(|m| m.1)?;
        let of = unsafe { *(*self.raw).streams.add(stream) };
        if unsafe { (*(*of).codecpar).codec_id } == AV_CODEC_ID_RAWVIDEO {
            return None;
        }
        let source = unsafe { &*self.source };
        let base = seconds(unsafe { (*of).time_base });
        let clock = match self.clusters(path, stream) {
            Some(places) => Clock::Clusters(Box::new(places)),
            None => {
                let index = self.index_of(of, base);
                if index.len() >= 16 { Clock::Index(index) } else { Clock::Share }
            }
        };
        Some(Map { bytes: File::open(path).ok()?, size: source.size(), clock, length: self.duration()?, least: source.most(), blank: Vec::new() })
    }

    /// Some places of the file with their times, in seconds.
    fn index_of(&self, of: *mut AVStream, base: f64) -> Vec<(u64, f64)> {
        let count = unsafe { (lib().avformat_index_get_entries_count)(of) };
        let entry = |i| unsafe { (lib().avformat_index_get_entry)(of, i).as_ref() };
        // Some thousand of them are close enough.
        let some = (0..count).step_by((count as usize / 4096).max(1)).filter_map(entry);
        let mut index: Vec<_> = some.map(|e| (e.pos.max(0) as u64, e.timestamp as f64 * base - self.start())).collect();
        index.sort_by_key(|e| e.0);
        index
    }

    /// The same for the film or the song in it. Empty when it has too few to tell.
    pub fn index(&self) -> Vec<(u64, f64)> {
        let Some((stream, _)) = self.main_stream() else { return Vec::new() };
        let of = unsafe { *(*self.raw).streams.add(stream) };
        let index = self.index_of(of, seconds(unsafe { (*of).time_base }));
        if index.len() >= 16 { index } else { Vec::new() }
    }

    /// Gets ready to find places in a Matroska film that lost its index.
    fn make_places(&mut self, path: &str, stream: usize) {
        let Some(places) = self.clusters(path, stream).filter(|p| !p.indexed) else { return };
        let of = unsafe { *(*self.raw).streams.add(stream) };
        // As long as FFmpeg knows no later place, it reads on from the last one it knows. So it is
        // told of one after the end of the film, where nobody goes.
        unsafe { (lib().av_add_index_entry)(of, 0, i64::MAX / 4, 0, 0, AVINDEX_KEYFRAME) };
        self.places = Some((stream, places));
    }

    /// Setting this too ends any wait for the drive, until it is unset.
    pub fn heed(&mut self, again: Arc<AtomicBool>) {
        if let Some(beside) = &mut self.beside {
            beside.input.heed(again.clone());
        }
        unsafe { (*self.source).halt.push(again.clone()) };
        if let Some(pieces) = self.pieces {
            let pieces = unsafe { &mut *pieces };
            pieces.halt.push(again.clone());
            for (_, source) in &pieces.open {
                unsafe { (**source).halt.push(again.clone()) };
            }
        }
        if let Some((_, places)) = &mut self.places {
            places.halt.push(again);
        }
    }

    /// Whether the last jump or packet failed because that part of the file is missing.
    pub fn is_missing(&self) -> bool {
        unsafe { (*self.source).hole || self.beside.as_ref().is_some_and(|b| b.input.is_missing()) }
    }

    /// Reads another file along with this one, as if its streams were in here too.
    pub fn beside(&mut self, input: Input) {
        self.beside = Some(Box::new(Beside { input, first: self.streams().len(), next: [None, None], ended: [false; 2], wanted: [true; 2] }));
    }

    /// Where the last jump went, when there was nothing to decode from before the place.
    pub fn late(&self) -> Option<f64> {
        self.late
    }

    pub fn streams(&self) -> Vec<&AVStream> {
        unsafe {
            let raw = &*self.raw;
            let own = (0..raw.nb_streams as usize).filter_map(|i| (*raw.streams.add(i)).as_ref());
            own.chain(self.beside.iter().flat_map(|b| b.input.streams())).collect()
        }
    }

    pub fn parameters(&self, stream: usize) -> Option<Parameters> {
        self.streams().get(stream).map(|s| Parameters::of(s))
    }

    /// The stream of a kind that FFmpeg finds best to play, of those it can decode.
    pub fn best(&self, kind: i32) -> Option<usize> {
        let mut codec = null();
        let i = unsafe { (lib().av_find_best_stream)(self.raw, kind, -1, -1, &mut codec, 0) };
        usize::try_from(i).ok().or_else(|| self.beside.as_ref().and_then(|b| Some(b.input.best(kind)? + b.first)))
    }

    /// The times in such a file may start anew half way, as where broadcasts were joined.
    pub fn may_skip_in_time(&self) -> bool {
        unsafe { (*self.raw).iformat.as_ref() }.is_some_and(|f| f.flags & AVFMT_TS_DISCONT != 0)
    }

    /// Reads packets of these streams only.
    pub fn only(&mut self, wanted: impl Fn(usize) -> bool) {
        self.only_these(&wanted);
    }

    fn only_these(&mut self, wanted: &dyn Fn(usize) -> bool) {
        unsafe {
            for i in 0..(*self.raw).nb_streams as usize {
                (**(*self.raw).streams.add(i)).discard = if wanted(i) { AVDISCARD_DEFAULT } else { AVDISCARD_ALL };
            }
        }
        if let Some(beside) = &mut self.beside {
            let first = beside.first;
            let count = first + beside.input.streams().len();
            beside.input.only_these(&|i| wanted(i + first));
            // One that nothing is wanted from is not read at all.
            beside.wanted = [(0..first).any(wanted), (first..count).any(wanted)];
        }
    }

    /// Seconds at which the file starts. Broadcasts start anywhere.
    pub fn start(&self) -> f64 {
        let start = unsafe { (*self.raw).start_time };
        if start == AV_NOPTS_VALUE { 0.0 } else { start as f64 / AV_TIME_BASE as f64 }
    }

    pub fn duration(&self) -> Option<f64> {
        let d = unsafe { (*self.raw).duration };
        let own = (d != AV_NOPTS_VALUE && d > 0).then(|| d as f64 / AV_TIME_BASE as f64);
        own.or_else(|| self.beside.as_ref()?.input.duration())
    }

    /// Goes to the last place before `to`, in seconds of the file, from which it can be decoded.
    pub fn seek(&mut self, to: f64) -> bool {
        let other = self.beside.as_mut().is_none_or(|b| {
            (b.next, b.ended) = ([None, None], [false; 2]);
            !b.wanted[1] || b.input.seek(to)
        });
        if self.beside.as_ref().is_some_and(|b| !b.wanted[0]) {
            return other;
        }
        self.seek_own(to) && other
    }

    fn seek_own(&mut self, to: f64) -> bool {
        self.late = None;
        unsafe {
            (*self.source).start_over();
            ((*self.io).eof_reached, (*self.io).error) = (0, 0);
        }
        if let Some((stream, places)) = &mut self.places {
            let of = unsafe { *(*self.raw).streams.add(*stream) };
            let base = seconds(unsafe { (*of).time_base });
            match places.find((to / base) as i64) {
                Found::Key { at, time } => {
                    let place = ((to / base) as i64).max(time);
                    if place == time {
                        self.late = Some(time as f64 * base).filter(|t| *t > to);
                    }
                    let went = unsafe {
                        (lib().av_add_index_entry)(of, at as i64, time, 0, 0, AVINDEX_KEYFRAME);
                        (lib().avformat_seek_file)(self.raw, *stream as c_int, i64::MIN, place, place, 0) >= 0
                    };
                    if went {
                        return true;
                    }
                }
                Found::Missing => {
                    unsafe { (*self.source).hole = true };
                    return false;
                }
                Found::Unknown => {}
            }
        }
        let to = (to * AV_TIME_BASE as f64) as i64;
        unsafe {
            (lib().avformat_seek_file)(self.raw, -1, i64::MIN, to, to, 0) >= 0
                // Some files have no such place before it.
                || (lib().avformat_seek_file)(self.raw, -1, i64::MIN, to, i64::MAX, 0) >= 0
        }
    }

    /// Goes to a picture that is about at `to`, as fast as it can, and tells at what time it is. With an
    /// index in the film that is the one before `to`, and the time is not looked at.
    pub fn seek_about(&mut self, to: f64) -> Option<f64> {
        let Some((stream, places)) = &mut self.places else { return self.seek(to).then_some(to) };
        let of = unsafe { *(*self.raw).streams.add(*stream) };
        let base = seconds(unsafe { (*of).time_base });
        let Found::Key { at, time } = places.about((to / base) as i64) else { return None };
        unsafe {
            (*self.source).start_over();
            ((*self.io).eof_reached, (*self.io).error) = (0, 0);
            (lib().av_add_index_entry)(of, at as i64, time, 0, 0, AVINDEX_KEYFRAME);
            ((lib().avformat_seek_file)(self.raw, *stream as c_int, i64::MIN, time, time, 0) >= 0).then_some(time as f64 * base)
        }
    }

    pub fn read(&mut self) -> Result<Packet, i32> {
        let Some(mut beside) = self.beside.take() else { return self.read_own() };
        let read = beside.read(self);
        self.beside = Some(beside);
        read
    }

    fn read_own(&mut self) -> Result<Packet, i32> {
        let packet = Packet::new();
        unsafe { (*self.source).next_packet() };
        let code = unsafe { (lib().av_read_frame)(self.raw, packet.0) };
        if code < 0 { Err(code) } else { Ok(packet) }
    }

    /// A note such as "title", of the file or of one stream.
    pub fn note(&self, stream: Option<usize>, key: &CStr) -> Option<String> {
        let notes = match stream {
            None => unsafe { (*self.raw).metadata },
            Some(i) => self.streams().get(i)?.metadata,
        };
        unsafe { (lib().av_dict_get)(notes, key.as_ptr(), null(), 0).as_ref() }.and_then(|e| text(e.value))
    }

    /// The cover, still packed as a JPEG or PNG picture.
    pub fn cover(&self) -> Option<(Parameters, Packet)> {
        let streams = self.streams();
        let stream = streams.iter().find(|s| s.disposition & AV_DISPOSITION_ATTACHED_PIC != 0 && s.attached_pic.size > 0)?;
        let packet = Packet::new();
        (unsafe { (lib().av_packet_ref)(packet.0, &stream.attached_pic) } >= 0).then(|| (Parameters::of(stream), packet))
    }
}

impl Beside {
    /// The packet that comes first in time, of either file.
    fn read(&mut self, own: &mut Input) -> Result<Packet, i32> {
        for i in 0..2 {
            if self.next[i].is_some() || self.ended[i] || !self.wanted[i] {
                continue;
            }
            let from = if i == 0 { &mut *own } else { &mut self.input };
            match from.read_own() {
                Ok(packet) => {
                    let p = packet.get();
                    let base = from.streams().get(p.stream_index as usize).map_or(0.0, |s| seconds(s.time_base));
                    let stamp = if p.dts != AV_NOPTS_VALUE { p.dts } else { p.pts };
                    // One without a time goes before all others.
                    let time = if stamp == AV_NOPTS_VALUE { f64::MIN } else { stamp as f64 * base };
                    if i == 1 {
                        unsafe { (*packet.0).stream_index += self.first as c_int };
                    }
                    self.next[i] = Some((time, packet));
                }
                Err(AVERROR_EOF) => self.ended[i] = true,
                Err(code) => return Err(code),
            }
        }
        let time = |i: usize| self.next[i].as_ref().map(|n| n.0);
        let first = match (time(0), time(1)) {
            (Some(a), Some(b)) => (b < a) as usize,
            (a, _) => a.is_none() as usize,
        };
        self.next[first].take().map(|n| n.1).ok_or(AVERROR_EOF)
    }
}

impl Drop for Input {
    fn drop(&mut self) {
        unsafe {
            (lib().avformat_close_input)(&mut self.raw);
            if let Some(pieces) = self.pieces {
                let pieces = Box::from_raw(pieces);
                for &(io, source) in &pieces.open {
                    close(io, source);
                }
            }
            close(self.io, self.source);
        }
    }
}

// --- Writing ---

/// Puts packets into a new file as they are.
pub struct Writer {
    raw: *mut AVFormatContext,
    /// For each stream of the input: its place in the file, its unit of time, and the last time.
    streams: Vec<(usize, AVRational, i64)>,
}

impl Writer {
    /// `kind` is what FFmpeg calls the kind of file. `notes` are what it says of itself, as a title.
    pub fn new(path: &str, kind: &CStr, from: &Input, streams: &[usize], notes: &[(String, String)]) -> Result<Self, i32> {
        let lib = lib();
        let name = CString::new(format!("file:{path}")).map_err(|_| AVERROR_ENOENT)?;
        let mut raw = null_mut();
        let ok = |code: c_int| if code < 0 { Err(code) } else { Ok(()) };
        unsafe {
            ok((lib.avformat_alloc_output_context2)(&mut raw, null(), kind.as_ptr(), name.as_ptr()))?;
            let mut writer = Self { raw, streams: Vec::new() };
            for &i in streams {
                let old = **from.streams().get(i).ok_or(AVERROR_INVALIDDATA)?;
                let new = (lib.avformat_new_stream)(raw, null()).as_mut().ok_or(AVERROR_INVALIDDATA)?;
                ok((lib.avcodec_parameters_copy)(new.codecpar, old.codecpar))?;
                (*new.codecpar).codec_tag = 0;
                new.time_base = old.time_base;
                writer.streams.push((i, old.time_base, i64::MIN));
            }
            for (key, value) in notes {
                if let (Ok(key), Ok(value)) = (CString::new(key.as_str()), CString::new(value.as_str())) {
                    (lib.av_dict_set)(&raw mut (*raw).metadata, key.as_ptr(), value.as_ptr(), 0);
                }
            }
            ok((lib.avio_open)(&mut (*raw).pb, name.as_ptr(), AVIO_FLAG_WRITE))?;
            ok((lib.avformat_write_header)(raw, null_mut()))?;
            Ok(writer)
        }
    }

    pub fn write(&mut self, packet: Packet) -> Result<(), i32> {
        let from = packet.get().stream_index as usize;
        let Some(at) = self.streams.iter().position(|s| s.0 == from) else { return Ok(()) };
        let (_, base, last) = &mut self.streams[at];
        unsafe {
            let p = packet.0;
            (lib().av_packet_rescale_ts)(p, *base, (**(*self.raw).streams.add(at)).time_base);
            (*p).stream_index = at as c_int;
            (*p).pos = -1;
            if (*p).dts != AV_NOPTS_VALUE {
                // Each must be later than the one before, which joined pieces do not always keep to.
                (*p).dts = (*p).dts.max(last.saturating_add(1));
                *last = (*p).dts;
                if (*p).pts != AV_NOPTS_VALUE {
                    (*p).pts = (*p).pts.max((*p).dts);
                }
            }
            let code = (lib().av_interleaved_write_frame)(self.raw, p);
            if code < 0 { Err(code) } else { Ok(()) }
        }
    }

    /// Writes the index. The file is whole only after this.
    pub fn end(self) -> bool {
        unsafe { (lib().av_write_trailer)(self.raw) >= 0 }
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        unsafe {
            if !(*self.raw).pb.is_null() {
                (lib().avio_closep)(&mut (*self.raw).pb);
            }
            (lib().avformat_free_context)(self.raw);
        }
    }
}

// --- Decoders ---

/// The Direct3D 11 device that decodes video on the graphics card, kept from film to film.
static CARD: Mutex<Option<usize>> = Mutex::new(None);

fn card() -> Option<*mut c_void> {
    let mut kept = CARD.lock().unwrap_or_else(|e| e.into_inner());
    if kept.is_none() {
        let mut device = null_mut();
        let code = unsafe { (lib().av_hwdevice_ctx_create)(&mut device, AV_HWDEVICE_TYPE_D3D11VA, null(), null_mut(), 0) };
        *kept = (code >= 0).then_some(device as usize);
    }
    kept.map(|d| unsafe { (lib().av_buffer_ref)(d as *mut c_void) })
}

/// After a failure, so that the next film gets a new one.
pub fn forget_card() {
    if let Some(device) = CARD.lock().unwrap_or_else(|e| e.into_inner()).take() {
        unsafe { (lib().av_buffer_unref)(&mut (device as *mut c_void)) };
    }
}

/// A decoder of this format that can use the graphics card.
fn card_decoder(id: i32) -> Option<*const AVCodec> {
    let mut place = null_mut();
    loop {
        let codec = unsafe { (lib().av_codec_iterate)(&mut place) };
        let c = unsafe { codec.as_ref()? };
        if c.id != id || unsafe { (lib().av_codec_is_decoder)(codec) } == 0 {
            continue;
        }
        let configs = (0..).map_while(|i| unsafe { (lib().avcodec_get_hw_config)(codec, i).as_ref() });
        let fits = |c: &AVCodecHWConfig| {
            c.device_type == AV_HWDEVICE_TYPE_D3D11VA && c.methods & AV_CODEC_HW_CONFIG_METHOD_HW_DEVICE_CTX != 0
        };
        if configs.into_iter().any(fits) {
            return Some(codec);
        }
    }
}

/// Asked by the decoder which of these kinds of picture to give: ones on the card, when offered.
unsafe extern "C" fn choose(context: *mut AVCodecContext, offered: *const c_int) -> c_int {
    let offered = (0..).map(|i| unsafe { *offered.add(i) }).take_while(|&f| f != AV_PIX_FMT_NONE);
    let mut plain = AV_PIX_FMT_NONE;
    for format in offered {
        if format == AV_PIX_FMT_D3D11 && unsafe { !(*context).hw_device_ctx.is_null() } {
            return format;
        }
        let on_card = unsafe { (lib().av_pix_fmt_desc_get)(format).as_ref() }.is_none_or(|d| d.flags & AV_PIX_FMT_FLAG_HWACCEL as u64 != 0);
        if plain == AV_PIX_FMT_NONE && !on_card {
            plain = format;
        }
    }
    plain
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum How {
    /// On the graphics card, where it knows the format.
    Card,
    /// On all cores of the processor.
    Cores,
    /// On one core, for sound and subtitles.
    One,
}

pub struct Decoder {
    raw: *mut AVCodecContext,
}
unsafe impl Send for Decoder {}

/// What a decoder answered when asked for a frame.
pub enum Got {
    Frame,
    /// It wants another packet first.
    More,
    /// All is given out.
    End,
    Failed,
}

impl Decoder {
    pub fn open(of: &Parameters, how: How) -> Result<Self, i32> {
        let lib = find().ok_or(AVERROR_DECODER_NOT_FOUND)?;
        let id = of.get().codec_id;
        unsafe {
            let codec = match how {
                How::Card => card_decoder(id).ok_or(AVERROR_DECODER_NOT_FOUND)?,
                _ => (lib.avcodec_find_decoder)(id),
            };
            if codec.is_null() {
                return Err(AVERROR_DECODER_NOT_FOUND);
            }
            let raw = (lib.avcodec_alloc_context3)(codec);
            let decoder = Self { raw };
            let code = (lib.avcodec_parameters_to_context)(raw, of.raw);
            if code < 0 {
                return Err(code);
            }
            (*raw).pkt_timebase = of.base;
            // Zero is one for each core.
            (*raw).thread_count = if how == How::Cores { 0 } else { 1 };
            if how == How::Card {
                (*raw).hw_device_ctx = card().ok_or(AVERROR_DECODER_NOT_FOUND)?;
                (*raw).get_format = Some(choose);
            }
            let code = (lib.avcodec_open2)(raw, codec, null_mut());
            if code < 0 { Err(code) } else { Ok(decoder) }
        }
    }

    /// Puts a packet in, or with `None` says that there are no more.
    pub fn send(&mut self, packet: Option<&Packet>) -> Result<(), i32> {
        let code = unsafe { (lib().avcodec_send_packet)(self.raw, packet.map_or(null(), |p| p.0)) };
        if code < 0 && code != AVERROR_EOF { Err(code) } else { Ok(()) }
    }

    pub fn receive(&mut self, into: &mut Frame) -> Got {
        match unsafe { (lib().avcodec_receive_frame)(self.raw, into.0) } {
            AVERROR_EAGAIN => Got::More,
            AVERROR_EOF => Got::End,
            code if code < 0 => Got::Failed,
            _ => Got::Frame,
        }
    }

    /// Forgets what it was given, before going elsewhere in the file.
    pub fn flush(&mut self) {
        unsafe { (lib().avcodec_flush_buffers)(self.raw) };
    }

    /// Leaves out pictures that no other needs, to catch up.
    pub fn hurry(&mut self, on: bool) {
        unsafe { (*self.raw).skip_frame = if on { AVDISCARD_NONREF } else { AVDISCARD_DEFAULT } };
    }

    /// The size of the pictures, or of the screen that subtitles were made for.
    pub fn size(&self) -> [u32; 2] {
        unsafe { [(*self.raw).width.max(0) as u32, (*self.raw).height.max(0) as u32] }
    }

    /// Decodes a packet of subtitles and hands what is in it to `show`.
    pub fn subtitle(&mut self, packet: &Packet, show: impl FnOnce(&AVSubtitle)) {
        let mut got = 0;
        unsafe {
            let mut found: AVSubtitle = std::mem::zeroed();
            if (lib().avcodec_decode_subtitle2)(self.raw, &mut found, &mut got, packet.0) >= 0 && got != 0 {
                show(&found);
                (lib().avsubtitle_free)(&mut found);
            }
        }
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        unsafe { (lib().avcodec_free_context)(&mut self.raw) };
    }
}

/// A picture on the graphics card, copied to where the processor can read it. `into` is used again
/// when it fits.
pub fn from_card(frame: &Frame, into: Option<Frame>) -> Option<Frame> {
    let f = frame.get();
    let mut into = into.filter(|i| (i.get().width, i.get().height) == (f.width, f.height)).unwrap_or_else(Frame::new);
    let mut code = unsafe { (lib().av_hwframe_transfer_data)(into.0, frame.0, 0) };
    if code < 0 && !into.is_empty() {
        // The kind of picture has changed.
        into = Frame::new();
        code = unsafe { (lib().av_hwframe_transfer_data)(into.0, frame.0, 0) };
    }
    (code >= 0).then_some(into)
}

/// How the parts of a pixel are stored.
pub fn pixels(format: i32) -> Option<&'static AVPixFmtDescriptor> {
    unsafe { (lib().av_pix_fmt_desc_get)(format).as_ref() }
}

// --- Conversions ---

/// The begin of `AVFrameSideData`: something that a file says of one picture.
#[repr(C)]
pub struct FrameNote {
    kind: c_int,
    data: *const u8,
    size: usize,
}

/// Turns pictures of any kind and size into plain red, green, blue and alpha.
pub struct Scaler(*mut c_void);
unsafe impl Send for Scaler {}

impl Scaler {
    pub fn new() -> Self {
        Self(unsafe { (lib().sws_alloc_context)() })
    }

    pub fn rgba(&mut self, from: &Frame, width: u32, height: u32) -> Option<Frame> {
        self.turn_into(AV_PIX_FMT_RGBA, from, width, height)
    }

    /// The kind of picture that is packed.
    pub fn yuv(&mut self, from: &Frame, width: u32, height: u32) -> Option<Frame> {
        self.turn_into(AV_PIX_FMT_YUV420P, from, width, height)
    }

    fn turn_into(&mut self, format: i32, from: &Frame, width: u32, height: u32) -> Option<Frame> {
        let to = Frame::new();
        unsafe {
            (*to.0).width = width as c_int;
            (*to.0).height = height as c_int;
            (*to.0).format = format;
            // It turns down pictures of two halves, unless the new one is said to be made so too.
            let flags = (*from.0).flags;
            (*from.0).flags &= !AV_FRAME_FLAG_INTERLACED;
            let done = (lib().sws_scale_frame)(self.0, to.0, from.0) >= 0;
            (*from.0).flags = flags;
            if (*from.0).height as u32 == height {
                // The lines are the same, so the halves are still to be told apart.
                (*to.0).flags |= flags & AV_FRAME_FLAG_INTERLACED;
            }
            done.then_some(to)
        }
    }
}

impl Drop for Scaler {
    fn drop(&mut self) {
        unsafe { (lib().sws_free_context)(&mut self.0) };
    }
}

/// Turns sound of any kind into 32-bit samples at the rate and with the channels of the speakers.
pub struct Mixer {
    raw: *mut c_void,
    from: (i32, i32, i32, u64, i32),
    channels: u16,
    rate: u32,
}
unsafe impl Send for Mixer {}

impl Mixer {
    fn kind(f: &AVFrame) -> (i32, i32, i32, u64, i32) {
        (f.format, f.sample_rate, f.ch_layout.order, f.ch_layout.u, f.ch_layout.nb_channels)
    }

    pub fn fits(&self, frame: &Frame, channels: u16, rate: u32) -> bool {
        self.from == Self::kind(frame.get()) && (self.channels, self.rate) == (channels, rate)
    }

    pub fn new(frame: &Frame, channels: u16, rate: u32) -> Option<Self> {
        let f = frame.get();
        unsafe {
            let (mut to, mut plain): (AVChannelLayout, AVChannelLayout) = (std::mem::zeroed(), std::mem::zeroed());
            (lib().av_channel_layout_default)(&mut to, channels as c_int);
            // A file that does not say where its channels belong has them in the usual order.
            (lib().av_channel_layout_default)(&mut plain, f.ch_layout.nb_channels);
            let from = if f.ch_layout.order == 0 { &plain } else { &f.ch_layout };
            let mut raw = null_mut();
            let code = (lib().swr_alloc_set_opts2)(
                &mut raw,
                &to,
                AV_SAMPLE_FMT_FLT,
                rate as c_int,
                from,
                f.format,
                f.sample_rate,
                0,
                null_mut(),
            );
            let mixer = (!raw.is_null()).then_some(Self { raw, from: Self::kind(f), channels, rate })?;
            (code >= 0 && (lib().swr_init)(raw) >= 0).then_some(mixer)
        }
    }

    /// Seconds of sound that went in and has not come out.
    pub fn held(&self) -> f64 {
        unsafe { (lib().swr_get_delay)(self.raw, 1_000_000) as f64 / 1e6 }
    }

    /// The samples of a frame, one channel after the other. `None` gives what is still held.
    pub fn mix(&mut self, frame: Option<&Frame>) -> Vec<f32> {
        let channels = self.channels as usize;
        let count = frame.map_or(0, |f| f.get().nb_samples);
        unsafe {
            let room = (lib().swr_get_out_samples)(self.raw, count).max(0) as usize;
            let mut out = vec![0f32; room * channels];
            let to = [out.as_mut_ptr() as *mut u8];
            let from = frame.map_or(null(), |f| f.get().extended_data as *const *const u8);
            let got = (lib().swr_convert)(self.raw, to.as_ptr(), room as c_int, from, count).max(0) as usize;
            out.truncate(got * channels);
            out
        }
    }
}

impl Drop for Mixer {
    fn drop(&mut self) {
        unsafe { (lib().swr_free)(&mut self.raw) };
    }
}

/// The parts of a subtitle.
pub fn parts(subtitle: &AVSubtitle) -> impl Iterator<Item = &AVSubtitleRect> {
    (0..subtitle.num_rects as usize).filter_map(|i| unsafe { (*subtitle.rects.add(i)).as_ref() })
}

/// The words of a subtitle, without their styles.
pub fn all_words(subtitle: &AVSubtitle) -> String {
    let words = parts(subtitle).filter_map(|r| text(r.ass).map(|t| super::subs::from_ass(&t)).or_else(|| text(r.text)));
    words.filter(|w| !w.is_empty()).collect::<Vec<_>>().join("\n")
}
