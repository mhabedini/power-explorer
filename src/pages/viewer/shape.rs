//! A model that can be turned. The graphics card draws it into a picture, and only when something has changed. What it is
//! made of comes from the process that reads the file, see `viewer::model`.

use crate::fluent;
use crate::i18n::{self, tr};
use crate::job::Later;
use crate::ui;
use crate::viewer::model::{Corner, Known, Shape, Solid};
use crate::viewer::reader::Want;
use eframe::egui::{self, Color32, Key, Modifiers, PointerButton, Rect, Sense, Ui, Vec2, pos2, vec2};
use eframe::egui_wgpu::RenderState;
use eframe::wgpu::{self, util::DeviceExt};
use std::sync::{Arc, OnceLock};

/// Half of the angle that is seen, as its tangent.
const HALF: f32 = 0.27;
/// More points than this are not drawn anew many times in a second by every graphics card.
const MOST: f32 = 6_000_000.0;
/// So far apart the numbers of two paints lie.
const STEP: usize = 256;

static GPU: OnceLock<RenderState> = OnceLock::new();

/// Said once, at the start of the program.
pub fn with(gpu: &RenderState) {
    let _ = GPU.set(gpu.clone());
}

type V3 = [f32; 3];

fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// What does not change from one model to the next.
struct Kit {
    gpu: RenderState,
    paints: wgpu::BindGroupLayout,
    pictures: wgpu::BindGroupLayout,
    numbers: wgpu::BindGroupLayout,
    full: wgpu::RenderPipeline,
    clear: wgpu::RenderPipeline,
    lines: wgpu::RenderPipeline,
    spots: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
}

/// `None` without a graphics card.
fn kit() -> Option<&'static Kit> {
    static KIT: OnceLock<Option<Kit>> = OnceLock::new();
    #[cfg(test)]
    GPU.get_or_init(crate::media::screen::tests::gpu);
    KIT.get_or_init(|| GPU.get().cloned().map(Kit::new)).as_ref()
}

impl Kit {
    fn new(gpu: RenderState) -> Self {
        let device = &gpu.device;
        let shader = device.create_shader_module(wgpu::include_wgsl!("shape.wgsl"));
        let uniform = |label, shifts| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: shifts, min_binding_size: None },
                    count: None,
                }],
            })
        };
        let (numbers, paints) = (uniform("model", false), uniform("model paints", true));
        let pictures = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("model picture"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("model"), bind_group_layouts: &[Some(&numbers), Some(&paints), Some(&pictures)], ..Default::default() });
        let make = |vertex, fragment, topology, step_mode, is_clear: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("model"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vertex),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: size_of::<Corner>() as u64,
                        step_mode,
                        attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Snorm8x4, 2 => Unorm8x4, 3 => Float32x2],
                    })],
                },
                primitive: wgpu::PrimitiveState { topology, ..Default::default() },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(!is_clear),
                    // What is near has the larger number, as numbers are finest where they are small.
                    depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState { count: 4, ..Default::default() },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fragment),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format: wgpu::TextureFormat::Rgba8Unorm, blend: is_clear.then_some(wgpu::BlendState::ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        use wgpu::{PrimitiveTopology as T, VertexStepMode as M};
        let full = make("corner", "surface", T::TriangleList, M::Vertex, false);
        let clear = make("corner", "surface", T::TriangleList, M::Vertex, true);
        let lines = make("line", "ink", T::LineList, M::Vertex, true);
        let spots = make("spot", "dot_", T::TriangleStrip, M::Instance, false);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 8,
            ..Default::default()
        });
        Self { paints, pictures, numbers, full, clear, lines, spots, sampler, gpu }
    }

    /// One picture and all smaller ones of it.
    fn picture(&self, size: [u32; 2], pixels: &[u8]) -> wgpu::BindGroup {
        let device = &self.gpu.device;
        let levels = 32 - size[0].max(size[1]).leading_zeros();
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("model picture"),
            size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
            mip_level_count: levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let (mut size, mut now) = (size, std::borrow::Cow::Borrowed(pixels));
        for mip_level in 0..levels {
            self.gpu.queue.write_texture(
                wgpu::TexelCopyTextureInfo { mip_level, ..texture.as_image_copy() },
                &now,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(size[0] * 4), rows_per_image: None },
                wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
            );
            (size, now) = half(size, &now);
        }
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("model picture"),
            layout: &self.pictures,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&texture.create_view(&Default::default())) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
            ],
        })
    }

    fn buffer(&self, contents: &[u8], usage: wgpu::BufferUsages) -> Option<wgpu::Buffer> {
        (!contents.is_empty()).then(|| self.gpu.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("model"), contents, usage }))
    }
}

