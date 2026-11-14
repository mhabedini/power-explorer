//! Loads each graphics chip with verified compute work, then tests part of its memory.

use super::sustained;
use crate::job::{Job, Progress};
use crate::model::{Findings, Outcome, Status};
use crate::probe::sensors::Sensors;
use crate::probe::specs;
use eframe::wgpu;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};
use wgpu::util::DeviceExt;

#[derive(Clone, Default)]
pub struct Live {
    pub name: String,
    pub stage: &'static str,
    /// Which chip this is, and how many there are.
    pub position: (usize, usize),
    pub elapsed: f32,
    pub total: f32,
    pub speed: Vec<f32>,
    pub errors: u64,
    pub celsius: Option<u32>,
}

#[derive(Default)]
struct ChipResult {
    name: String,
    seconds: f32,
    speed: Vec<f32>,
    errors: u64,
    memory_tested: u64,
    memory_errors: u64,
    hottest: Option<u32>,
    crashed: Option<String>,
}

pub fn start(seconds: u32) -> Job<Live, Outcome> {
    Job::start(move |progress: &Progress<Live>| {
        let chips = adapters();
        if chips.is_empty() {
            return Outcome::new(
                Status::Warn,
                "No graphics chip is available to test. Its driver may not be installed.",
            );
        }
        let sensors = Sensors::open();
        let count = chips.len();
        let mut results = Vec::new();
        for (i, chip) in chips.iter().enumerate() {
            if progress.stopped() {
                break;
            }
            let name = chip.get_info().name;
            progress.update(|l| {
                *l = Live {
                    name: name.clone(),
                    stage: "Preparing",
                    position: (i + 1, count),
                    total: seconds as f32,
                    ..Default::default()
                }
            });
            results.push(test_chip(chip, name, seconds, progress, sensors.as_ref()));
        }
        outcome(&results, progress.stopped())
    })
}

fn adapters() -> Vec<wgpu::Adapter> {
    for backend in [wgpu::Backends::DX12, wgpu::Backends::VULKAN] {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = backend;
        let instance = wgpu::Instance::new(desc);
        let mut found: Vec<_> = pollster::block_on(instance.enumerate_adapters(backend))
            .into_iter()
            .filter(|a| a.get_info().device_type != wgpu::DeviceType::Cpu)
            .collect();
        // Windows can list one chip twice when it also drives a virtual display.
        let mut seen = Vec::new();
        found.retain(|a| {
            let info = a.get_info();
            let key = (info.vendor, info.device, info.device_pci_bus_id);
            let new = !seen.contains(&key);
            seen.push(key);
            new
        });
        if !found.is_empty() {
            return found;
        }
    }
    Vec::new()
}

/// Invocations per dispatch of the load shader.
const CELLS: u32 = 65_536;
const CELLS_BYTES: u64 = CELLS as u64 * 16;

struct Rig {
    device: wgpu::Device,
    queue: wgpu::Queue,
    shader: wgpu::ShaderModule,
    errors: wgpu::Buffer,
    readback: wgpu::Buffer,
    lost: Arc<AtomicBool>,
}

