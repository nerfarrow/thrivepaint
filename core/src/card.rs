//! Effects on the graphics card, where there is one, through Vulkan (wgpu). Only those that take
//! long on the processor: the distortions that take each pixel from somewhere else, and the blurs
//! that lay copies of the picture over each other. card.wgsl does what warp.rs and smear.rs do, in
//! 32-bit numbers: it looks the same, and is seldom the same to the bit. Whatever goes wrong on the
//! card, the processor does it instead.
//!
//! `THRIVEPAINT_GPU=off` leaves the card alone; `any` takes one that is only the processor again
//! (Mesa's lavapipe), which the tests do.

use crate::{
    adjust::Subject,
    effect::Stop,
    geom::{Affine, Rect},
    light::Light,
    noise,
    smear::Edge,
    warp::Bend,
    Px,
};
use rayon::prelude::*;
use std::{
    cell::Cell,
    collections::HashMap,
    sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex},
};

/// Why the card didn't make it.
pub(crate) enum Not {
    /// Stopped on the way: it isn't wanted any more.
    Stopped,
    /// The processor has to.
    Here,
}

/// So many pixels are made at a time: the screen, which the card draws as well, mustn't wait long.
/// The tests make many bands of their small pictures.
const BAND: u32 = if cfg!(test) { 1 << 12 } else { 1 << 20 };

pub(crate) struct Card {
    pub(crate) device: wgpu::Device,
    pub(crate) queue: wgpu::Queue,
    layout: wgpu::BindGroupLayout,
    pipes: HashMap<&'static str, wgpu::ComputePipeline>,
    pub(crate) limits: wgpu::Limits,
    /// One at a time: what goes wrong is told to whoever is on it.
    one: Mutex<()>,
    /// It went wrong once: then it is left alone.
    broken: AtomicBool,
    name: String,
    /// Where the last picture went up from. A new one is cleared first, which takes long.
    up: Mutex<Option<wgpu::Buffer>>,
}

/// Which one works the effects out: Settings > Graphics.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Device {
    /// The one Vulkan thinks best: the fastest graphics card there is.
    #[default]
    Best,
    /// The one of this name; where it is gone, the best one.
    Card(String),
    Processor,
}

static DEVICE: Mutex<Device> = Mutex::new(Device::Best);
/// The card as it was opened, and for which choice.
static OPEN: Mutex<Option<(Device, Option<Arc<Card>>)>> = Mutex::new(None);

thread_local! {
    static WITHOUT: Cell<bool> = const { Cell::new(false) };
}

