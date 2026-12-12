//! Packs sound and pictures, for the talk in a room of Watch Together, and unpacks what comes without a file.

use super::*;

/// What a packed picture or stretch of sound is, apart from its bytes.
pub struct Packed {
    pub bytes: Vec<u8>,
    /// It can be unpacked without the ones before.
    pub key: bool,
}

pub struct Encoder {
    raw: *mut AVCodecContext,
}
unsafe impl Send for Encoder {}

impl Encoder {
    /// One channel, as AAC. Each frame has 1024 samples.
    pub fn sound(rate: i32, bits: i64) -> Result<Self, i32> {
        let fill = |p: &mut AVCodecParameters| unsafe {
            (p.codec_type, p.format, p.sample_rate) = (AVMEDIA_TYPE_AUDIO, AV_SAMPLE_FMT_FLTP, rate);
            (lib().av_channel_layout_default)(&mut p.ch_layout, 1);
        };
        Self::open(c"aac", bits, &fill, &[(c"time_base", &format!("1/{rate}"))])
    }

    /// Pictures as H.264, of the simple kind that every phone can unpack.
    pub fn pictures(width: i32, height: i32, a_second: i32, bits: i64) -> Result<Self, i32> {
        let fill = |p: &mut AVCodecParameters| (p.codec_type, p.format, p.width, p.height) = (AVMEDIA_TYPE_VIDEO, AV_PIX_FMT_YUV420P, width, height);
        let (base, rate, every) = (format!("1/{a_second}"), bits.to_string(), (a_second * 4).to_string());
        let plain = [(c"time_base", &*base), (c"b", &*rate), (c"g", &*every)];
        let own = [&plain[..], &[(c"profile", "constrained_baseline"), (c"rc_mode", "bitrate"), (c"allow_skip_frames", "1"), (c"maxrate", &*rate)]].concat();
        // Windows' own is the one that is left when the other is missing.
        Self::open(c"libopenh264", bits, &fill, &own).or_else(|_| Self::open(c"h264_mf", bits, &fill, &plain))
    }

    fn open(name: &CStr, bits: i64, fill: &dyn Fn(&mut AVCodecParameters), options: &[(&CStr, &str)]) -> Result<Self, i32> {
        let lib = find().ok_or(AVERROR_DECODER_NOT_FOUND)?;
        unsafe {
            let codec = (lib.avcodec_find_encoder_by_name)(name.as_ptr());
            let id = codec.as_ref().ok_or(AVERROR_DECODER_NOT_FOUND)?.id;
            let encoder = Self { raw: (lib.avcodec_alloc_context3)(codec) };
            let mut of = Parameters { raw: (lib.avcodec_parameters_alloc)(), base: AVRational { num: 0, den: 1 } };
            let p = &mut *of.raw;
            (p.codec_id, p.bit_rate) = (id, bits);
            fill(p);
            let code = (lib.avcodec_parameters_to_context)(encoder.raw, of.raw);
            of.base.num = 1;
            if code < 0 {
                return Err(code);
            }
            let mut dict = null_mut();
            for (key, value) in options {
                if let Ok(value) = CString::new(*value) {
                    (lib.av_dict_set)(&mut dict, key.as_ptr(), value.as_ptr(), 0);
                }
            }
            let code = (lib.avcodec_open2)(encoder.raw, codec, &mut dict);
            (lib.av_dict_free)(&mut dict);
            if code < 0 { Err(code) } else { Ok(encoder) }
        }
    }

    /// Packs a frame. `at` counts frames of pictures, or samples. `key` asks for one that stands alone.
    pub fn pack(&mut self, frame: &Frame, at: i64, key: bool) -> Result<Vec<Packed>, i32> {
        let mut out = Vec::new();
        unsafe {
            ((*frame.0).pts, (*frame.0).pict_type) = (at, if key { AV_PICTURE_TYPE_I } else { 0 });
            let code = (lib().avcodec_send_frame)(self.raw, frame.0);
            if code < 0 {
                return Err(code);
            }
            loop {
                let packet = Packet::new();
                if (lib().avcodec_receive_packet)(self.raw, packet.0) < 0 {
                    return Ok(out);
                }
                out.push(Packed { bytes: packet.bytes().to_vec(), key: packet.get().flags & AV_PKT_FLAG_KEY != 0 });
            }
        }
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        unsafe { (lib().avcodec_free_context)(&mut self.raw) };
    }
}

impl Packet {
    pub fn bytes(&self) -> &[u8] {
        let p = self.get();
        if p.data.is_null() { &[] } else { unsafe { std::slice::from_raw_parts(p.data, p.size.max(0) as usize) } }
    }

    /// One with these bytes, which lie in no file.
    pub fn holding(bytes: &[u8]) -> Option<Self> {
        let packet = Self::new();
        unsafe {
            if (lib().av_new_packet)(packet.0, bytes.len() as c_int) < 0 {
                return None;
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), (*packet.0).data, bytes.len());
        }
        Some(packet)
    }
}

