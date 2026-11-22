//! The film as a small moving picture for the Island, which is a program of its own. The graphics card makes the
//! picture small, and a piece of memory that both programs see carries it over. Nothing is made unless the Island
//! said a moment ago that it shows it. Of several films only the one that it names is made small: each window is a
//! program of its own, and all of them see the same memory.

use crate::tray;
use eframe::egui::ColorImage;
use eframe::egui_wgpu::RenderState;
use eframe::wgpu;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*, fence};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::System::Memory::{CreateFileMappingW, FILE_MAP_WRITE, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, PAGE_READWRITE, UnmapViewOfFile};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::core::PCWSTR;

/// Both sides of it, in pixels: as large as the open Island shows it on a screen of 150 %.
pub const SIDE: usize = 144;
const BYTES: usize = SIDE * SIDE * 4;
/// Twelve pictures a second look alive at this size.
pub const EVERY: Duration = Duration::from_millis(80);
/// The Island asks again and again while it shows the film.
const FRESH: u64 = 1200;

#[repr(C)]
struct Head {
    /// When the Island last asked for it, in the milliseconds of Windows.
    wanted: AtomicU64,
    /// The film that it asked for.
    asked: Film,
    /// The film that the picture is of, so that nobody shows it for another one.
    shown: Film,
    /// The player that wrote the picture, and when.
    writer: AtomicU64,
    written: AtomicU64,
    /// Odd while a picture is written.
    number: AtomicU32,
    unused: AtomicU32,
}

/// Stands for the title of a film. Two of the same title are told apart by their length, in seconds, or 0.
#[repr(C)]
struct Film {
    title: AtomicU64,
    length: AtomicU64,
}

impl Film {
    fn set(&self, (title, length): (u64, u64)) {
        self.title.store(title, Relaxed);
        self.length.store(length, Relaxed);
    }

    fn is(&self, (title, length): (u64, u64)) -> bool {
        let own = self.length.load(Relaxed);
        self.title.load(Relaxed) == title && (own == 0 || length == 0 || own.abs_diff(length) <= 1)
    }
}

/// The memory that both see.
struct Shared {
    file: HANDLE,
    head: *mut Head,
}

unsafe impl Send for Shared {}

impl Shared {
    fn open() -> Option<Self> {
        let size = (size_of::<Head>() + BYTES) as u32;
        unsafe {
            let file = CreateFileMappingW(INVALID_HANDLE_VALUE, None, PAGE_READWRITE, 0, size, PCWSTR(tray::name("Small film").as_ptr())).ok()?;
            let view = MapViewOfFile(file, FILE_MAP_WRITE, 0, 0, size as usize);
            if view.Value.is_null() {
                let _ = CloseHandle(file);
                return None;
            }
            Some(Self { file, head: view.Value.cast() })
        }
    }

    fn head(&self) -> &Head {
        unsafe { &*self.head }
    }

    fn pixels(&self) -> *mut u8 {
        unsafe { self.head.add(1).cast() }
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        unsafe {
            let _ = UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: self.head.cast() });
            let _ = CloseHandle(self.file);
        }
    }
}

fn sign(title: &str, length: f64) -> (u64, u64) {
    (xxhash_rust::xxh3::xxh3_64(title.as_bytes()), length.max(0.0) as u64)
}

fn now() -> u64 {
    unsafe { GetTickCount64() }
}

// --- In the player ---

struct Small {
    pipeline: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    out: wgpu::Texture,
    buffer: wgpu::Buffer,
}

/// A row of a texture is copied in steps of 256 bytes.
const PITCH: usize = (SIDE * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as usize);

/// Tells the players of all programs apart.
fn number_of_its_own() -> u64 {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    u64::from(std::process::id()) << 32 | u64::from(COUNT.fetch_add(1, Relaxed))
}