/// `f` on the processor only, on this thread: to see what the card makes against it.
pub fn without_card<T>(f: impl FnOnce() -> T) -> T {
    let before = WITHOUT.replace(true);
    let to = f();
    WITHOUT.set(before);
    to
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn set_device(d: Device) {
    *lock(&DEVICE) = d;
}

/// The graphics card in use: nothing if none was wanted yet, nothing in that if the processor works
/// them out. Nothing is opened for it.
pub fn in_use() -> Option<Option<String>> {
    lock(&OPEN).as_ref().map(|o| o.1.as_ref().filter(|c| !c.broken.load(Ordering::Relaxed)).map(|c| c.name.clone()))
}

/// What the card is called, if there is one to use. Opens it, which can take a second.
pub fn name() -> Option<String> {
    card().map(|c| c.name.clone())
}

/// Opens the card beside whatever is going on, so that it is ready when an effect wants it.
pub fn warm() {
    std::thread::spawn(|| drop(card()));
}

pub(crate) fn card() -> Option<Arc<Card>> {
    if WITHOUT.get() {
        return None;
    }
    let want = lock(&DEVICE).clone();
    let mut open = lock(&OPEN);
    if open.as_ref().is_none_or(|o| o.0 != want) {
        *open = Some((want.clone(), self::open(&want).map(Arc::new)));
    }
    open.as_ref().and_then(|o| o.1.clone()).filter(|c| !c.broken.load(Ordering::Relaxed))
}

fn instance() -> wgpu::Instance {
    wgpu::Instance::new(&wgpu::InstanceDescriptor { backends: wgpu::Backends::VULKAN, flags: wgpu::InstanceFlags::empty(), ..Default::default() })
}

/// Mesa's lavapipe is the processor again, and slower at it than thrivePaint itself.
fn usable(info: &wgpu::AdapterInfo) -> bool {
    match std::env::var("THRIVEPAINT_GPU").unwrap_or_default().as_str() {
        "off" | "0" => false,
        "any" => true,
        _ => info.device_type != wgpu::DeviceType::Cpu,
    }
}

/// The graphics cards there are to choose from, by name.
pub fn cards() -> Vec<String> {
    let mut names: Vec<String> = instance().enumerate_adapters(wgpu::Backends::VULKAN).iter().map(|a| a.get_info()).filter(usable).map(|i| i.name).collect();
    names.dedup();
    names
}

fn open(want: &Device) -> Option<Card> {
    let instance = instance();
    let named = match want {
        Device::Processor => return None,
        Device::Card(name) => instance.enumerate_adapters(wgpu::Backends::VULKAN).into_iter().find(|a| a.get_info().name == *name && usable(&a.get_info())),
        Device::Best => None,
    };
    let adapter = match named {
        Some(a) => a,
        None => pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, ..Default::default() })).ok()?,
    };
    let info = adapter.get_info();
    if !usable(&info) {
        return None;
    }
    let limits = adapter.limits();
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("thrivePaint"),
        required_features: wgpu::Features::empty(),
        required_limits: limits.clone(),
        memory_hints: wgpu::MemoryHints::Performance,
        trace: wgpu::Trace::Off,
    }))
    .ok()?;
    // Never the end of the program: whatever isn't caught is only told.
    device.on_uncaptured_error(Box::new(|e| eprintln!("thrivePaint: the graphics card: {e}")));
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("card.wgsl"), source: wgpu::ShaderSource::Wgsl(include_str!("card.wgsl").into()) });
    let compute = wgpu::ShaderStages::COMPUTE;
    let texture = |b| wgpu::BindGroupLayoutEntry {
        binding: b,
        visibility: compute,
        ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Uint, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
        count: None,
    };
    let buffer = |b, ty| wgpu::BindGroupLayoutEntry { binding: b, visibility: compute, ty: wgpu::BindingType::Buffer { ty, has_dynamic_offset: false, min_binding_size: None }, count: None };
    let read = wgpu::BufferBindingType::Storage { read_only: true };
    let mut entries: Vec<_> = (0..7).chain([13]).map(texture).collect();
    entries.extend([buffer(7, read), buffer(8, read), buffer(9, wgpu::BufferBindingType::Uniform), buffer(10, read), buffer(11, wgpu::BufferBindingType::Storage { read_only: false })]);
    entries.push(wgpu::BindGroupLayoutEntry {
        binding: 12,
        visibility: compute,
        ty: wgpu::BindingType::StorageTexture { access: wgpu::StorageTextureAccess::WriteOnly, format: wgpu::TextureFormat::Rgba16Uint, view_dimension: wgpu::TextureViewDimension::D2 },
        count: None,
    });
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: None, entries: &entries });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[&layout], push_constant_ranges: &[] });
    device.push_error_scope(wgpu::ErrorFilter::Validation);
    let pipes = ["moved", "over", "smear", "lit", "halve"]
        .into_iter()
        .map(|name| {
            let p = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(name),
                layout: Some(&pipeline_layout),
                module: &module,
                entry_point: Some(name),
                compilation_options: Default::default(),
                cache: None,
            });
            (name, p)
        })
        .collect();
    if let Some(e) = pollster::block_on(device.pop_error_scope()) {
        eprintln!("thrivePaint: the graphics card can't: {e}");
        return None;
    }
    Some(Card { device, queue, layout, pipes, limits, one: Mutex::new(()), broken: AtomicBool::new(false), name: info.name, up: Mutex::default() })
}

/// What goes into card.wgsl's `p`.
#[derive(Default, Clone, Copy)]
struct Params {
    i: [[i32; 4]; 6],
    f: [[f32; 4]; 4],
}

impl Params {
    fn bytes(&self) -> Vec<u8> {
        let i = self.i.iter().flatten().flat_map(|v| v.to_ne_bytes());
        i.chain(self.f.iter().flatten().flat_map(|v| v.to_ne_bytes())).collect()
    }
}

