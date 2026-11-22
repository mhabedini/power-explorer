/* Prints src/media/ffmpeg/layout.rs: where the fields the player reads lie in FFmpeg's structures,
 * and the values of its constants. FFmpeg keeps these the same within a major version. For a new
 * major version: unpack its headers, then from a Visual Studio command prompt
 *     cl /nologo /I <headers> ffmpeg\layout.c /Fe:layout.exe && layout.exe > src\media\ffmpeg\layout.rs
 */
#include <stddef.h>
#include <stdio.h>
#include <stdlib.h>
#include <libavcodec/avcodec.h>
#include <libavformat/avformat.h>
#include <libavutil/channel_layout.h>
#include <libavutil/display.h>
#include <libavutil/hwcontext.h>
#include <libavutil/pixdesc.h>
#include <libswresample/swresample.h>
#include <libswscale/swscale.h>

static size_t at;
static int pads;

static void start(const char *name) {
    printf("\n#[repr(C)]\n#[derive(Clone, Copy)]\npub struct %s {\n", name);
    at = 0;
    pads = 0;
}

static void field(const char *name, const char *type, size_t offset, size_t size) {
    if (offset < at) {
        fprintf(stderr, "%s lies before the field above it\n", name);
        exit(1);
    }
    if (offset != at) printf("    _%d: [u8; %d],\n", pads++, (int)(offset - at));
    printf("    pub %s: %s,\n", name, type);
    at = offset + size;
}

#define F(s, f, type) field(#f, type, offsetof(s, f), sizeof(((s *)0)->f))
/* A field whose name is a word of Rust. */
#define N(s, f, name, type) field(name, type, offsetof(s, f), sizeof(((s *)0)->f))
#define END(s, whole) do { if (whole && sizeof(s) != at) printf("    _%d: [u8; %d],\n", pads, (int)(sizeof(s) - at)); puts("}"); } while (0)
#define C(name) printf("pub const %s: i32 = %d;\n", #name, (int)(name))