/// The next smaller one.
fn half([w, h]: [u32; 2], pixels: &[u8]) -> ([u32; 2], std::borrow::Cow<'static, [u8]>) {
    let small = [(w / 2).max(1), (h / 2).max(1)];
    let mut out = Vec::with_capacity((small[0] * small[1]) as usize * 4);
    for y in 0..small[1] {
        for x in 0..small[0] {
            let at = |dx: u32, dy: u32| (((y * 2 + dy).min(h - 1) * w + (x * 2 + dx).min(w - 1)) * 4) as usize;
            let four = [at(0, 0), at(1, 0), at(0, 1), at(1, 1)];
            out.extend((0..4).map(|n| (four.iter().map(|p| u32::from(pixels[p + n])).sum::<u32>() / 4) as u8));
        }
    }
    (small, out.into())
}

#[derive(Clone, Copy)]
struct Drawn {
    first: u32,
    count: u32,
    picture: Option<u32>,
    clear: bool,
}

/// A model on the graphics card.
struct Body {
    corners: wgpu::Buffer,
    count: u32,
    triangles: Option<wgpu::Buffer>,
    lines: Option<(wgpu::Buffer, u32)>,
    parts: Vec<Drawn>,
    paints: wgpu::BindGroup,
    pictures: Vec<wgpu::BindGroup>,
    white: wgpu::BindGroup,
}

impl Body {
    fn new(kit: &Kit, shape: &Shape) -> Option<Self> {
        use wgpu::BufferUsages as U;
        let bytes = &shape.bytes[..];
        let (corners, rest) = bytes.split_at(shape.corners as usize * size_of::<Corner>());
        let (triangles, rest) = rest.split_at(shape.triangles as usize * 4);
        let (lines, mut rest) = rest.split_at(shape.lines as usize * 4);
        if bytes.is_empty() || [corners, triangles, lines].iter().any(|b| b.len() as u64 > kit.gpu.device.limits().max_buffer_size) {
            return None;
        }
        let pictures = shape.pictures.iter().map(|size| {
            let (own, after) = rest.split_at((size[0] * size[1]) as usize * 4);
            rest = after;
            kit.picture(*size, own)
        }).collect();
        let mut paints = vec![0u8; shape.parts.len().max(1) * STEP];
        for (part, room) in shape.parts.iter().zip(paints.chunks_exact_mut(STEP)) {
            let (cut, clear) = match part.paint.solid { Solid::Full => (-1.0, 0.0), Solid::Cut(least) => (least, 0.0), Solid::Clear => (0.002, 1.0) };
            let c = part.paint.color;
            room[..32].copy_from_slice(bytemuck::cast_slice(&[c[0], c[1], c[2], c[3], cut, clear, 0.0, 0.0f32]));
        }
        let paints = kit.buffer(&paints, U::UNIFORM)?;
        let paints = kit.gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("model paints"),
            layout: &kit.paints,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &paints, offset: 0, size: std::num::NonZeroU64::new(32) }) }],
        });
        Some(Self {
            corners: kit.buffer(corners, U::VERTEX)?,
            count: shape.corners,
            triangles: kit.buffer(triangles, U::INDEX),
            lines: kit.buffer(lines, U::INDEX).map(|b| (b, shape.lines)),
            parts: shape.parts.iter().map(|p| Drawn { first: p.first, count: p.count, picture: p.paint.picture, clear: p.paint.solid == Solid::Clear }).collect(),
            paints,
            pictures,
            white: kit.picture([1, 1], &[255; 4]),
        })
    }
}