fn rect(r: Rect) -> [i32; 4] {
    [r.x0, r.y0, r.w(), r.h()]
}

fn edge_id(e: Edge) -> i32 {
    match e {
        Edge::Clamp => 0,
        Edge::Wrap => 1,
        Edge::Mirror => 2,
        Edge::Transparent => 3,
    }
}

fn u32s(v: &[[u32; 4]]) -> Vec<u8> {
    v.iter().flatten().flat_map(|v| v.to_ne_bytes()).collect()
}

/// A copy over the others, for card.wgsl's `copy_of`.
fn copy(m: &Affine, k: f32) -> [[u32; 4]; 2] {
    let f = |v: f64| (v as f32).to_bits();
    [[f(m.a), f(m.b), f(m.c), f(m.d)], [f(m.e), f(m.f), k.to_bits(), 0]]
}

/// Which bend, its numbers and what else it needs.
fn bend(b: &Bend) -> (i32, [[f32; 4]; 4], Vec<[u32; 4]>) {
    let f = |v: f64| v as f32;
    let mut n = [[0.0f32; 4]; 4];
    let mut extra = vec![];
    let kind = match *b {
        Bend::Bulge { c, r, b } => {
            n[0] = [f(c.x), f(c.y), f(r), f(b)];
            0
        }
        Bend::Twist { c, r, a } => {
            n[0] = [f(c.x), f(c.y), f(r), f(a)];
            1
        }
        Bend::Spherize { c, r, a } => {
            n[0] = [f(c.x), f(c.y), f(r), f(a)];
            2
        }
        Bend::Polar { c, r, a } => {
            n[0] = [f(c.x), f(c.y), f(r), f(a)];
            3
        }
        Bend::Mirrors { c, d, size, k } => {
            n[0] = [f(c.x), f(c.y), 0.0, 0.0];
            n[1] = [f(d.x), f(d.y), f(size), f(k)];
            4
        }
        Bend::Waves { c, d, high, long, lobes, damping, phase, r, form, pattern, edges } => {
            n[0] = [f(c.x), f(c.y), f(d.x), f(d.y)];
            n[1] = [f(high), f(long), f(lobes), f(damping)];
            n[2] = [f(phase), f(r), pattern as i32 as f32, form as i32 as f32];
            n[3] = edges.map(f);
            5
        }
        Bend::Dents { c, d, cell, far, rounds, swing, less, seed } => {
            n[0] = [f(c.x), f(c.y), f(d.x), f(d.y)];
            n[1] = [f(cell), f(far), rounds as f32, 0.0];
            let slopes = noise::slopes();
            extra = slopes.chunks(2).map(|s| [s[0][0], s[0][1], s[1][0], s[1][1]].map(f32::to_bits)).collect();
            let (mut k, mut fine) = (swing, 1.0f64);
            for r in 0..rounds as u64 {
                let seed = ((seed as u64) << 8 | r).wrapping_mul(noise::GOLDEN);
                extra.push([k.to_bits(), (fine as f32).to_bits(), seed as u32, (seed >> 32) as u32]);
                (k, fine) = (k * less, fine * 2.0);
            }
            6
        }
    };
    (kind, n, extra)
}

/// The picture's pixels over `area`: as stored, and as light.
struct Pic {
    _tex: wgpu::Texture,
    view: wgpu::TextureView,
    lit: wgpu::TextureView,
    area: Rect,
}