int main(void) {
    puts("//! Written by ffmpeg/layout.c from the headers of FFmpeg. Not to be changed by hand.");
    puts("#![allow(non_camel_case_types, non_upper_case_globals, dead_code)]\n");
    puts("use std::ffi::{c_char, c_int, c_void};\n");
    printf("pub const AVUTIL: u32 = %d;\npub const AVCODEC: u32 = %d;\npub const AVFORMAT: u32 = %d;\n",
           LIBAVUTIL_VERSION_MAJOR, LIBAVCODEC_VERSION_MAJOR, LIBAVFORMAT_VERSION_MAJOR);
    printf("pub const SWRESAMPLE: u32 = %d;\npub const SWSCALE: u32 = %d;\n", LIBSWRESAMPLE_VERSION_MAJOR, LIBSWSCALE_VERSION_MAJOR);
    puts("pub const AV_NOPTS_VALUE: i64 = i64::MIN;");
    C(AV_TIME_BASE);
    C(AVERROR_EOF); C(AVERROR_EXIT); C(AVERROR_INVALIDDATA); C(AVERROR_DECODER_NOT_FOUND); C(AVERROR_DEMUXER_NOT_FOUND);
    C(AVERROR(EAGAIN)); C(AVERROR(ENOENT)); C(AVERROR(EACCES)); C(AVERROR(EIO));
    C(AVMEDIA_TYPE_VIDEO); C(AVMEDIA_TYPE_AUDIO); C(AVMEDIA_TYPE_SUBTITLE);
    C(AVDISCARD_DEFAULT); C(AVDISCARD_ALL); C(AVDISCARD_NONREF);
    C(AV_DISPOSITION_DEFAULT); C(AV_DISPOSITION_FORCED); C(AV_DISPOSITION_ATTACHED_PIC); C(AV_DISPOSITION_HEARING_IMPAIRED); C(AV_DISPOSITION_COMMENT);
    C(AVSEEK_SIZE); C(AVSEEK_FORCE); C(AVINDEX_KEYFRAME); C(AVFMT_TS_DISCONT); C(AV_PKT_FLAG_KEY); C(AVIO_FLAG_READ); C(AVIO_FLAG_WRITE);
    C(AV_CODEC_HW_CONFIG_METHOD_HW_DEVICE_CTX); C(AV_HWDEVICE_TYPE_D3D11VA);
    C(AV_PIX_FMT_NONE); C(AV_PIX_FMT_D3D11); C(AV_PIX_FMT_RGBA); C(AV_PIX_FMT_YUV420P);
    C(AV_PIX_FMT_FLAG_BE); C(AV_PIX_FMT_FLAG_PAL); C(AV_PIX_FMT_FLAG_BITSTREAM); C(AV_PIX_FMT_FLAG_HWACCEL);
    C(AV_PIX_FMT_FLAG_RGB); C(AV_PIX_FMT_FLAG_BAYER); C(AV_PIX_FMT_FLAG_XYZ); C(AV_PIX_FMT_FLAG_FLOAT);
    C(AV_SAMPLE_FMT_FLT); C(AV_SAMPLE_FMT_FLTP); C(AV_PICTURE_TYPE_I); C(AV_CODEC_ID_H264); C(AV_CODEC_ID_AAC); C(AV_FRAME_FLAG_INTERLACED); C(AV_CODEC_PROP_TEXT_SUB); C(AV_CODEC_PROP_BITMAP_SUB);
    C(AV_PKT_DATA_DISPLAYMATRIX); C(AV_PKT_DATA_ENCRYPTION_INIT_INFO); C(AV_FRAME_DATA_DISPLAYMATRIX);
    C(AVCOL_RANGE_JPEG); C(AVCOL_SPC_RGB); C(AVCOL_SPC_BT709); C(AVCOL_SPC_UNSPECIFIED); C(AVCOL_SPC_FCC); C(AVCOL_SPC_BT470BG);
    C(AVCOL_SPC_SMPTE170M); C(AVCOL_SPC_SMPTE240M); C(AVCOL_SPC_YCGCO); C(AVCOL_SPC_BT2020_NCL); C(AVCOL_SPC_BT2020_CL);
    C(AVCOL_PRI_BT2020); C(AVCOL_TRC_SMPTE2084); C(AVCOL_TRC_ARIB_STD_B67);
    C(AVCHROMA_LOC_CENTER); C(AVCHROMA_LOC_TOPLEFT);
    C(SUBTITLE_BITMAP); C(SUBTITLE_TEXT); C(SUBTITLE_ASS); C(SWS_BILINEAR); C(SWS_BICUBIC); C(AV_LOG_QUIET);
    C(AV_CODEC_ID_AV1); C(AV_CODEC_ID_NONE); C(AV_CODEC_ID_RAWVIDEO); C(FF_THREAD_FRAME); C(FF_THREAD_SLICE);

    start("AVRational"); F(AVRational, num, "c_int"); F(AVRational, den, "c_int"); END(AVRational, 1);
    start("AVDictionaryEntry"); F(AVDictionaryEntry, key, "*const c_char"); F(AVDictionaryEntry, value, "*const c_char"); END(AVDictionaryEntry, 1);
    start("AVChannelLayout"); F(AVChannelLayout, order, "c_int"); F(AVChannelLayout, nb_channels, "c_int");
    F(AVChannelLayout, u, "u64"); F(AVChannelLayout, opaque, "*mut c_void"); END(AVChannelLayout, 1);
    start("AVIOInterruptCB"); F(AVIOInterruptCB, callback, "Option<unsafe extern \"C\" fn(*mut c_void) -> c_int>");
    F(AVIOInterruptCB, opaque, "*mut c_void"); END(AVIOInterruptCB, 1);

    start("AVInputFormat"); F(AVInputFormat, name, "*const c_char"); F(AVInputFormat, flags, "c_int"); END(AVInputFormat, 0);
    start("AVIOContext"); F(AVIOContext, buffer, "*mut u8"); F(AVIOContext, eof_reached, "c_int"); F(AVIOContext, error, "c_int"); F(AVIOContext, seekable, "c_int");
    END(AVIOContext, 0);
    start("AVFormatContext"); F(AVFormatContext, iformat, "*const AVInputFormat"); F(AVFormatContext, pb, "*mut AVIOContext"); F(AVFormatContext, nb_streams, "u32"); F(AVFormatContext, streams, "*mut *mut AVStream");
    F(AVFormatContext, start_time, "i64"); F(AVFormatContext, duration, "i64"); F(AVFormatContext, metadata, "*mut c_void");
    F(AVFormatContext, interrupt_callback, "AVIOInterruptCB");
    F(AVFormatContext, opaque, "*mut c_void"); F(AVFormatContext, io_open, "Option<unsafe extern \"C\" fn(*mut AVFormatContext, *mut *mut AVIOContext, *const c_char, c_int, *mut *mut c_void) -> c_int>");
    F(AVFormatContext, io_close2, "Option<unsafe extern \"C\" fn(*mut AVFormatContext, *mut AVIOContext) -> c_int>"); END(AVFormatContext, 0);

    start("AVIndexEntry"); F(AVIndexEntry, pos, "i64"); F(AVIndexEntry, timestamp, "i64"); END(AVIndexEntry, 0);

    start("AVStream"); F(AVStream, index, "c_int"); F(AVStream, codecpar, "*mut AVCodecParameters"); F(AVStream, time_base, "AVRational");
    F(AVStream, start_time, "i64"); F(AVStream, duration, "i64"); F(AVStream, disposition, "c_int"); F(AVStream, discard, "c_int");
    F(AVStream, sample_aspect_ratio, "AVRational"); F(AVStream, metadata, "*mut c_void"); F(AVStream, avg_frame_rate, "AVRational");
    F(AVStream, attached_pic, "AVPacket"); END(AVStream, 0);

    start("AVCodecParameters"); F(AVCodecParameters, codec_type, "c_int"); F(AVCodecParameters, codec_id, "c_int"); F(AVCodecParameters, codec_tag, "u32");
    F(AVCodecParameters, coded_side_data, "*const AVPacketSideData"); F(AVCodecParameters, nb_coded_side_data, "c_int");
    F(AVCodecParameters, format, "c_int"); F(AVCodecParameters, bit_rate, "i64");
    F(AVCodecParameters, width, "c_int"); F(AVCodecParameters, height, "c_int"); F(AVCodecParameters, sample_aspect_ratio, "AVRational");
    F(AVCodecParameters, ch_layout, "AVChannelLayout"); F(AVCodecParameters, sample_rate, "c_int"); END(AVCodecParameters, 0);

    start("AVPacketSideData"); F(AVPacketSideData, data, "*const u8"); F(AVPacketSideData, size, "usize");
    N(AVPacketSideData, type, "kind", "c_int"); END(AVPacketSideData, 1);

    start("AVPacket"); F(AVPacket, buf, "*mut c_void"); F(AVPacket, pts, "i64"); F(AVPacket, dts, "i64"); F(AVPacket, data, "*mut u8"); F(AVPacket, size, "c_int");
    F(AVPacket, stream_index, "c_int"); F(AVPacket, flags, "c_int"); F(AVPacket, duration, "i64"); F(AVPacket, pos, "i64"); END(AVPacket, 1);

    start("AVFrame"); F(AVFrame, data, "[*mut u8; 8]"); F(AVFrame, linesize, "[c_int; 8]"); F(AVFrame, extended_data, "*mut *mut u8");
    F(AVFrame, width, "c_int"); F(AVFrame, height, "c_int"); F(AVFrame, nb_samples, "c_int"); F(AVFrame, format, "c_int"); F(AVFrame, pict_type, "c_int");
    F(AVFrame, sample_aspect_ratio, "AVRational"); F(AVFrame, pts, "i64"); F(AVFrame, sample_rate, "c_int"); F(AVFrame, buf, "[*mut c_void; 8]");
    F(AVFrame, flags, "c_int"); F(AVFrame, color_range, "c_int"); F(AVFrame, color_primaries, "c_int"); F(AVFrame, color_trc, "c_int");
    F(AVFrame, colorspace, "c_int"); F(AVFrame, chroma_location, "c_int"); F(AVFrame, best_effort_timestamp, "i64");
    F(AVFrame, hw_frames_ctx, "*mut c_void"); F(AVFrame, ch_layout, "AVChannelLayout"); F(AVFrame, duration, "i64"); END(AVFrame, 0);

    start("AVCodecContext"); F(AVCodecContext, opaque, "*mut c_void"); F(AVCodecContext, pkt_timebase, "AVRational"); F(AVCodecContext, width, "c_int"); F(AVCodecContext, height, "c_int");
    F(AVCodecContext, pix_fmt, "c_int"); F(AVCodecContext, get_format, "Option<unsafe extern \"C\" fn(*mut AVCodecContext, *const c_int) -> c_int>");
    F(AVCodecContext, hw_device_ctx, "*mut c_void");
    F(AVCodecContext, thread_count, "c_int"); F(AVCodecContext, skip_frame, "c_int"); END(AVCodecContext, 0);

    start("AVCodec"); F(AVCodec, name, "*const c_char"); F(AVCodec, long_name, "*const c_char"); N(AVCodec, type, "kind", "c_int"); F(AVCodec, id, "c_int"); END(AVCodec, 0);
    start("AVCodecDescriptor"); F(AVCodecDescriptor, id, "c_int"); N(AVCodecDescriptor, type, "kind", "c_int"); F(AVCodecDescriptor, name, "*const c_char");
    F(AVCodecDescriptor, long_name, "*const c_char"); F(AVCodecDescriptor, props, "c_int"); END(AVCodecDescriptor, 0);
    start("AVCodecHWConfig"); F(AVCodecHWConfig, pix_fmt, "c_int"); F(AVCodecHWConfig, methods, "c_int"); F(AVCodecHWConfig, device_type, "c_int"); END(AVCodecHWConfig, 1);

    start("AVSubtitle"); F(AVSubtitle, format, "u16"); F(AVSubtitle, start_display_time, "u32"); F(AVSubtitle, end_display_time, "u32");
    F(AVSubtitle, num_rects, "u32"); F(AVSubtitle, rects, "*mut *mut AVSubtitleRect"); F(AVSubtitle, pts, "i64"); END(AVSubtitle, 1);
    start("AVSubtitleRect"); F(AVSubtitleRect, x, "c_int"); F(AVSubtitleRect, y, "c_int"); F(AVSubtitleRect, w, "c_int"); F(AVSubtitleRect, h, "c_int");
    F(AVSubtitleRect, nb_colors, "c_int"); F(AVSubtitleRect, data, "[*mut u8; 4]"); F(AVSubtitleRect, linesize, "[c_int; 4]");
    N(AVSubtitleRect, type, "kind", "c_int"); F(AVSubtitleRect, text, "*const c_char"); F(AVSubtitleRect, ass, "*const c_char"); END(AVSubtitleRect, 1);

    start("AVComponentDescriptor"); F(AVComponentDescriptor, plane, "c_int"); F(AVComponentDescriptor, step, "c_int"); F(AVComponentDescriptor, offset, "c_int");
    F(AVComponentDescriptor, shift, "c_int"); F(AVComponentDescriptor, depth, "c_int"); END(AVComponentDescriptor, 1);
    start("AVPixFmtDescriptor"); F(AVPixFmtDescriptor, name, "*const c_char"); F(AVPixFmtDescriptor, nb_components, "u8");
    F(AVPixFmtDescriptor, log2_chroma_w, "u8"); F(AVPixFmtDescriptor, log2_chroma_h, "u8"); F(AVPixFmtDescriptor, flags, "u64");
    F(AVPixFmtDescriptor, comp, "[AVComponentDescriptor; 4]"); END(AVPixFmtDescriptor, 0);
    return 0;
}