impl Decoder {
    /// For what comes without a file: H.264 with its heads in it, or AAC with one channel.
    pub fn plain(id: i32, rate: i32) -> Result<Self, i32> {
        let lib = find().ok_or(AVERROR_DECODER_NOT_FOUND)?;
        let of = Parameters { raw: unsafe { (lib.avcodec_parameters_alloc)() }, base: AVRational { num: 1, den: 1000 } };
        let p = unsafe { &mut *of.raw };
        p.codec_id = id;
        if rate > 0 {
            (p.codec_type, p.sample_rate) = (AVMEDIA_TYPE_AUDIO, rate);
            unsafe { (lib.av_channel_layout_default)(&mut p.ch_layout, 1) };
        } else {
            p.codec_type = AVMEDIA_TYPE_VIDEO;
        }
        Self::open(&of, How::One)
    }
}

impl Frame {
    /// A stretch of sound with one channel.
    pub fn of_sound(samples: &[f32], rate: i32) -> Option<Self> {
        let frame = Self::new();
        unsafe {
            let f = &mut *frame.0;
            (f.format, f.sample_rate, f.nb_samples) = (AV_SAMPLE_FMT_FLTP, rate, samples.len() as c_int);
            (lib().av_channel_layout_default)(&mut f.ch_layout, 1);
            if (lib().av_frame_get_buffer)(frame.0, 0) < 0 {
                return None;
            }
            std::ptr::copy_nonoverlapping(samples.as_ptr(), f.data[0] as *mut f32, samples.len());
        }
        Some(frame)
    }

