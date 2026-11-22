//! Written by ffmpeg/layout.c from the headers of FFmpeg. Not to be changed by hand.
#![allow(non_camel_case_types, non_upper_case_globals, dead_code)]

use std::ffi::{c_char, c_int, c_void};

pub const AVUTIL: u32 = 61;
pub const AVCODEC: u32 = 63;
pub const AVFORMAT: u32 = 63;
pub const SWRESAMPLE: u32 = 7;
pub const SWSCALE: u32 = 10;
pub const AV_NOPTS_VALUE: i64 = i64::MIN;
pub const AV_TIME_BASE: i32 = 1000000;
pub const AVERROR_EOF: i32 = -541478725;
pub const AVERROR_EXIT: i32 = -1414092869;
pub const AVERROR_INVALIDDATA: i32 = -1094995529;
pub const AVERROR_DECODER_NOT_FOUND: i32 = -1128613112;
pub const AVERROR_DEMUXER_NOT_FOUND: i32 = -1296385272;
pub const AVERROR_EAGAIN: i32 = -11;
pub const AVERROR_ENOENT: i32 = -2;
pub const AVERROR_EACCES: i32 = -13;
pub const AVERROR_EIO: i32 = -5;
pub const AVMEDIA_TYPE_VIDEO: i32 = 0;
pub const AVMEDIA_TYPE_AUDIO: i32 = 1;
pub const AVMEDIA_TYPE_SUBTITLE: i32 = 3;
pub const AVDISCARD_DEFAULT: i32 = 0;
pub const AVDISCARD_ALL: i32 = 48;
pub const AVDISCARD_NONREF: i32 = 8;
pub const AV_DISPOSITION_DEFAULT: i32 = 1;
pub const AV_DISPOSITION_FORCED: i32 = 64;
pub const AV_DISPOSITION_ATTACHED_PIC: i32 = 1024;
pub const AV_DISPOSITION_HEARING_IMPAIRED: i32 = 128;
pub const AV_DISPOSITION_COMMENT: i32 = 8;
pub const AVSEEK_SIZE: i32 = 65536;
pub const AVSEEK_FORCE: i32 = 131072;
pub const AVINDEX_KEYFRAME: i32 = 1;
pub const AVFMT_TS_DISCONT: i32 = 512;
pub const AV_PKT_FLAG_KEY: i32 = 1;
pub const AVIO_FLAG_READ: i32 = 1;
pub const AVIO_FLAG_WRITE: i32 = 2;
pub const AV_CODEC_HW_CONFIG_METHOD_HW_DEVICE_CTX: i32 = 1;
pub const AV_HWDEVICE_TYPE_D3D11VA: i32 = 7;
pub const AV_PIX_FMT_NONE: i32 = -1;
pub const AV_PIX_FMT_D3D11: i32 = 171;
pub const AV_PIX_FMT_RGBA: i32 = 26;
pub const AV_PIX_FMT_YUV420P: i32 = 0;
pub const AV_PIX_FMT_FLAG_BE: i32 = 1;
pub const AV_PIX_FMT_FLAG_PAL: i32 = 2;
pub const AV_PIX_FMT_FLAG_BITSTREAM: i32 = 4;
pub const AV_PIX_FMT_FLAG_HWACCEL: i32 = 8;
pub const AV_PIX_FMT_FLAG_RGB: i32 = 32;
pub const AV_PIX_FMT_FLAG_BAYER: i32 = 256;
pub const AV_PIX_FMT_FLAG_XYZ: i32 = 1024;
pub const AV_PIX_FMT_FLAG_FLOAT: i32 = 512;
pub const AV_SAMPLE_FMT_FLT: i32 = 3;
pub const AV_SAMPLE_FMT_FLTP: i32 = 8;
pub const AV_PICTURE_TYPE_I: i32 = 1;
pub const AV_CODEC_ID_H264: i32 = 27;
pub const AV_CODEC_ID_AAC: i32 = 86018;
pub const AV_FRAME_FLAG_INTERLACED: i32 = 8;
pub const AV_CODEC_PROP_TEXT_SUB: i32 = 131072;
pub const AV_CODEC_PROP_BITMAP_SUB: i32 = 65536;
pub const AV_PKT_DATA_DISPLAYMATRIX: i32 = 5;
pub const AV_PKT_DATA_ENCRYPTION_INIT_INFO: i32 = 24;
pub const AV_FRAME_DATA_DISPLAYMATRIX: i32 = 6;
pub const AVCOL_RANGE_JPEG: i32 = 2;
pub const AVCOL_SPC_RGB: i32 = 0;
pub const AVCOL_SPC_BT709: i32 = 1;
pub const AVCOL_SPC_UNSPECIFIED: i32 = 2;
pub const AVCOL_SPC_FCC: i32 = 4;
pub const AVCOL_SPC_BT470BG: i32 = 5;
pub const AVCOL_SPC_SMPTE170M: i32 = 6;
pub const AVCOL_SPC_SMPTE240M: i32 = 7;
pub const AVCOL_SPC_YCGCO: i32 = 8;
pub const AVCOL_SPC_BT2020_NCL: i32 = 9;
pub const AVCOL_SPC_BT2020_CL: i32 = 10;
pub const AVCOL_PRI_BT2020: i32 = 9;
pub const AVCOL_TRC_SMPTE2084: i32 = 16;
pub const AVCOL_TRC_ARIB_STD_B67: i32 = 18;
pub const AVCHROMA_LOC_CENTER: i32 = 2;
pub const AVCHROMA_LOC_TOPLEFT: i32 = 3;
pub const SUBTITLE_BITMAP: i32 = 1;
pub const SUBTITLE_TEXT: i32 = 2;
pub const SUBTITLE_ASS: i32 = 3;
pub const SWS_BILINEAR: i32 = 2;
pub const SWS_BICUBIC: i32 = 4;
pub const AV_LOG_QUIET: i32 = -8;
pub const AV_CODEC_ID_AV1: i32 = 222;
pub const AV_CODEC_ID_NONE: i32 = 0;
pub const AV_CODEC_ID_RAWVIDEO: i32 = 13;
pub const FF_THREAD_FRAME: i32 = 1;
pub const FF_THREAD_SLICE: i32 = 2;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct AVRational {
    pub num: c_int,
    pub den: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct AVDictionaryEntry {
    pub key: *const c_char,
    pub value: *const c_char,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct AVChannelLayout {
    pub order: c_int,
    pub nb_channels: c_int,
    pub u: u64,
    pub opaque: *mut c_void,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct AVIOInterruptCB {
    pub callback: Option<unsafe extern "C" fn(*mut c_void) -> c_int>,
    pub opaque: *mut c_void,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct AVInputFormat {
    pub name: *const c_char,
    _0: [u8; 8],
    pub flags: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct AVIOContext {
    _0: [u8; 8],
    pub buffer: *mut u8,
    _1: [u8; 64],
    pub eof_reached: c_int,
    pub error: c_int,
    _2: [u8; 48],
    pub seekable: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct AVFormatContext {
    _0: [u8; 8],
    pub iformat: *const AVInputFormat,
    _1: [u8; 16],
    pub pb: *mut AVIOContext,
    _2: [u8; 4],
    pub nb_streams: u32,
    pub streams: *mut *mut AVStream,
    _3: [u8; 40],
    pub start_time: i64,
    pub duration: i64,
    _4: [u8; 80],
    pub metadata: *mut c_void,
    _5: [u8; 16],
    pub interrupt_callback: AVIOInterruptCB,
    _6: [u8; 184],
    pub opaque: *mut c_void,
    _7: [u8; 24],
    pub io_open: Option<unsafe extern "C" fn(*mut AVFormatContext, *mut *mut AVIOContext, *const c_char, c_int, *mut *mut c_void) -> c_int>,
    pub io_close2: Option<unsafe extern "C" fn(*mut AVFormatContext, *mut AVIOContext) -> c_int>,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct AVIndexEntry {
    pub pos: i64,
    pub timestamp: i64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct AVStream {
    _0: [u8; 8],
    pub index: c_int,
    _1: [u8; 4],
    pub codecpar: *mut AVCodecParameters,
    _2: [u8; 8],
    pub time_base: AVRational,
    pub start_time: i64,
    pub duration: i64,
    _3: [u8; 8],
    pub disposition: c_int,
    pub discard: c_int,
    pub sample_aspect_ratio: AVRational,
    pub metadata: *mut c_void,
    pub avg_frame_rate: AVRational,
    pub attached_pic: AVPacket,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct AVCodecParameters {
    pub codec_type: c_int,
    pub codec_id: c_int,
    pub codec_tag: u32,
    _0: [u8; 20],
    pub coded_side_data: *const AVPacketSideData,
    pub nb_coded_side_data: c_int,
    pub format: c_int,
    pub bit_rate: i64,
    _1: [u8; 16],
    pub width: c_int,
    pub height: c_int,
    pub sample_aspect_ratio: AVRational,
    _2: [u8; 40],
    pub ch_layout: AVChannelLayout,
    pub sample_rate: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct AVPacketSideData {
    pub data: *const u8,
    pub size: usize,
    pub kind: c_int,
    _0: [u8; 4],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct AVPacket {
    pub buf: *mut c_void,
    pub pts: i64,
    pub dts: i64,
    pub data: *mut u8,
    pub size: c_int,
    pub stream_index: c_int,
    pub flags: c_int,
    _0: [u8; 20],
    pub duration: i64,
    pub pos: i64,
    _1: [u8; 24],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct AVFrame {
    pub data: [*mut u8; 8],
    pub linesize: [c_int; 8],
    pub extended_data: *mut *mut u8,
    pub width: c_int,
    pub height: c_int,
    pub nb_samples: c_int,
    pub format: c_int,
    pub pict_type: c_int,
    pub sample_aspect_ratio: AVRational,
    _0: [u8; 4],
    pub pts: i64,
    _1: [u8; 36],
    pub sample_rate: c_int,
    pub buf: [*mut c_void; 8],
    _2: [u8; 28],
    pub flags: c_int,
    pub color_range: c_int,
    pub color_primaries: c_int,
    pub color_trc: c_int,
    pub colorspace: c_int,
    pub chroma_location: c_int,
    _3: [u8; 4],
    pub best_effort_timestamp: i64,
    _4: [u8; 16],
    pub hw_frames_ctx: *mut c_void,
    _5: [u8; 48],
    pub ch_layout: AVChannelLayout,
    pub duration: i64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct AVCodecContext {
    _0: [u8; 48],
    pub opaque: *mut c_void,
    _1: [u8; 36],
    pub pkt_timebase: AVRational,
    _2: [u8; 12],
    pub width: c_int,
    pub height: c_int,
    _3: [u8; 16],
    pub pix_fmt: c_int,
    _4: [u8; 52],
    pub get_format: Option<unsafe extern "C" fn(*mut AVCodecContext, *const c_int) -> c_int>,
    _5: [u8; 360],
    pub hw_device_ctx: *mut c_void,
    _6: [u8; 88],
    pub thread_count: c_int,
    _7: [u8; 44],
    pub skip_frame: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct AVCodec {
    pub name: *const c_char,
    pub long_name: *const c_char,
    pub kind: c_int,
    pub id: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct AVCodecDescriptor {
    pub id: c_int,
    pub kind: c_int,
    pub name: *const c_char,
    pub long_name: *const c_char,
    pub props: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct AVCodecHWConfig {
    pub pix_fmt: c_int,
    pub methods: c_int,
    pub device_type: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct AVSubtitle {
    pub format: u16,
    _0: [u8; 2],
    pub start_display_time: u32,
    pub end_display_time: u32,
    pub num_rects: u32,
    pub rects: *mut *mut AVSubtitleRect,
    pub pts: i64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct AVSubtitleRect {
    pub x: c_int,
    pub y: c_int,
    pub w: c_int,
    pub h: c_int,
    pub nb_colors: c_int,
    _0: [u8; 4],
    pub data: [*mut u8; 4],
    pub linesize: [c_int; 4],
    _1: [u8; 4],
    pub kind: c_int,
    pub text: *const c_char,
    pub ass: *const c_char,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct AVComponentDescriptor {
    pub plane: c_int,
    pub step: c_int,
    pub offset: c_int,
    pub shift: c_int,
    pub depth: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct AVPixFmtDescriptor {
    pub name: *const c_char,
    pub nb_components: u8,
    pub log2_chroma_w: u8,
    pub log2_chroma_h: u8,
    _0: [u8; 5],
    pub flags: u64,
    pub comp: [AVComponentDescriptor; 4],
}