/// What it is drawn into.
struct Target {
    size: [u32; 2],
    fine: wgpu::TextureView,
    deep: wgpu::TextureView,
    #[cfg_attr(not(test), expect(dead_code))]
    out: wgpu::Texture,
    view: wgpu::TextureView,
    id: egui::TextureId,
    gpu: RenderState,
}

impl Target {
    fn new(kit: &Kit, size: [u32; 2]) -> Self {
        use wgpu::{TextureFormat as F, TextureUsages as U};
        let make = |sample_count, format, usage| {
            kit.gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("model"),
                size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let fine = make(4, F::Rgba8Unorm, U::RENDER_ATTACHMENT).create_view(&Default::default());
        let deep = make(4, F::Depth32Float, U::RENDER_ATTACHMENT).create_view(&Default::default());
        let out = make(1, F::Rgba8Unorm, U::RENDER_ATTACHMENT | U::TEXTURE_BINDING | U::COPY_SRC);
        let view = out.create_view(&Default::default());
        let id = kit.gpu.renderer.write().register_native_texture(&kit.gpu.device, &view, wgpu::FilterMode::Linear);
        Self { size, fine, deep, out, view, id, gpu: kit.gpu.clone() }
    }
}

impl Drop for Target {
    fn drop(&mut self) {
        self.gpu.renderer.write().free_texture(&self.id);
    }
}

/// From where it is seen. The numbers count in halves of its longest way through.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// To the right of it, and above it, as angles.
    pub turn: f32,
    pub up: f32,
    /// What is in the middle, from the middle of the model.
    pub away: V3,
    /// How far away one is. Nothing for as large as fits.
    pub far: Option<f32>,
}

impl Default for Look {
    fn default() -> Self {
        Self { turn: 0.6, up: 0.45, away: [0.0; 3], far: None }
    }
}

impl Look {
    /// To the right, up, and towards the one who looks.
    fn axes(&self) -> [V3; 3] {
        let ((ts, tc), (us, uc)) = (self.turn.sin_cos(), self.up.sin_cos());
        [[tc, 0.0, -ts], [-ts * us, uc, -tc * us], [ts * uc, us, tc * uc]]
    }
}

pub const VIEWS: [(&str, f32, f32); 7] = {
    use std::f32::consts::{FRAC_PI_2, PI};
    [("From a corner", 0.6, 0.45), ("From the front", 0.0, 0.0), ("From behind", PI, 0.0), ("From the left", -FRAC_PI_2, 0.0), ("From the right", FRAC_PI_2, 0.0), ("From above", 0.0, FRAC_PI_2), ("From below", 0.0, -FRAC_PI_2)]
};

#[repr(C)]
#[derive(Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
struct Numbers {
    whole: [[f32; 4]; 4],
    view: [[f32; 4]; 4],
    ink: [f32; 4],
    size: [f32; 4],
}

fn color(c: Color32) -> [f32; 4] {
    [c.r(), c.g(), c.b(), c.a()].map(|n| f32::from(n) / 255.0)
}

#[derive(Default)]
pub struct Shapes {
    known: Option<Known>,
    body: Later<Option<Arc<Body>>>,
    /// It is on its way to the graphics card.
    pub coming: bool,
    failed: bool,
    pub look: Look,
    /// The user says that the other of its sides is the upper one.
    pub upright: bool,
    pub edges: bool,
    asked: bool,
    sides: Later<Option<(wgpu::Buffer, u32)>>,
    target: Option<Target>,
    /// What was drawn last.
    drawn: Option<(Numbers, [f32; 4], bool)>,
    fit: f32,
    wheel: f32,
    #[cfg(test)]
    pub draws: u32,
}

impl Shapes {
    pub fn arrive(&mut self, ctx: &egui::Context, shape: Shape) {
        self.known = Some(shape.known.clone());
        self.coming = true;
        self.body.look(ctx, move || kit().and_then(|kit| Body::new(kit, &shape)).map(Arc::new));
    }