impl Card {
    fn texture(&self, w: u32, h: u32, format: wgpu::TextureFormat, usage: wgpu::TextureUsages) -> wgpu::Texture {
        self.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        })
    }

    fn light_texture(&self, w: u32, h: u32) -> wgpu::Texture {
        self.texture(w, h, wgpu::TextureFormat::Rgba16Uint, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING)
    }

    fn buffer(&self, bytes: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
        self.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: bytes.max(16).next_multiple_of(16), usage, mapped_at_creation: false })
    }

    fn filled(&self, data: &[u8], usage: wgpu::BufferUsages) -> wgpu::Buffer {
        let b = self.buffer(data.len() as u64, usage | wgpu::BufferUsages::COPY_DST);
        if !data.is_empty() {
            self.queue.write_buffer(&b, 0, data);
        }
        b
    }

    fn fits(&self, r: Rect) -> bool {
        let most = self.limits.max_texture_dimension_2d as i32;
        let up = (4 * r.w().max(0) as u64).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as u64) * r.h().max(0) as u64;
        r.w() > 0 && r.h() > 0 && r.w() <= most && r.h() <= most && up <= self.limits.max_buffer_size
    }

    fn picture(&self, job: &Job, s: &Subject, area: Rect, tables: &(wgpu::Buffer, wgpu::Buffer)) -> Option<Pic> {
        let (w, h) = (area.w() as u32, area.h() as u32);
        // Straight to where the card fetches it from, on all threads.
        let line = (4 * w).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let size = line as u64 * h as u64;
        let mut kept = lock(&self.up);
        let up = match kept.take().filter(|b| b.size() >= size) {
            Some(b) => {
                let ready = Arc::new(AtomicBool::new(false));
                let r = ready.clone();
                b.slice(..size).map_async(wgpu::MapMode::Write, move |m| r.store(m.is_ok(), Ordering::Relaxed));
                if self.device.poll(wgpu::PollType::Wait).is_err() || !ready.load(Ordering::Relaxed) {
                    job.lost.store(true, Ordering::Relaxed);
                }
                b
            }
            None => self.device.create_buffer(&wgpu::BufferDescriptor { label: None, size, usage: wgpu::BufferUsages::MAP_WRITE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: true }),
        };
        if job.lost.load(Ordering::Relaxed) {
            return None;
        }
        up.slice(..size).get_mapped_range_mut().par_chunks_mut(line as usize).enumerate().for_each_init(
            || vec![[0u8; 4]; w as usize],
            |row, (i, to)| {
                s.px.read_row(area.x0, area.y0 + i as i32, row);
                to[..4 * w as usize].copy_from_slice(row.as_flattened());
            },
        );
        up.unmap();
        let tex = self.texture(w, h, wgpu::TextureFormat::Rgba8Uint, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST);
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_buffer_to_texture(
            wgpu::TexelCopyBufferInfo { buffer: &up, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(line), rows_per_image: Some(h) } },
            wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        self.queue.submit([enc.finish()]);
        *kept = Some(up);
        drop(kept);
        let view = tex.create_view(&Default::default());
        let lit = self.light_texture(w, h).create_view(&Default::default());
        let none = self.buffer(16, wgpu::BufferUsages::STORAGE);
        let bind = Bind { pic: &view, lit: None, levels: [None; 5], mid: None, to: &tables.0, back: &tables.1, extra: &none, out: None, put: Some(&lit) };
        job.run("lit", &Params::default(), &job.group(&bind), (w, h), |_| {});
        Some(Pic { _tex: tex, view, lit, area })
    }

    /// The card's part of a job, all of it at once: nothing else may use it meanwhile.
    pub(crate) fn job<T>(&self, f: impl FnOnce(&Job) -> Result<T, Not>) -> Result<T, Not> {
        let _one = lock(&self.one);
        self.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING;
        let job = Job {
            card: self,
            empty: self.texture(1, 1, wgpu::TextureFormat::Rgba16Uint, usage).create_view(&Default::default()),
            empty_put: self.texture(1, 1, wgpu::TextureFormat::Rgba16Uint, usage).create_view(&Default::default()),
            empty_out: self.buffer(16, wgpu::BufferUsages::STORAGE),
            params: self.buffer(160, wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST),
            lost: Arc::new(AtomicBool::new(false)),
        };
        let to = f(&job);
        let wrong = [wgpu::ErrorFilter::Validation, wgpu::ErrorFilter::OutOfMemory].map(|_| pollster::block_on(self.device.pop_error_scope()));
        if let Some(e) = wrong.iter().flatten().next() {
            eprintln!("thrivePaint: the graphics card couldn't, the processor does it: {e}");
            if matches!(e, wgpu::Error::Validation { .. }) {
                // That is a mistake of thrivePaint's: it will happen again.
                self.broken.store(true, Ordering::Relaxed);
            }
            return Err(Not::Here);
        }
        if job.lost.load(Ordering::Relaxed) {
            self.broken.store(true, Ordering::Relaxed);
            return Err(Not::Here);
        }
        to
    }
}