/// Makes the small pictures.
pub struct Tiles {
    me: u64,
    shared: Option<Shared>,
    small: Option<Small>,
    /// One is on its way from the graphics card. Its flag turns when it can be read.
    coming: Option<(Arc<AtomicBool>, (u64, u64))>,
    last: Option<Instant>,
    /// Another player was writing this one. When it still is at the next look, that player has ended in the middle.
    busy: Option<u32>,
}

impl Default for Tiles {
    fn default() -> Self {
        Self { me: number_of_its_own(), shared: None, small: None, coming: None, last: None, busy: None }
    }
}

impl Tiles {
    /// Whether the Island shows this film now.
    pub fn wanted(&mut self, title: &str, length: f64) -> bool {
        if self.shared.is_none() {
            self.shared = Shared::open();
        }
        self.shared.as_ref().is_some_and(|s| now().saturating_sub(s.head().wanted.load(Relaxed)) < FRESH && self.is_mine(s.head(), sign(title, length)))
    }

    /// It is asked for, and no second window with the same film gives it already.
    fn is_mine(&self, head: &Head, film: (u64, u64)) -> bool {
        let other = head.writer.load(Relaxed) != self.me && head.shown.is(film) && now().saturating_sub(head.written.load(Relaxed)) < FRESH;
        head.asked.is(film) && !other
    }

    /// It is time for the next one.
    pub fn is_due(&self) -> bool {
        self.coming.is_none() && self.last.is_none_or(|l| l.elapsed() >= EVERY)
    }

    /// Hands over the one that has come, without ever waiting for it.
    pub fn collect(&mut self, gpu: &RenderState) {
        let (Some((ready, film)), Some(small), Some(shared)) = (&self.coming, &self.small, &self.shared) else { return };
        let _ = gpu.device.poll(wgpu::PollType::Poll);
        if !ready.load(Acquire) {
            return;
        }
        let head = shared.head();
        // The Island may have gone to another film meanwhile.
        if self.is_mine(head, *film)
            && let Ok(bytes) = small.buffer.slice(..).get_mapped_range()
        {
            // Never two at once.
            let number = head.number.load(Relaxed);
            if number % 2 == 1 && self.busy != Some(number) || head.number.compare_exchange(number, number | 1, AcqRel, Relaxed).is_err() {
                self.busy = Some(number);
                return;
            }
            self.busy = None;
            head.shown.set(*film);
            head.writer.store(self.me, Relaxed);
            head.written.store(now(), Relaxed);
            for (y, row) in bytes.chunks_exact(PITCH).take(SIDE).enumerate() {
                unsafe { std::ptr::copy_nonoverlapping(row.as_ptr(), shared.pixels().add(y * SIDE * 4), SIDE * 4) };
            }
            head.number.store((number | 1).wrapping_add(1), Release);
        }
        small.buffer.unmap();
        self.coming = None;
    }

    /// Asks the graphics card for a small one of `film`.
    pub fn make(&mut self, gpu: &RenderState, film: &wgpu::TextureView, title: &str, length: f64) {
        let device = &gpu.device;
        let small = self.small.get_or_insert_with(|| Small::new(device));
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("tile"),
            layout: &small.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(film) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&small.sampler) },
            ],
        });
        let view = small.out.create_view(&Default::default());
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("tile"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&small.pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..3, 0..1);
        }
        encoder.copy_texture_to_buffer(
            small.out.as_image_copy(),
            wgpu::TexelCopyBufferInfo { buffer: &small.buffer, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(PITCH as u32), rows_per_image: None } },
            small.out.size(),
        );
        gpu.queue.submit([encoder.finish()]);
        let ready = Arc::new(AtomicBool::new(false));
        let done = ready.clone();
        small.buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| done.store(r.is_ok(), Release));
        (self.coming, self.last) = (Some((ready, sign(title, length))), Some(Instant::now()));
    }
}