impl Rig {
    fn new(adapter: &wgpu::Adapter) -> Result<Self, String> {
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("stress"),
            required_limits: adapter.limits(),
            ..Default::default()
        }))
        .map_err(|e| e.to_string())?;
        let lost = Arc::new(AtomicBool::new(false));
        let flag = lost.clone();
        device.set_device_lost_callback(move |_, _| flag.store(true, Relaxed));
        let flag = lost.clone();
        device.on_uncaptured_error(Arc::new(move |_| flag.store(true, Relaxed)));
        let buffer = |usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: 4,
                usage,
                mapped_at_creation: false,
            })
        };
        use wgpu::BufferUsages as U;
        Ok(Self {
            shader: device.create_shader_module(wgpu::include_wgsl!("gpu.wgsl")),
            errors: buffer(U::STORAGE | U::COPY_SRC | U::COPY_DST),
            readback: buffer(U::MAP_READ | U::COPY_DST),
            device,
            queue,
            lost,
        })
    }

    fn pipeline(&self, entry: &str) -> wgpu::ComputePipeline {
        self.device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some(entry),
            layout: None,
            module: &self.shader,
            entry_point: Some(entry),
            compilation_options: Default::default(),
            cache: None,
        })
    }

    fn storage(&self, size: u64) -> wgpu::Buffer {
        use wgpu::BufferUsages as U;
        self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size,
            usage: U::STORAGE | U::COPY_SRC | U::COPY_DST,
            mapped_at_creation: false,
        })
    }

    fn params(&self, seed: u32, rounds: u32) -> wgpu::Buffer {
        self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::cast_slice(&[seed, rounds, 0, 0]),
            usage: wgpu::BufferUsages::UNIFORM,
        })
    }

    fn bind(&self, p: &wgpu::ComputePipeline, buffers: &[(u32, &wgpu::Buffer)]) -> wgpu::BindGroup {
        let entries: Vec<_> = buffers
            .iter()
            .map(|(binding, b)| wgpu::BindGroupEntry {
                binding: *binding,
                resource: b.as_entire_binding(),
            })
            .collect();
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &p.get_bind_group_layout(0),
            entries: &entries,
        })
    }

    /// Runs the steps in order and waits for the GPU to finish them.
    fn run(&self, steps: &[(&wgpu::ComputePipeline, &wgpu::BindGroup, u32)]) -> Result<(), String> {
        let mut encoder = self.device.create_command_encoder(&Default::default());
        for (pipeline, group, groups) in steps {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, *group, &[]);
            pass.dispatch_workgroups(*groups, 1, 1);
        }
        self.queue.submit([encoder.finish()]);
        self.wait()
    }

    fn wait(&self) -> Result<(), String> {
        let waited = self.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(20)),
        });
        if self.lost.load(Relaxed) {
            return Err("the graphics driver crashed under load".into());
        }
        waited.map(|_| ()).map_err(|_| "the graphics chip stopped responding".into())
    }

    fn read_errors(&self) -> Result<u64, String> {
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(&self.errors, 0, &self.readback, 0, 4);
        self.queue.submit([encoder.finish()]);
        let slice = self.readback.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| ());
        self.wait()?;
        let view = slice.get_mapped_range().map_err(|e| format!("{e:?}"))?;
        let count = u32::from_le_bytes(view[..4].try_into().unwrap());
        drop(view);
        self.readback.unmap();
        Ok(count as u64)
    }
}

fn test_chip(
    adapter: &wgpu::Adapter,
    name: String,
    seconds: u32,
    progress: &Progress<Live>,
    sensors: Option<&Sensors>,
) -> ChipResult {
    let mut r = ChipResult { name, ..Default::default() };
    let outcome = Rig::new(adapter).and_then(|rig| {
        burn(&rig, &mut r, seconds, progress, sensors)?;
        if progress.stopped() {
            return Ok(());
        }
        progress.update(|l| l.stage = "Testing video memory");
        video_memory(&rig, &mut r, adapter.limits(), progress)
    });
    r.crashed = outcome.err();
    r
}

fn burn(
    rig: &Rig,
    r: &mut ChipResult,
    seconds: u32,
    progress: &Progress<Live>,
    sensors: Option<&Sensors>,
) -> Result<(), String> {
    let (burn, compare) = (rig.pipeline("burn"), rig.pipeline("compare"));
    let (data, golden) = (rig.storage(CELLS_BYTES), rig.storage(CELLS_BYTES));
    let compare_group = rig.bind(&compare, &[(1, &data), (2, &golden), (3, &rig.errors)]);

    // Find an amount of work that takes about 20 ms: long enough to load the chip, far too
    // short for Windows to think that it hung.
    let mut rounds = 64;
    let group = loop {
        let params = rig.params(0, rounds);
        let group = rig.bind(&burn, &[(0, &params), (1, &data)]);
        let begin = Instant::now();
        rig.run(&[(&burn, &group, CELLS / 64)])?;
        if begin.elapsed() > Duration::from_millis(20) || rounds >= 1 << 20 {
            break group;
        }
        rounds *= 2;
    };
    let mut encoder = rig.device.create_command_encoder(&Default::default());
    encoder.copy_buffer_to_buffer(&data, 0, &golden, 0, CELLS_BYTES);
    rig.queue.submit([encoder.finish()]);

    progress.update(|l| l.stage = "Under full load");
    let step = [(&burn, &group, CELLS / 64), (&compare, &compare_group, CELLS / 64)];
    let begin = Instant::now();
    let (mut count, mut last) = (0u32, begin);
    while begin.elapsed().as_secs_f32() < seconds as f32 && !progress.stopped() {
        rig.run(&[step[0], step[1], step[0], step[1]])?;
        count += 2;
        if last.elapsed() >= Duration::from_secs(1) {
            r.errors = rig.read_errors()?;
            r.speed.push(count as f32 / last.elapsed().as_secs_f32());
            let celsius = if r.name.contains("NVIDIA") {
                sensors.and_then(|s| s.read().gpu_celsius)
            } else {
                None
            };
            r.hottest = r.hottest.max(celsius);
            (count, last) = (0, Instant::now());
            r.seconds = begin.elapsed().as_secs_f32();
            progress.update(|l| {
                l.elapsed = r.seconds;
                l.speed = r.speed.clone();
                l.errors = r.errors;
                l.celsius = celsius;
            });
        }
    }
    r.seconds = begin.elapsed().as_secs_f32();
    r.errors = rig.read_errors()?;
    Ok(())
}

