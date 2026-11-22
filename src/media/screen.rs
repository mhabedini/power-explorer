//! Shows decoded pictures. Their planes go to the graphics card as they are, and a small shader
//! makes the colours there: of any usual way to store them, HDR and turned phone videos as well.

use super::ffmpeg::{self, Frame, layout::*};
use eframe::egui;
use eframe::egui_wgpu::RenderState;
use eframe::wgpu::{self, util::DeviceExt};
use std::ffi::CStr;
use std::time::Duration;

/// Three planes, two with the colours side by side, ready colours, or brightness alone.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Layout {
    Three = 0,
    Two = 1,
    Colours = 2,
    Grey = 3,
}

/// How a kind of picture lies in memory.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Stored {
    layout: Layout,
    /// Bytes for one number.
    bytes: u32,
    /// Bits below the number, and in it.
    down: u32,
    depth: u32,
    /// The colours have this many times fewer samples, as powers of two.
    fewer: [u32; 2],
    /// An old name for a picture that uses all numbers from black to white.
    full: bool,
}

const COLOURS: Stored = Stored { layout: Layout::Colours, bytes: 1, down: 0, depth: 8, fewer: [0, 0], full: true };

impl Stored {
    /// `None` for what the shader does not read, which is converted first.
    fn of(format: i32) -> Option<Self> {
        if format == AV_PIX_FMT_RGBA {
            return Some(COLOURS);
        }
        let d = ffmpeg::pixels(format)?;
        let odd = AV_PIX_FMT_FLAG_BE
            | AV_PIX_FMT_FLAG_PAL
            | AV_PIX_FMT_FLAG_BITSTREAM
            | AV_PIX_FMT_FLAG_HWACCEL
            | AV_PIX_FMT_FLAG_RGB
            | AV_PIX_FMT_FLAG_BAYER
            | AV_PIX_FMT_FLAG_XYZ
            | AV_PIX_FMT_FLAG_FLOAT;
        let [y, u, v, _] = &d.comp;
        let bytes = if y.depth + y.shift > 8 { 2 } else { 1 };
        if d.flags & odd as u64 != 0 || y.depth < 8 || y.depth + y.shift > 16 || (y.plane, y.step, y.offset) != (0, bytes, 0) {
            return None;
        }
        let alike = (u.depth, u.shift, v.depth, v.shift) == (y.depth, y.shift, y.depth, y.shift);
        let layout = match (d.nb_components, (u.plane, u.step, u.offset), (v.plane, v.step, v.offset)) {
            (1, ..) => Layout::Grey,
            (3.., (1, s, 0), (2, t, 0)) if alike && s == bytes && t == bytes => Layout::Three,
            (3, (1, s, 0), (1, t, o)) if alike && s == 2 * bytes && t == s && o == bytes => Layout::Two,
            _ => return None,
        };
        let full = !d.name.is_null() && unsafe { CStr::from_ptr(d.name) }.to_bytes().starts_with(b"yuvj");
        Some(Self {
            layout,
            bytes: bytes as u32,
            down: y.shift as u32,
            depth: y.depth as u32,
            fewer: [d.log2_chroma_w as u32, d.log2_chroma_h as u32],
            full,
        })
    }

    /// Of each plane: the numbers for one pixel, and its size in pixels.
    fn planes(&self, [w, h]: [u32; 2]) -> Vec<(u32, [u32; 2])> {
        let less = [w.div_ceil(1 << self.fewer[0]), h.div_ceil(1 << self.fewer[1])];
        match self.layout {
            Layout::Three => vec![(1, [w, h]), (1, less), (1, less)],
            Layout::Two => vec![(1, [w, h]), (2, less)],
            Layout::Colours => vec![(4, [w, h])],
            Layout::Grey => vec![(1, [w, h])],
        }
    }
}

/// The picture can go to the card as it is.
pub fn takes(format: i32) -> bool {
    Stored::of(format).is_some()
}

/// How a picture is to be shown, taken from the frame as it was decoded.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Look {
    /// Clockwise, as the camera was held.
    angle: u32,
    /// Width of one pixel, where its height is one.
    pixel: f32,
    range: i32,
    space: i32,
    primaries: i32,
    transfer: i32,
    siting: i32,
    woven: bool,
}