impl Small {
    fn new(device: &wgpu::Device) -> Self {
        let shader = device.create_shader_module(wgpu::include_wgsl!("tile.wgsl"));
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("tile"),
            layout: None,
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("corner"), compilation_options: Default::default(), buffers: &[] },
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
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor { mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() });
        let out = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("tile"),
            size: wgpu::Extent3d { width: SIDE as u32, height: SIDE as u32, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("tile"),
            size: (PITCH * SIDE) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        Self { pipeline, sampler, out, buffer }
    }
}

// --- In the Island ---

/// Takes the small pictures.
#[derive(Default)]
pub struct Watched {
    shared: Option<Shared>,
    number: u32,
}

impl Watched {
    /// Says that this film is wanted, and gives its picture when there is a new one.
    pub fn look(&mut self, title: &str, length: f64) -> Option<ColorImage> {
        if self.shared.is_none() {
            self.shared = Shared::open();
        }
        let shared = self.shared.as_ref()?;
        let head = shared.head();
        let film = sign(title, length);
        head.asked.set(film);
        head.wanted.store(now(), Relaxed);
        let number = head.number.load(Acquire);
        if number == self.number || number % 2 == 1 || !head.shown.is(film) {
            return None;
        }
        let mut bytes = vec![0u8; BYTES];
        unsafe { std::ptr::copy_nonoverlapping(shared.pixels(), bytes.as_mut_ptr(), BYTES) };
        fence(Acquire);
        // The player wrote the next one meanwhile. It comes with the next look.
        if head.number.load(Relaxed) != number {
            return None;
        }
        self.number = number;
        Some(ColorImage::from_rgba_unmultiplied([SIDE, SIDE], &bytes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A wide film, red on the left, green in the middle and blue on the right: its middle comes over, and only while it is wanted.
    #[test]
    fn the_middle_of_the_film_comes_over() {
        let gpu = crate::media::screen::tests::gpu();
        let (w, h) = (640u32, 200u32);
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let pixels: Vec<u8> = (0..w * h).flat_map(|i| match i % w { 0..=219 => [255, 0, 0, 255], 220..420 => [0, 200, 0, 255], _ => [0, 0, 255, 255] }).collect();
        gpu.queue.write_texture(texture.as_image_copy(), &pixels, wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: None }, texture.size());
        let (mut tiles, mut island) = (Tiles::default(), Watched::default());
        let mut other = Tiles::default();
        let view = texture.create_view(&Default::default());
        let hand_over = |tiles: &mut Tiles| {
            let since = Instant::now();
            while tiles.coming.is_some() {
                tiles.collect(&gpu);
                assert!(since.elapsed() < Duration::from_secs(5));
            }
        };
        assert!(!tiles.wanted("Film", 60.0));
        assert!(island.look("Film", 60.2).is_none());
        assert!(tiles.wanted("Film", 60.0) && tiles.is_due());
        assert!(!other.wanted("Another film", 60.0) && !other.wanted("Film", 90.0), "only the one that is shown");
        tiles.make(&gpu, &view, "Film", 60.0);
        assert!(!tiles.is_due());
        hand_over(&mut tiles);
        let picture = island.look("Film", 60.2).expect("a picture");
        assert!(island.look("Film", 60.2).is_none(), "each once");
        assert!(tiles.wanted("Film", 60.0) && !other.wanted("Film", 60.0), "of two windows with the same film one is enough");
        // One of a film that is not asked for any more does not come over.
        tiles.make(&gpu, &view, "Film", 60.0);
        assert!(island.look("Another film", 60.0).is_none());
        hand_over(&mut tiles);
        assert!(!tiles.wanted("Film", 60.0) && other.wanted("Another film", 60.0));
        assert!(island.look("Another film", 60.0).is_none());
        other.make(&gpu, &view, "Another film", 60.0);
        hand_over(&mut other);
        assert!(island.look("Another film", 60.0).is_some());
        let p = picture.pixels();
        for (x, y) in [(3, 3), (72, 72), (140, 140)] {
            assert_eq!(p[y * SIDE + x].to_array(), [0, 200, 0, 255], "{x} {y}");
        }
    }
}