fn video_memory(
    rig: &Rig,
    r: &mut ChipResult,
    limits: wgpu::Limits,
    progress: &Progress<Live>,
) -> Result<(), String> {
    const BLOCK: u64 = 128 << 20;
    let binding = limits.max_storage_buffer_binding_size as u64;
    let block = BLOCK.min(binding).min(limits.max_buffer_size);
    let fitted = specs::gpus().iter().find(|g| g.name == r.name).map_or(0, |g| g.vram_bytes);
    // Half of dedicated memory, or 512 MB of a built-in chip's share of system memory.
    let target = if fitted > 1 << 30 { (fitted / 2).min(6 << 30) } else { 512 << 20 };

    rig.queue.write_buffer(&rig.errors, 0, &[0; 4]);
    let (fill, check) = (rig.pipeline("fill"), rig.pipeline("check"));
    let mut blocks = Vec::new();
    for _ in 0..target / block {
        let scope = rig.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let buffer = rig.storage(block);
        if pollster::block_on(scope.pop()).is_some() {
            break;
        }
        blocks.push(buffer);
    }
    let groups = (block / 16).div_ceil(256) as u32;
    for seed in [0x1234_5678u32, !0x1234_5678] {
        for (pipeline, verify) in [(&fill, false), (&check, true)] {
            for (i, buffer) in blocks.iter().enumerate() {
                if progress.stopped() {
                    return Ok(());
                }
                let params = rig.params(seed.wrapping_add(i as u32 * 7919), 0);
                let mut bindings = vec![(0, &params), (1, buffer)];
                if verify {
                    bindings.push((3, &rig.errors));
                }
                rig.run(&[(pipeline, &rig.bind(pipeline, &bindings), groups)])?;
            }
        }
    }
    r.memory_tested = blocks.len() as u64 * block;
    r.memory_errors = rig.read_errors()?;
    Ok(())
}

fn outcome(results: &[ChipResult], stopped: bool) -> Outcome {
    let mut f = Findings::default();
    let mut good = Vec::new();
    for r in results {
        let name = &r.name;
        let before = f.len();
        if let Some(why) = &r.crashed {
            f.fail(format!("{name} failed: {why}."));
        }
        if r.errors > 0 {
            f.fail(format!("{name} gave {} wrong results under load.", r.errors));
        }
        if r.memory_errors > 0 {
            f.fail(format!("{name} has faulty video memory ({} errors).", r.memory_errors));
        }
        if let Some(k) = sustained(&r.speed).filter(|k| *k < 0.5) {
            f.warn(format!(
                "{name} slowed to {:.0}% under load, so its cooling may be poor.",
                k * 100.0
            ));
        }
        if f.len() == before {
            good.push(format!("{name} was correct under {:.0} seconds of full load.", r.seconds));
        }
    }
    let mut o = if stopped && f.len() == 0 {
        Outcome::new(Status::Skipped, "Graphics test was stopped early.")
    } else {
        f.outcome(good.join(" "))
    };
    for r in results {
        o = o.detail("Graphics chip", r.name.clone());
        if let Some(k) = sustained(&r.speed) {
            o = o.detail("Speed kept", format!("{:.0}%", k * 100.0));
        }
        if let Some(c) = r.hottest {
            o = o.detail("Hottest", format!("{c} °C"));
        }
        o = o
            .detail("Wrong results", r.errors.to_string())
            .detail("Video memory tested", format!("{:.1} GB", r.memory_tested as f64 / (1u64 << 30) as f64))
            .detail("Video memory errors", r.memory_errors.to_string());
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_bad_chip_fails_the_pair() {
        let good = || ChipResult { name: "A".into(), seconds: 60.0, ..Default::default() };
        assert_eq!(outcome(&[good()], false).status, Status::Pass);
        let bad = ChipResult { memory_errors: 2, ..good() };
        assert_eq!(outcome(&[good(), bad], false).status, Status::Fail);
        let crashed = ChipResult { crashed: Some("driver".into()), ..good() };
        assert_eq!(outcome(&[crashed], true).status, Status::Fail);
    }
}