impl Look {
    /// `pixel` is the shape of a pixel as the file says it, which goes before the frame's own.
    pub fn of(frame: &Frame, pixel: AVRational, angle: u32) -> Self {
        let f = frame.get();
        let shape = |r: AVRational| (r.num > 0 && r.den > 0).then(|| (r.num as f32 / r.den as f32).clamp(0.1, 10.0));
        Self {
            angle,
            pixel: shape(pixel).or_else(|| shape(f.sample_aspect_ratio)).unwrap_or(1.0),
            range: f.color_range,
            space: f.colorspace,
            primaries: f.color_primaries,
            transfer: f.color_trc,
            siting: f.chroma_location,
            woven: f.flags & AV_FRAME_FLAG_INTERLACED != 0,
        }
    }

    /// The size on the screen of a picture that is stored in this one.
    fn shown(&self, [w, h]: [u32; 2]) -> [u32; 2] {
        let wide = ((w as f32 * self.pixel).round() as u32).max(1);
        if self.angle % 180 == 90 { [h, wide] } else { [wide, h] }
    }
}

/// What the shader reads. The order is that of `Numbers` in it.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Numbers {
    rows: [[f32; 4]; 3],
    luma: [f32; 2],
    chroma: [f32; 2],
    shift: [f32; 2],
    out: [f32; 2],
    turn: u32,
    kind: u32,
    down: u32,
    scale: f32,
    woven: u32,
    light: u32,
    wide: u32,
    unused: u32,
}

/// Red, green and blue from (y, u, v, 1), each stored number taken as 0 to 1.
fn rows(stored: &Stored, look: &Look, [_, height]: [u32; 2]) -> [[f32; 4]; 3] {
    let most = ((1u32 << stored.depth) - 1) as f32;
    let step = (1u32 << (stored.depth - 8)) as f32;
    let full = stored.full || look.range == AVCOL_RANGE_JPEG;
    let (black, bright) = if full { (0.0, 1.0) } else { (16.0 * step / most, most / (219.0 * step)) };
    let (none, strong) = (128.0 * step / most, if full { 1.0 } else { most / (224.0 * step) });
    if stored.layout == Layout::Grey {
        return [[bright, 0.0, 0.0, -black * bright]; 3];
    }
    // What u and v add to each colour.
    let adds = match look.space {
        AVCOL_SPC_YCGCO => [[-1.0, 1.0], [1.0, 0.0], [-1.0, -1.0]],
        space => {
            let (r, b) = match space {
                AVCOL_SPC_BT709 => (0.2126, 0.0722),
                AVCOL_SPC_BT2020_NCL | AVCOL_SPC_BT2020_CL => (0.2627, 0.0593),
                AVCOL_SPC_SMPTE240M => (0.212, 0.087),
                AVCOL_SPC_FCC => (0.30, 0.11),
                AVCOL_SPC_BT470BG | AVCOL_SPC_SMPTE170M => (0.299, 0.114),
                // Not said: HD is one way, and what is smaller the other.
                _ if height >= 720 => (0.2126, 0.0722),
                _ => (0.299, 0.114),
            };
            let g = 1.0 - r - b;
            [[0.0, 2.0 * (1.0 - r)], [-2.0 * (1.0 - b) * b / g, -2.0 * (1.0 - r) * r / g], [2.0 * (1.0 - b), 0.0]]
        }
    };
    adds.map(|[u, v]| {
        let (u, v) = (u * strong, v * strong);
        [bright, u, v, -black * bright - none * (u + v)]
    })
}

/// The textures for one kind and size of picture.
struct Textures {
    stored: Stored,
    size: [u32; 2],
    planes: Vec<wgpu::Texture>,
    shown: [u32; 2],
    out: wgpu::Texture,
    view: wgpu::TextureView,
    id: egui::TextureId,
}

/// Where the pictures of the player go.
pub struct Screen {
    gpu: RenderState,
    pipeline: wgpu::RenderPipeline,
    empty: wgpu::Texture,
    textures: Option<Textures>,
}

fn texture(device: &wgpu::Device, label: &str, [width, height]: [u32; 2], format: wgpu::TextureFormat, usage: wgpu::TextureUsages) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}