/// What a job holds on the card.
pub(crate) struct Job<'a> {
    card: &'a Card,
    empty: wgpu::TextureView,
    empty_put: wgpu::TextureView,
    empty_out: wgpu::Buffer,
    params: wgpu::Buffer,
    pub(crate) lost: Arc<AtomicBool>,
}

/// What one run of card.wgsl reads and writes.
struct Bind<'a> {
    pic: &'a wgpu::TextureView,
    lit: Option<&'a wgpu::TextureView>,
    levels: [Option<&'a wgpu::TextureView>; 5],
    mid: Option<&'a wgpu::TextureView>,
    to: &'a wgpu::Buffer,
    back: &'a wgpu::Buffer,
    extra: &'a wgpu::Buffer,
    out: Option<&'a wgpu::Buffer>,
    put: Option<&'a wgpu::TextureView>,
}

impl Job<'_> {
    fn group(&self, b: &Bind) -> wgpu::BindGroup {
        fn view(b: u32, v: &wgpu::TextureView) -> wgpu::BindGroupEntry<'_> {
            wgpu::BindGroupEntry { binding: b, resource: wgpu::BindingResource::TextureView(v) }
        }
        fn buf(b: u32, v: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
            wgpu::BindGroupEntry { binding: b, resource: v.as_entire_binding() }
        }
        let mut entries = vec![view(0, b.pic)];
        entries.extend((0..5).map(|i| view(1 + i as u32, b.levels[i].unwrap_or(&self.empty))));
        entries.extend([
            view(6, b.mid.unwrap_or(&self.empty)),
            buf(7, b.to),
            buf(8, b.back),
            buf(9, &self.params),
            buf(10, b.extra),
            buf(11, b.out.unwrap_or(&self.empty_out)),
            view(12, b.put.unwrap_or(&self.empty_put)),
            view(13, b.lit.unwrap_or(&self.empty)),
        ]);
        self.card.device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &self.card.layout, entries: &entries })
    }

    /// One run of an entry over so many pixels, and then what else is to be done.
    fn run(&self, entry: &str, p: &Params, group: &wgpu::BindGroup, (w, h): (u32, u32), after: impl FnOnce(&mut wgpu::CommandEncoder)) -> wgpu::SubmissionIndex {
        self.card.queue.write_buffer(&self.params, 0, &p.bytes());
        let mut enc = self.card.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.card.pipes[entry]);
            pass.set_bind_group(0, group, &[]);
            pass.dispatch_workgroups(w.div_ceil(16), h.div_ceil(16), 1);
        }
        after(&mut enc);
        self.card.queue.submit([enc.finish()])
    }

    pub(crate) fn wait(&self) -> Result<(), Not> {
        if self.card.device.poll(wgpu::PollType::Wait).is_err() {
            self.lost.store(true, Ordering::Relaxed);
            return Err(Not::Here);
        }
        Ok(())
    }

    /// Band after band of `area`, by `entry`: the pixels it makes, row after row. While one band is
    /// copied off the card, it makes the next.
    fn made(&self, stop: &Stop, entry: &str, area: Rect, mut p: Params, b: Bind) -> Result<Vec<Px>, Not> {
        let (w, h) = (area.w() as u32, area.h() as u32);
        let rows = (BAND / w).clamp(1, h);
        let bytes = 4 * w as u64 * rows as u64;
        let limits = &self.card.limits;
        if bytes > limits.max_storage_buffer_binding_size as u64 || bytes > limits.max_buffer_size {
            return Err(Not::Here);
        }
        let two: Vec<_> = (0..2)
            .map(|_| {
                let out = self.card.buffer(bytes, wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC);
                let back = self.card.buffer(bytes, wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST);
                let group = self.group(&Bind { out: Some(&out), ..b });
                (out, back, group)
            })
            .collect();
        let mut to = vec![[0u8; 4]; w as usize * h as usize];
        p.i[0] = rect(area);
        let bands: Vec<u32> = (0..h).step_by(rows as usize).collect();
        let size = |y: u32| 4 * w as u64 * rows.min(h - y) as u64;
        let start = |k: usize, p: &mut Params| {
            let (y, (out, back, group)) = (bands[k], &two[k % 2]);
            p.i[3][2] = y as i32;
            p.i[3][3] = rows.min(h - y) as i32;
            self.run(entry, p, group, (w, rows.min(h - y)), |enc| enc.copy_buffer_to_buffer(out, 0, back, 0, size(y)))
        };
        let mut running = start(0, &mut p);
        for k in 0..bands.len() {
            if stop.on() {
                return Err(Not::Stopped);
            }
            let next = (k + 1 < bands.len()).then(|| start(k + 1, &mut p));
            let (y, back) = (bands[k], &two[k % 2].1);
            let slice = back.slice(..size(y));
            let mapped = Arc::new(AtomicBool::new(false));
            let m = mapped.clone();
            slice.map_async(wgpu::MapMode::Read, move |r| m.store(r.is_ok(), Ordering::Relaxed));
            if self.card.device.poll(wgpu::PollType::WaitForSubmissionIndex(running.clone())).is_err() {
                self.lost.store(true, Ordering::Relaxed);
                return Err(Not::Here);
            }
            if !mapped.load(Ordering::Relaxed) {
                return Err(Not::Here);
            }
            {
                let from = slice.get_mapped_range();
                let at = y as usize * w as usize * 4;
                // On one thread: from where the card leaves it, several at once take four times as long.
                to.as_flattened_mut()[at..at + from.len()].copy_from_slice(&from);
            }
            back.unmap();
            if let Some(n) = next {
                running = n;
            }
        }
        Ok(to)
    }

    /// Real light, both ways, as the processor has it.
    fn tables(&self) -> Result<(wgpu::Buffer, wgpu::Buffer), Not> {
        let light = Light::real();
        let (to, Some(back)) = light.tables() else { return Err(Not::Here) };
        let to: Vec<u8> = to.iter().flat_map(|v| v.to_ne_bytes()).collect();
        let back: Vec<u8> = back.iter().flat_map(|v| (*v as u32).to_ne_bytes()).collect();
        let usage = wgpu::BufferUsages::STORAGE;
        Ok((self.card.filled(&to, usage), self.card.filled(&back, usage)))
    }
}