    /// A picture of red, green, blue and alpha.
    pub fn of_picture(bytes: &[u8], width: usize, height: usize) -> Option<Self> {
        let frame = Self::new();
        if bytes.len() < width * height * 4 {
            return None;
        }
        unsafe {
            let f = &mut *frame.0;
            (f.format, f.width, f.height) = (AV_PIX_FMT_RGBA, width as c_int, height as c_int);
            if (lib().av_frame_get_buffer)(frame.0, 0) < 0 {
                return None;
            }
            for row in 0..height {
                let to = f.data[0].offset(row as isize * f.linesize[0] as isize);
                std::ptr::copy_nonoverlapping(bytes.as_ptr().add(row * width * 4), to, width * 4);
            }
        }
        Some(frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sound_comes_back() {
        let (mut encoder, mut decoder) = (Encoder::sound(48_000, 64_000).unwrap(), Decoder::plain(AV_CODEC_ID_AAC, 48_000).unwrap());
        let tone: Vec<f32> = (0..1024 * 40).map(|i| (i as f32 * 440.0 / 48_000.0 * std::f32::consts::TAU).sin() * 0.5).collect();
        let (mut back, mut size, mut mixer) = (Vec::new(), 0, None);
        for (i, part) in tone.chunks(1024).enumerate() {
            for packed in encoder.pack(&Frame::of_sound(part, 48_000).unwrap(), i as i64 * 1024, false).unwrap() {
                size += packed.bytes.len();
                decoder.send(Some(&Packet::holding(&packed.bytes).unwrap())).unwrap();
                let mut frame = Frame::new();
                while matches!(decoder.receive(&mut frame), Got::Frame) {
                    back.extend(mixer.get_or_insert_with(|| Mixer::new(&frame, 1, 48_000).unwrap()).mix(Some(&frame)));
                }
            }
        }
        let loud = |s: &[f32]| (s.iter().map(|v| v * v).sum::<f32>() / s.len() as f32).sqrt();
        println!("{} samples, {size} bytes", back.len());
        assert!(back.len() > 1024 * 36 && (loud(&back[4096..]) - loud(&tone)).abs() < 0.03 && size < 12_000);
    }

    #[test]
    fn pictures_come_back() {
        let (w, h) = (640, 360);
        let picture = |n: usize| -> Vec<u8> { (0..w * h).flat_map(|i| [((i % w + n * 8) / 3) as u8, (i / w / 2) as u8, 90, 255]).collect() };
        let (mut encoder, mut decoder) = (Encoder::pictures(w as i32, h as i32, 15, 300_000).unwrap(), Decoder::plain(AV_CODEC_ID_H264, 0).unwrap());
        let (mut there, mut back, mut keys, mut size, mut seen) = (Scaler::new(), Scaler::new(), Vec::new(), 0, 0);
        for n in 0..45 {
            let yuv = there.yuv(&Frame::of_picture(&picture(n), w, h).unwrap(), w as u32, h as u32).unwrap();
            for packed in encoder.pack(&yuv, n as i64, n == 30).unwrap() {
                size += packed.bytes.len();
                if packed.key {
                    keys.push(n);
                }
                decoder.send(Some(&Packet::holding(&packed.bytes).unwrap())).unwrap();
                let mut frame = Frame::new();
                while matches!(decoder.receive(&mut frame), Got::Frame) {
                    seen += 1;
                    let rgba = back.rgba(&frame, w as u32, h as u32).unwrap();
                    let at = |x: usize, y: usize| unsafe { *rgba.get().data[0].add(y * rgba.get().linesize[0] as usize + x * 4 + 1) } as i32;
                    assert!((at(320, 40) - 20).abs() < 14 && (at(320, 300) - 150).abs() < 14, "{} {}", at(320, 40), at(320, 300));
                }
            }
        }
        println!("{seen} pictures, keys {keys:?}, {size} bytes in 3 seconds");
        assert!(seen >= 40 && keys == [0, 30] && size < 180_000);
    }
}

/// Files with pictures, for the tests of the Viewer.
#[cfg(test)]
pub mod samples {
    use super::*;

    pub type Rgba<'a> = (&'a [u8], usize, usize);

    fn format(name: &str) -> i32 {
        (0..400).find(|n| pixels(*n).and_then(|d| text(d.name)).as_deref() == Some(name)).unwrap_or_else(|| panic!("no {name}"))
    }

    fn encoder(name: &CStr, format: i32, (_, w, h): Rgba) -> Option<Encoder> {
        let fill = |p: &mut AVCodecParameters| (p.codec_type, p.format, p.width, p.height) = (AVMEDIA_TYPE_VIDEO, format, w as c_int, h as c_int);
        Encoder::open(name, 0, &fill, &[(c"time_base", "1/10"), (c"flags", "+global_header"), (c"strict", "-2")]).ok()
    }

    fn feed(encoder: &Encoder, frame: Option<&Frame>) -> Vec<Packet> {
        let mut out = Vec::new();
        unsafe {
            (lib().avcodec_send_frame)(encoder.raw, frame.map_or(null(), |f| f.0));
            loop {
                let packet = Packet::new();
                if (lib().avcodec_receive_packet)(encoder.raw, packet.0) < 0 {
                    return out;
                }
                out.push(packet);
            }
        }
    }

    fn frames(of: &[Rgba], format: i32) -> Vec<Frame> {
        of.iter()
            .enumerate()
            .map(|(n, (bytes, w, h))| {
                let plain = Frame::of_picture(bytes, *w, *h).unwrap();
                let frame = Scaler::new().turn_into(format, &plain, *w as u32, *h as u32).unwrap();
                unsafe { ((*frame.0).pts, (*frame.0).duration) = (n as i64, 1) };
                frame
            })
            .collect()
    }

    /// What the encoder makes of one picture, which for most kinds is the whole file.
    pub fn still(name: &CStr, as_format: &str, picture: Rgba) -> Option<Vec<u8>> {
        let as_format = format(as_format);
        let encoder = encoder(name, as_format, picture)?;
        let frame = frames(&[picture], as_format).pop()?;
        let mut packets = feed(&encoder, Some(&frame));
        packets.extend(feed(&encoder, None));
        let bytes: Vec<u8> = packets.iter().flat_map(|p| p.bytes()).copied().collect();
        (!bytes.is_empty()).then_some(bytes)
    }

    /// Several pictures in a file, a tenth of a second each. False when there is no such encoder.
    pub fn moving(path: &str, kind: &CStr, name: &CStr, as_format: &str, pictures: &[Rgba]) -> bool {
        let as_format = format(as_format);
        let Some(encoder) = encoder(name, as_format, pictures[0]) else { return false };
        let lib = lib();
        let ok = |code: c_int| assert!(code >= 0, "{path}: {}", meaning(code));
        unsafe {
            let name = CString::new(format!("file:{path}")).unwrap();
            let mut raw = null_mut();
            ok((lib.avformat_alloc_output_context2)(&mut raw, null(), kind.as_ptr(), name.as_ptr()));
            let stream = &mut *(lib.avformat_new_stream)(raw, null());
            ok((lib.avcodec_parameters_from_context)(stream.codecpar, encoder.raw));
            let base = AVRational { num: 1, den: 10 };
            stream.time_base = base;
            ok((lib.avio_open)(&mut (*raw).pb, name.as_ptr(), AVIO_FLAG_WRITE));
            ok((lib.avformat_write_header)(raw, null_mut()));
            let mut packets: Vec<Packet> = frames(pictures, as_format).iter().flat_map(|f| feed(&encoder, Some(f))).collect();
            packets.extend(feed(&encoder, None));
            for packet in packets {
                (lib.av_packet_rescale_ts)(packet.0, base, (**(*raw).streams).time_base);
                ok((lib.av_interleaved_write_frame)(raw, packet.0));
            }
            ok((lib.av_write_trailer)(raw));
            (lib.avio_closep)(&mut (*raw).pb);
            (lib.avformat_free_context)(raw);
        }
        true
    }
}