impl Screen {
    pub fn new(gpu: RenderState) -> Self {
        let device = &gpu.device;
        let shader = device.create_shader_module(wgpu::include_wgsl!("screen.wgsl"));
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("video"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("corner"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("paint"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::TextureFormat::Rgba8Unorm.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        let empty = texture(device, "no plane", [1, 1], wgpu::TextureFormat::R8Uint, wgpu::TextureUsages::TEXTURE_BINDING);
        Self { gpu, pipeline, empty, textures: None }
    }

    /// The largest side a picture may have here.
    pub fn most(gpu: &RenderState) -> u32 {
        gpu.device.limits().max_texture_dimension_2d
    }

    /// Puts a picture on the card, in its colours.
    pub fn show(&mut self, frame: &Frame, look: &Look) -> Option<()> {
        let f = frame.get();
        let stored = Stored::of(f.format)?;
        let size = [u32::try_from(f.width).ok()?, u32::try_from(f.height).ok()?];
        let most = Self::most(&self.gpu);
        let shown = look.shown(size).map(|s| s.min(most));
        if size.contains(&0) || size.iter().any(|&s| s > most) {
            return None;
        }
        if self.textures.as_ref().is_none_or(|t| (t.stored, t.size, t.shown) != (stored, size, shown)) {
            self.clear();
            self.textures = Some(self.make(stored, size, shown));
        }
        let t = self.textures.as_ref()?;

        let mut room = Vec::new();
        for (i, ((numbers, [w, h]), texture)) in stored.planes(size).into_iter().zip(&t.planes).enumerate() {
            let (bytes, pitch) = frame.plane(i, (w * numbers * stored.bytes) as usize, h as usize, &mut room)?;
            self.gpu.queue.write_texture(
                texture.as_image_copy(),
                bytes,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(pitch as u32), rows_per_image: None },
                texture.size(),
            );
        }

        let fewer = stored.fewer.map(|p| (1u32 << p) as f32);
        // Colour samples lie on the left pixel of two, and only in some films in the middle.
        let beside = look.siting != AVCHROMA_LOC_CENTER && stored.fewer[0] > 0;
        let above = look.siting == AVCHROMA_LOC_TOPLEFT && stored.fewer[1] > 0;
        let numbers = Numbers {
            rows: rows(&stored, look, size),
            luma: size.map(|s| s as f32),
            chroma: [size[0] as f32 / fewer[0], size[1] as f32 / fewer[1]],
            shift: [if beside { 0.25 } else { 0.0 }, if above { 0.25 } else { 0.0 }],
            out: shown.map(|s| s as f32),
            turn: look.angle / 90,
            kind: stored.layout as u32,
            down: stored.down,
            scale: 1.0 / ((1u32 << stored.depth) - 1) as f32,
            woven: look.woven as u32,
            light: match look.transfer {
                AVCOL_TRC_SMPTE2084 => 1,
                AVCOL_TRC_ARIB_STD_B67 => 2,
                _ => 0,
            },
            wide: (look.primaries == AVCOL_PRI_BT2020) as u32,
            unused: 0,
        };
        let device = &self.gpu.device;
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("video numbers"),
            contents: bytemuck::bytes_of(&numbers),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let views: Vec<wgpu::TextureView> =
            (0..3).map(|i| t.planes.get(i).unwrap_or(&self.empty).create_view(&Default::default())).collect();
        let mut entries = vec![wgpu::BindGroupEntry { binding: 0, resource: buffer.as_entire_binding() }];
        entries.extend(
            views.iter().zip(1..).map(|(v, binding)| wgpu::BindGroupEntry { binding, resource: wgpu::BindingResource::TextureView(v) }),
        );
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("video"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &entries,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("video"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &t.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..3, 0..1);
        }
        self.gpu.queue.submit([encoder.finish()]);
        Some(())
    }

    /// The picture shown last, for drawing.
    pub fn picture(&self) -> Option<(egui::TextureId, [u32; 2])> {
        self.textures.as_ref().map(|t| (t.id, t.shown))
    }

    /// The picture shown last, as red, green, blue and alpha, for saving it.
    pub fn still(&self) -> Option<([usize; 2], Vec<u8>)> {
        let t = self.textures.as_ref()?;
        let [w, h] = t.shown;
        let pitch = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let device = &self.gpu.device;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("still"),
            size: pitch as u64 * h as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            t.out.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(pitch), rows_per_image: None },
            },
            t.out.size(),
        );
        self.gpu.queue.submit([encoder.finish()]);
        let slice = buffer.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| ());
        device.poll(wgpu::PollType::Wait { submission_index: None, timeout: Some(Duration::from_secs(5)) }).ok()?;
        let bytes = slice.get_mapped_range().ok()?;
        let rgba = bytes.chunks_exact(pitch as usize).flat_map(|row| &row[..w as usize * 4]).copied().collect();
        Some(([w as usize, h as usize], rgba))
    }

    /// The picture shown last, for making a small one of it.
    pub fn source(&self) -> Option<(&RenderState, &wgpu::TextureView)> {
        self.textures.as_ref().map(|t| (&self.gpu, &t.view))
    }

    /// Forgets the picture, when another film is opened.
    pub fn clear(&mut self) {
        if let Some(t) = self.textures.take() {
            self.gpu.renderer.write().free_texture(&t.id);
        }
    }

    fn make(&self, stored: Stored, size: [u32; 2], shown: [u32; 2]) -> Textures {
        use wgpu::{TextureFormat as F, TextureUsages as U};
        let device = &self.gpu.device;
        let planes = stored
            .planes(size)
            .into_iter()
            .map(|(numbers, size)| {
                let format = match (numbers, stored.bytes) {
                    (1, 1) => F::R8Uint,
                    (1, _) => F::R16Uint,
                    (2, 1) => F::Rg8Uint,
                    (2, _) => F::Rg16Uint,
                    _ => F::Rgba8Uint,
                };
                texture(device, "video plane", size, format, U::TEXTURE_BINDING | U::COPY_DST)
            })
            .collect();
        let out = texture(device, "video", shown, F::Rgba8Unorm, U::TEXTURE_BINDING | U::RENDER_ATTACHMENT | U::COPY_SRC);
        let view = out.create_view(&Default::default());
        let id = self.gpu.renderer.write().register_native_texture(device, &view, wgpu::FilterMode::Linear);
        Textures { stored, size, planes, shown, out, view, id }
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        self.clear();
    }
}