/// The area `Wide::read` takes for `area`.
fn read_area(s: &Subject, area: Rect, edge: Edge) -> Rect {
    let whole = s.px.bounds();
    if matches!(edge, Edge::Wrap | Edge::Mirror) { whole } else { area.and(whole) }
}

/// warp.rs `moved` on the card: the new pixels of what is selected, row after row.
pub(crate) fn moved(s: &Subject, stop: &Stop, edge: Edge, reach: Rect, levels: usize, breaks: bool, b: &Bend) -> Result<Vec<Px>, Not> {
    let card = card().ok_or(Not::Here)?;
    let area = read_area(s, reach, edge);
    if !card.fits(area) || !card.fits(s.area) {
        return Err(Not::Here);
    }
    card.job(|job| {
        let (to, back) = job.tables()?;
        let tables = (to, back);
        let pic = card.picture(job, s, area, &tables).ok_or(Not::Here)?;
        let (to, back) = tables;
        let pic_view = &pic.view;
        let (kind, f, extra) = bend(b);
        let extra = card.filled(&u32s(&extra), wgpu::BufferUsages::STORAGE);
        let whole = s.px.bounds();
        let mut p = Params { f, ..Default::default() };
        p.i[1] = rect(pic.area);
        p.i[2] = [whole.w(), whole.h(), edge_id(edge), levels as i32];
        p.i[3] = [kind, breaks as i32, 0, 0];
        // Smaller and smaller: each from the one before.
        let mut smaller: Vec<(wgpu::Texture, wgpu::TextureView)> = vec![];
        let (mut w, mut h) = (area.w() as u32, area.h() as u32);
        for _ in 0..levels {
            (w, h) = (w.div_ceil(2), h.div_ceil(2));
            let t = card.light_texture(w, h);
            let v = t.create_view(&Default::default());
            let bind = Bind { pic: pic_view, lit: None, levels: [None; 5], mid: Some(smaller.last().map_or(&pic.lit, |l| &l.1)), to: &to, back: &back, extra: &extra, out: None, put: Some(&v) };
            job.run("halve", &p, &job.group(&bind), (w, h), |_| {});
            smaller.push((t, v));
        }
        let views: [Option<&wgpu::TextureView>; 5] = std::array::from_fn(|i| smaller.get(i).map(|l| &l.1));
        job.made(stop, "moved", s.area, p, Bind { pic: pic_view, lit: Some(&pic.lit), levels: views, mid: None, to: &to, back: &back, extra: &extra, out: None, put: None })
    })
}