    /// Without any when they could not be read.
    pub fn sides(&mut self, ctx: &egui::Context, bytes: Vec<u8>) {
        let corners = self.body.get().as_ref().map_or(0, |b| b.count);
        let numbers = || bytes.chunks_exact(4).map(|n| u32::from_ne_bytes([n[0], n[1], n[2], n[3]]));
        // Whoever read them may have been taken over.
        if bytes.is_empty() || bytes.len() % 8 != 0 || !numbers().all(|n| n < corners) {
            self.edges = false;
            return;
        }
        self.sides.look(ctx, move || kit()?.buffer(&bytes, wgpu::BufferUsages::INDEX).map(|b| (b, bytes.len() as u32 / 4)));
    }

    pub fn known(&self) -> Option<&Known> {
        self.known.as_ref()
    }

    /// What was drawn last: how wide it is, and its points.
    #[cfg(test)]
    pub fn points(&self) -> (usize, Vec<[u8; 4]>) {
        let target = self.target.as_ref().unwrap();
        let ([w, h], device) = (target.size, &target.gpu.device);
        let pitch = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: u64::from(pitch * h), usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        let mut encoder = device.create_command_encoder(&Default::default());
        let layout = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(pitch), rows_per_image: None };
        encoder.copy_texture_to_buffer(target.out.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &buffer, layout }, target.out.size());
        target.gpu.queue.submit([encoder.finish()]);
        buffer.slice(..).map_async(wgpu::MapMode::Read, |_| ());
        device.poll(wgpu::PollType::Wait { submission_index: None, timeout: Some(std::time::Duration::from_secs(5)) }).unwrap();
        let bytes = buffer.slice(..).get_mapped_range().unwrap();
        (w as usize, bytes.chunks_exact(pitch as usize).flat_map(|row| row[..w as usize * 4].chunks_exact(4).map(|p| [p[0], p[1], p[2], p[3]])).collect())
    }

    #[cfg(test)]
    pub fn is_ready(&self) -> bool {
        self.target.is_some() && !self.coming
    }

    pub fn zoom(&self) -> f32 {
        self.look.far.map_or(1.0, |far| self.fit / far)
    }

    fn far(&self) -> f32 {
        self.look.far.unwrap_or(self.fit)
    }

    pub fn zoom_by(&mut self, by: f32) {
        self.look.far = Some((self.far() / by).clamp(0.004, self.fit.max(1.0) * 20.0));
    }

    pub fn whole(&mut self) {
        (self.look.far, self.look.away) = (None, [0.0; 3]);
    }

    pub fn see(&mut self, turn: f32, up: f32) {
        self.look = Look { turn, up, ..Default::default() };
    }

    fn turn(&mut self, by: Vec2) {
        self.look.far = Some(self.far());
        self.look.turn = (self.look.turn - by.x) % std::f32::consts::TAU;
        self.look.up = (self.look.up + by.y).clamp(-std::f32::consts::FRAC_PI_2, std::f32::consts::FRAC_PI_2);
    }

    /// `by` in parts of the height of the view.
    fn shift(&mut self, by: Vec2) {
        let far = self.far();
        self.look.far = Some(far);
        let [right, up, _] = self.look.axes();
        let step = 2.0 * HALF * far;
        for n in 0..3 {
            self.look.away[n] = (self.look.away[n] - (right[n] * by.x - up[n] * by.y) * step).clamp(-20.0, 20.0);
        }
    }

    pub fn can_edge(&self) -> bool {
        self.known.as_ref().is_some_and(|k| k.can_edge)
    }

    fn stands(&self) -> bool {
        self.known.as_ref().is_some_and(|k| k.stands) != self.upright
    }

    /// Its width, its depth and its height.
    pub fn sides_of(&self) -> Option<V3> {
        let known = self.known.as_ref()?;
        let [x, y, z] = [0, 1, 2].map(|n| known.high[n] - known.low[n]);
        Some(if self.stands() { [x, y, z] } else { [x, z, y] })
    }

    /// The same as it is shown.
    pub fn size_text(&self) -> Option<String> {
        let text = |n: f32| match n {
            _ if n >= 99.95 => format!("{n:.0}"),
            _ if n >= 9.995 => format!("{n:.1}"),
            _ if n >= 0.01 || n == 0.0 => format!("{n:.2}"),
            _ => format!("{n:.5}"),
        };
        let [w, d, h] = self.sides_of()?.map(|n| {
            let text = text(n);
            if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.').to_owned() } else { text }
        });
        Some(match self.known.as_ref().and_then(|k| k.unit.as_ref()) {
            Some(unit) => format!("{} {}", i18n::numerals(&format!("{w} × {d} × {h}")), tr(unit)),
            None => i18n::numerals(&format!("{w} × {d} × {h}")),
        })
    }

    /// What there is to be said of what is not seen.
    fn notes(&self) -> Vec<String> {
        let Some(known) = &self.known else { return Vec::new() };
        let mut all = Vec::new();
        match &known.missing[..] {
            [] => {}
            [one] => all.push(format!("{} {}", tr("A file that belongs to it is not there:"), i18n::whole(one.rsplit(['/', '\\']).next().unwrap_or(one)))),
            many => all.push(tr(&format!("{} files that belong to it are not there.", many.len()))),
        }
        if known.packed {
            all.push(tr("Some of it is packed in a way that the Viewer does not know."));
        }
        if known.moves {
            all.push(tr("It can move. Here it stands still."));
        }
        all
    }

    /// `all` for the arrows too, that move about in a list elsewhere.
    pub fn keys(&mut self, ctx: &egui::Context, all: bool) -> bool {
        const NONE: Modifiers = Modifiers::NONE;
        const CTRL: Modifiers = Modifiers::COMMAND;
        const SHIFT: Modifiers = Modifiers::SHIFT;
        const ANGLE: f32 = std::f32::consts::PI / 12.0;
        let any = |keys: &[(Modifiers, Key)]| ctx.input_mut(|i| keys.iter().any(|(m, k)| i.consume_key(*m, *k)));
        match () {
            _ if any(&[(NONE, Key::Plus), (NONE, Key::Equals), (SHIFT, Key::Plus), (CTRL, Key::Plus), (CTRL, Key::Equals)]) => self.zoom_by(1.25),
            _ if any(&[(NONE, Key::Minus), (CTRL, Key::Minus)]) => self.zoom_by(0.8),
            _ if any(&[(NONE, Key::Num0), (CTRL, Key::Num0)]) => self.whole(),
            _ if self.can_edge() && any(&[(NONE, Key::E)]) => self.edges = !self.edges,
            _ if any(&[(NONE, Key::U)]) => self.stand(),
            _ if all && any(&[(NONE, Key::ArrowLeft)]) => self.turn(vec2(-ANGLE, 0.0)),
            _ if all && any(&[(NONE, Key::ArrowRight)]) => self.turn(vec2(ANGLE, 0.0)),
            _ if all && any(&[(NONE, Key::ArrowUp)]) => self.turn(vec2(0.0, -ANGLE)),
            _ if all && any(&[(NONE, Key::ArrowDown)]) => self.turn(vec2(0.0, ANGLE)),
            _ => {
                let views = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6];
                let Some(n) = views.into_iter().position(|k| any(&[(NONE, k)])) else { return false };
                self.see(VIEWS[n + 1].1, VIEWS[n + 1].2);
            }
        }
        true
    }

    pub fn stand(&mut self) {
        self.upright = !self.upright;
        self.whole();
    }

    /// The model, and what is still wanted for it. `Err` when the graphics card cannot take it.
    pub fn show(&mut self, ui: &mut Ui, rect: Rect, id: egui::Id) -> Result<Option<Want>, ()> {
        let p = ui::c();
        let response = ui.interact(rect, id, Sense::click_and_drag());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, tr("Model")));
        let (Some(known), body) = (self.known.clone(), self.body.get().clone()) else { return Ok(None) };
        let Some(body) = body else {
            // It is there or it is not, once nothing is coming any more.
            if self.coming && !self.body.is_coming() {
                (self.coming, self.failed) = (false, true);
            }
            if self.failed {
                return Err(());
            }
            ui::spinner_at(ui, rect.center(), 28.0);
            return Ok(None);
        };
        self.coming = false;

        // --- What the user does ---
        let high = rect.height().max(1.0);
        let shifts = ui.input(|i| i.modifiers.shift);
        if response.dragged() {
            let by = response.drag_delta();
            if response.dragged_by(PointerButton::Primary) && !shifts {
                self.turn(by * 0.0085);
            } else {
                self.shift(by / high);
            }
        }
        if response.double_clicked() {
            self.whole();
        }
        if let Some(at) = ui.input(|i| i.pointer.hover_pos()).filter(|_| response.hovered()) {
            let (pinch, rolled) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta().y));
            self.wheel = pinch * (rolled / 300.0).exp();
            if self.wheel != 1.0 {
                // What is under the pointer stays there.
                let off = (at - rect.center()) / high;
                let before = self.far();
                self.zoom_by(self.wheel);
                let now = self.far();
                let [right, up, _] = self.look.axes();
                let step = 2.0 * HALF * (before - now);
                for n in 0..3 {
                    self.look.away[n] = (self.look.away[n] + (right[n] * off.x - up[n] * off.y) * step).clamp(-20.0, 20.0);
                }
            }
            ui.ctx().set_cursor_icon(if response.dragged() { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
        }

        // --- The picture ---
        let kit = kit().ok_or(())?;
        let points = rect.size() * ui.pixels_per_point();
        let less = (MOST / (points.x * points.y).max(1.0)).sqrt().min(1.0);
        let most = kit.gpu.device.limits().max_texture_dimension_2d;
        let size = [points.x, points.y].map(|n| ((n * less).round() as u32).clamp(1, most));
        let ground = ui::mix(p.card, p.ink, 0.035);
        ui.painter().rect_filled(rect, 0.0, ground);
        let on_surface = known.triangles > 0;
        let ink = if on_surface { Color32::from_black_alpha(125) } else { ui::mix(p.card, p.ink, 0.75) };
        let numbers = self.numbers(&known, size, ink, ui.pixels_per_point() * less);
        let sides = self.sides.get().clone().filter(|_| self.edges);
        let now = (numbers, color(ground), sides.is_some());
        if self.target.as_ref().is_none_or(|t| t.size != size) {
            (self.target, self.drawn) = (Some(Target::new(kit, size)), None);
        }
        if let Some(target) = &self.target {
            if self.drawn != Some(now) {
                draw(kit, target, &body, sides.as_ref(), &now.0, now.1);
                self.drawn = Some(now);
                #[cfg(test)]
                (self.draws += 1);
            }
            ui.painter().image(target.id, rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }

        // --- What is written on it ---
        if rect.width() > 220.0 && rect.height() > 160.0 {
            let mut bottom = rect.bottom() - 12.0;
            let mut write = |text: &str, color| {
                let row = Rect::from_min_max(pos2(rect.left() + 14.0, bottom - 18.0), pos2(rect.right() - 14.0, bottom));
                fluent::line(ui, row, &fluent::Words::Name(text.into()), 12.5, false, color);
                bottom -= 19.0;
            };
            if let Some(size) = self.size_text() {
                write(&format!("{} {size}", tr("Width, depth and height:")), p.muted);
            }
            self.notes().iter().rev().for_each(|n| write(n, p.muted));
        }
        let wants = self.edges && !self.asked && self.can_edge();
        self.asked |= wants;
        Ok(wants.then_some(Want::Edges))
    }

    /// All that the graphics card has to know. Also finds out how far away one has to be to see all of it.
    fn numbers(&mut self, known: &Known, size: [u32; 2], ink: Color32, scale: f32) -> Numbers {
        let half = [0, 1, 2].map(|n| known.high[n] / 2.0 - known.low[n] / 2.0);
        let middle = [0, 1, 2].map(|n| known.low[n] / 2.0 + known.high[n] / 2.0);
        let long = dot(half, half).sqrt().max(1e-30);
        let wide = size[0] as f32 / size[1] as f32;
        // Where the third number is the height, the axes are changed and not the model.
        let stands = self.stands();
        let axes = self.look.axes().map(|[x, y, z]| if stands { [x, -z, y] } else { [x, y, z] });
        self.fit = (0..8).map(|n| {
            let c = [0, 1, 2].map(|i| if n >> i & 1 == 0 { half[i] } else { -half[i] } / long);
            let [x, y, z] = axes.map(|a| dot(a, c));
            z + (x.abs() / (HALF * wide)).max(y.abs() / HALF)
        }).fold(0.05, f32::max) * 1.12;
        let far = self.far();
        let away = self.look.axes().map(|a| dot(a, self.look.away));
        // The rows of what turns a corner to where it is seen.
        let rows: [[f32; 4]; 3] = [0, 1, 2].map(|n| {
            let a = axes[n].map(|v| v / long);
            [a[0], a[1], a[2], -dot(a, middle) - away[n] - if n == 2 { far } else { 0.0 }]
        });
        let near = (far - 1.0 - away[2].abs()).max(far * 0.01);
        let across = [rows[0].map(|v| v / (HALF * wide)), rows[1].map(|v| v / HALF), [0.0, 0.0, 0.0, near], rows[2].map(|v| -v)];
        let columns = |rows: [[f32; 4]; 4]| std::array::from_fn(|c| std::array::from_fn(|r| rows[r][c]));
        Numbers {
            whole: columns(across),
            view: columns([rows[0], rows[1], rows[2], [0.0, 0.0, 0.0, 1.0]]),
            ink: color(ink),
            size: [size[0] as f32, size[1] as f32, (1.3 * scale * self.zoom().clamp(1.0, 2.5)).max(1.0), 0.0],
        }
    }
}