/// The graphics card, without a window.
pub fn alone(hints: wgpu::MemoryHints) -> Option<RenderState> {
    use eframe::egui_wgpu::{RendererOptions, WgpuConfiguration, WgpuSetup};
    let mut config = WgpuConfiguration::default();
    if let WgpuSetup::CreateNew(setup) = &mut config.wgpu_setup {
        setup.instance_descriptor.backends = wgpu::Backends::DX12;
        setup.power_preference = wgpu::PowerPreference::LowPower;
        let usual = setup.device_descriptor.clone();
        setup.device_descriptor = std::sync::Arc::new(move |adapter| wgpu::DeviceDescriptor { memory_hints: hints.clone(), ..usual(adapter) });
    }
    let instance = pollster::block_on(config.wgpu_setup.new_instance());
    pollster::block_on(RenderState::create(&config, &instance, None, RendererOptions::default())).ok()
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn gpu() -> RenderState {
        gpu_with(Default::default())
    }

    pub fn gpu_with(hints: wgpu::MemoryHints) -> RenderState {
        alone(hints).unwrap()
    }

    const HD: Stored = Stored { layout: Layout::Two, bytes: 1, down: 0, depth: 8, fewer: [1, 1], full: false };
    const PLAIN: Look = Look { angle: 0, pixel: 1.0, range: 0, space: 0, primaries: 0, transfer: 0, siting: 0, woven: false };

    fn colour(stored: &Stored, look: &Look, yuv: [f32; 3]) -> [i32; 3] {
        let most = ((1u32 << stored.depth) - 1) as f32;
        let [y, u, v] = yuv.map(|n| n / most);
        rows(stored, look, [1920, 1080]).map(|r| ((r[0] * y + r[1] * u + r[2] * v + r[3]) * 255.0).round() as i32)
    }

    /// Black, white and pure red, as they are stored in films.
    #[test]
    fn colours_come_out_right() {
        assert_eq!(colour(&HD, &PLAIN, [16.0, 128.0, 128.0]), [0, 0, 0]);
        assert_eq!(colour(&HD, &PLAIN, [235.0, 128.0, 128.0]), [255, 255, 255]);
        let near = |a: [i32; 3], b: [i32; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() <= 2);
        assert!(near(colour(&HD, &PLAIN, [63.0, 102.0, 240.0]), [255, 0, 0]));
        let deep = Stored { bytes: 2, down: 6, depth: 10, ..HD };
        assert!(near(colour(&deep, &PLAIN, [940.0, 512.0, 512.0]), [255, 255, 255]));
        let old = Look { space: AVCOL_SPC_SMPTE170M, ..PLAIN };
        assert!(near(colour(&HD, &old, [81.0, 90.0, 240.0]), [255, 0, 0]));
        let photo = Look { range: AVCOL_RANGE_JPEG, ..PLAIN };
        assert_eq!(colour(&HD, &photo, [255.0, 128.0, 128.0]), [255, 255, 255]);
    }

    #[test]
    fn sizes_come_out_right() {
        assert_eq!(PLAIN.shown([1920, 1080]), [1920, 1080]);
        // A phone held upright, and a DVD.
        assert_eq!(Look { angle: 90, ..PLAIN }.shown([1920, 1080]), [1080, 1920]);
        assert_eq!(Look { pixel: 64.0 / 45.0, ..PLAIN }.shown([720, 576]), [1024, 576]);
        assert_eq!(HD.planes([853, 481]), [(1, [853, 481]), (2, [427, 241])]);
    }
}