/// smear.rs on the card: copies of the picture over each other, and of a first round of them.
/// `from` is the area of the picture they look at; `mid`, where the first round is made and how.
pub(crate) fn copies(s: &Subject, stop: &Stop, edge: Edge, from: Rect, near: &[(Affine, f32)], mid: Option<(Rect, &[(Affine, f32)])>, far: &[(Affine, f32)]) -> Result<Vec<Px>, Not> {
    let card = card().ok_or(Not::Here)?;
    let area = read_area(s, from, edge);
    let mid_area = mid.map(|(r, _)| if edge == Edge::Transparent { r } else { r.and(s.px.bounds()) });
    if !card.fits(area) || !card.fits(s.area) || mid_area.is_some_and(|r| !card.fits(r)) {
        return Err(Not::Here);
    }
    card.job(|job| {
        let (to, back) = job.tables()?;
        let tables = (to, back);
        let pic = card.picture(job, s, area, &tables).ok_or(Not::Here)?;
        let (to, back) = tables;
        let pic_view = &pic.view;
        let round = mid.map_or(&[][..], |m| m.1);
        let maps: Vec<[u32; 4]> = round.iter().chain(near).chain(far).flat_map(|(m, k)| copy(m, *k)).collect();
        let extra = card.filled(&u32s(&maps), wgpu::BufferUsages::STORAGE);
        let whole = s.px.bounds();
        let mut p = Params::default();
        p.i[1] = rect(pic.area);
        p.i[2] = [whole.w(), whole.h(), edge_id(edge), 0];
        p.i[5] = [round.len() as i32, near.len() as i32, far.len() as i32, round.len() as i32];
        let made = mid_area.map(|r| {
            let t = card.light_texture(r.w() as u32, r.h() as u32);
            let v = t.create_view(&Default::default());
            (t, v, r)
        });
        if let Some((_, v, r)) = &made {
            p.i[4] = rect(*r);
            let group = job.group(&Bind { pic: pic_view, lit: Some(&pic.lit), levels: [None; 5], mid: None, to: &to, back: &back, extra: &extra, out: None, put: Some(v) });
            let (w, h) = (r.w() as u32, r.h() as u32);
            let rows = (BAND / w).clamp(1, h);
            for y in (0..h).step_by(rows as usize) {
                if stop.on() {
                    return Err(Not::Stopped);
                }
                let n = rows.min(h - y);
                p.i[3][2] = y as i32;
                p.i[3][3] = n as i32;
                job.run("smear", &p, &group, (w, n), |_| {});
                job.wait()?;
            }
        }
        job.made(stop, "over", s.area, p, Bind { pic: pic_view, lit: Some(&pic.lit), levels: [None; 5], mid: made.as_ref().map(|m| &m.1), to: &to, back: &back, extra: &extra, out: None, put: None })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        effect::{tests::{busy, run}, Effect},
        geom::pt,
        selection::Selection,
        warp::{Pattern, Waveform, Waves},
    };

    /// What the card makes, with settings that reach every way there is through card.wgsl.
    fn ported() -> Vec<Effect> {
        let c = (0.0, 0.0);
        let mut v = vec![
            Effect::Fragment { count: 4, distance: 8.0, rotation: 20.0 },
            Effect::Fragment { count: 7, distance: 60.0, rotation: 0.0 },
            Effect::Motion { angle: 25.0, distance: 10.0, centered: true, edge: Edge::Clamp },
            Effect::Motion { angle: 25.0, distance: 80.0, centered: false, edge: Edge::Mirror },
            Effect::Motion { angle: 0.0, distance: 200.0, centered: true, edge: Edge::Wrap },
            Effect::Motion { angle: 90.0, distance: 40.0, centered: true, edge: Edge::Transparent },
            Effect::Radial { angle: 4.0, center: c },
            Effect::Radial { angle: 90.0, center: (0.5, -1.0) },
            Effect::Zoom { distance: 1.25, focus: 2.0, center: c },
            Effect::Zoom { distance: 4.0, focus: 0.0, center: (-0.6, 0.3) },
            Effect::Bulge { amount: 0.45, center: c, edge: Edge::Clamp },
            Effect::Bulge { amount: -3.0, center: (0.9, 0.2), edge: Edge::Wrap },
            Effect::Dents { scale: 25.0, refraction: 50.0, detail: 10.0, turbulence: 10.0, angle: 0.0, seed: 1 },
            Effect::Dents { scale: 200.0, refraction: 200.0, detail: 100.0, turbulence: 100.0, angle: 70.0, seed: 1 },
            Effect::PolarInversion { amount: 1.0, center: c, edge: Edge::Mirror },
            Effect::PolarInversion { amount: -2.0, center: (0.3, 0.3), edge: Edge::Transparent },
            Effect::Spherize { amount: 50.0, radius: 100.0, center: c, edge: Edge::Clamp },
            Effect::Spherize { amount: -80.0, radius: 60.0, center: c, edge: Edge::Transparent },
            Effect::TileReflection { angle: 30.0, size: 40.0, curvature: 8.0, center: c, edge: Edge::Mirror },
            Effect::TileReflection { angle: -10.0, size: 120.0, curvature: -20.0, center: c, edge: Edge::Clamp },
            Effect::Twist { amount: 30.0, size: 1.0, center: c },
            Effect::Twist { amount: -200.0, size: 2.0, center: (-1.0, 1.0) },
        ];
        v.extend(Pattern::ALL.into_iter().zip(Waveform::ALL.into_iter().cycle()).map(|(pattern, form)| {
            Effect::Waves(Waves { pattern, form, amplitude: 10.0, length: 10.0, lobes: 6.0, damping: 1.0, angle: 20.0, phase: 30.0, center: (0.1, 0.0), edge: Edge::Transparent })
        }));
        v.extend(Waveform::ALL.into_iter().map(|form| {
            Effect::Waves(Waves { pattern: Pattern::Linear, form, amplitude: 4.0, length: 30.0, lobes: 3.0, damping: 0.0, angle: 0.0, phase: 0.0, center: (0.0, 0.0), edge: Edge::Mirror })
        }));
        v
    }

    #[test]
    fn as_on_the_processor() {
        let Some(c) = card() else {
            eprintln!("No graphics card to compare with.");
            return;
        };
        eprintln!("The graphics card: {}", c.name);
        let mut d = busy(301, 203);
        for selected in [false, true] {
            if selected {
                let edge = vec![pt(60.0, 40.0), pt(250.5, 50.0), pt(220.5, 180.0), pt(70.0, 160.0)];
                d.selection = Selection::new(vec![edge], d.bounds(), true).map(Arc::new);
            }
            for e in ported() {
                let t = std::time::Instant::now();
                let on = run(&d, &e).to_pixels();
                let took = t.elapsed();
                let off = without_card(|| run(&d, &e)).to_pixels();
                // Colors times alpha: what can hardly be seen has hardly a say.
                let seen = |p: &Px| [0, 1, 2].map(|k| p[k] as i32 * p[3] as i32 / 255).into_iter().chain([p[3] as i32]);
                let far: Vec<i32> = on.iter().zip(&off).map(|(p, q)| seen(p).zip(seen(q)).map(|(a, b)| (a - b).abs()).max().unwrap_or(0)).collect();
                let wrong = far.iter().filter(|v| **v > 8).count();
                let mean = far.iter().sum::<i32>() as f64 / far.len() as f64;
                eprintln!("{selected} {e:?}: {wrong} of {} pixels more than 8 off, {mean:.3} on average; {took:?}", far.len());
                // Only near a break or where it is wild can 32 bits put a pixel elsewhere than 64.
                assert!(wrong * 100 < far.len() && mean < 0.3, "{selected} {e:?}");
            }
        }
    }
}