fn draw(kit: &Kit, target: &Target, body: &Body, sides: Option<&(wgpu::Buffer, u32)>, numbers: &Numbers, ground: [f32; 4]) {
    let device = &kit.gpu.device;
    let Some(buffer) = kit.buffer(bytemuck::bytes_of(numbers), wgpu::BufferUsages::UNIFORM) else { return };
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("model"), layout: &kit.numbers, entries: &[wgpu::BindGroupEntry { binding: 0, resource: buffer.as_entire_binding() }] });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let [r, g, b, a] = ground.map(f64::from);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("model"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target.fine,
                depth_slice: None,
                resolve_target: Some(&target.view),
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a }), store: wgpu::StoreOp::Discard },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &target.deep,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0.0), store: wgpu::StoreOp::Discard }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_bind_group(0, &group, &[]);
        pass.set_bind_group(1, &body.paints, &[0]);
        pass.set_bind_group(2, &body.white, &[]);
        pass.set_vertex_buffer(0, body.corners.slice(..));
        let lines = |pass: &mut wgpu::RenderPass, (buffer, count): &(wgpu::Buffer, u32)| {
            pass.set_pipeline(&kit.lines);
            pass.set_index_buffer(buffer.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..*count, 0, 0..1);
        };
        for clear in [false, true] {
            if let Some(triangles) = &body.triangles {
                pass.set_pipeline(if clear { &kit.clear } else { &kit.full });
                pass.set_index_buffer(triangles.slice(..), wgpu::IndexFormat::Uint32);
                for (n, part) in body.parts.iter().enumerate().filter(|p| p.1.clear == clear) {
                    pass.set_bind_group(1, &body.paints, &[(n * STEP) as u32]);
                    pass.set_bind_group(2, part.picture.and_then(|p| body.pictures.get(p as usize)).unwrap_or(&body.white), &[]);
                    pass.draw_indexed(part.first..part.first + part.count, 0, 0..1);
                }
            }
            if !clear {
                body.lines.iter().chain(sides).for_each(|l| lines(&mut pass, l));
            }
        }
        if body.triangles.is_none() && body.lines.is_none() {
            pass.set_pipeline(&kit.spots);
            pass.draw(0..4, 0..body.count);
        }
    }
    kit.gpu.queue.submit([encoder.finish()]);
}
