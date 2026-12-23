//! A 3D model drawn for the screen on the graphics card: card.wgsl here does what see.rs does,
//! triangle by triangle, for what the card can: the model's own colours and those of its corners,
//! smooth or not, near or from far. Paint on it, pictures on its surface and an outline are the
//! processor's still. What goes wrong on the card is drawn by the processor instead.

use super::{see::{bright, Eye, Part, Style}, Solid};
use crate::{
    card::{self, Card, Not},
    effect::Stop,
    Px,
};
use rayon::prelude::*;
use std::sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex, Weak};

/// Places looked at in each pixel of what is drawn.
const SAMPLES: u32 = 4;
const DRAWN: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const DEEP: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// So many models stay on the card, the last ones drawn.
const KEPT: usize = 3;

/// A model as the card has it.
struct Mesh {
    of: Weak<Solid>,
    points: wgpu::Buffer,
    faces: wgpu::Buffer,
    normals: wgpu::Buffer,
    tints: Option<wgpu::Buffer>,
}

struct Pipes {
    model: wgpu::RenderPipeline,
    finish: wgpu::RenderPipeline,
    model_layout: wgpu::BindGroupLayout,
    finish_layout: wgpu::BindGroupLayout,
    meshes: Vec<Mesh>,
    /// What it was drawn in last time, for as large a picture.
    room: Option<Room>,
}

struct Room {
    size: (u32, u32, u32),
    drawn: wgpu::TextureView,
    deep: wgpu::TextureView,
    out: wgpu::Texture,
    back: wgpu::Buffer,
}

/// For the card they were made for; none where it can't draw models.
static PIPES: Mutex<Option<(Weak<Card>, Option<Pipes>)>> = Mutex::new(None);
/// Models the card drew, for the tests to know it did.
#[cfg(test)]
pub(super) static DREW: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether the card can draw it as the processor would.
pub(super) fn can(s: &Solid, style: &Style, painted: bool) -> bool {
    let skins = style.own_colors && !s.uv.is_empty() && s.looks.iter().any(|l| l.skin.is_some());
    !painted && style.outline <= 0.0 && !skins && !s.faces.is_empty()
}

fn words(v: &[u32]) -> &[u8] {
    // u32s are four bytes each, and as aligned as bytes need to be.
    unsafe { std::slice::from_raw_parts(v.as_ptr() as *const u8, std::mem::size_of_val(v)) }
}

fn floats(v: &[f32]) -> &[u8] {
    unsafe { std::slice::from_raw_parts(v.as_ptr() as *const u8, std::mem::size_of_val(v)) }
}

impl Pipes {
    fn new(card: &Arc<Card>) -> Option<Pipes> {
        let device = &card.device;
        device.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("model card.wgsl"), source: wgpu::ShaderSource::Wgsl(include_str!("card.wgsl").into()) });
        let both = wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT;
        let uniform = wgpu::BindGroupLayoutEntry { binding: 0, visibility: both, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }, count: None };
        let read = |b| wgpu::BindGroupLayoutEntry {
            binding: b,
            visibility: wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        };
        let model_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: None, entries: &[uniform, read(1), read(2), read(3), read(4), read(5)] });
        let drawn = wgpu::BindGroupLayoutEntry {
            binding: 6,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: false }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: true },
            count: None,
        };
        let finish_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: None, entries: &[uniform, drawn] });
        let pipe = |layout: &wgpu::BindGroupLayout, vertex: &str, fragment: &str, deep: bool, samples: u32| {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[layout], push_constant_ranges: &[] });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(fragment),
                layout: Some(&layout),
                vertex: wgpu::VertexState { module: &module, entry_point: Some(vertex), compilation_options: Default::default(), buffers: &[] },
                primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, cull_mode: None, ..Default::default() },
                depth_stencil: deep.then(|| wgpu::DepthStencilState {
                    format: DEEP,
                    depth_write_enabled: true,
                    depth_compare: wgpu::CompareFunction::Less,
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState { count: samples, ..Default::default() },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(fragment),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format: DRAWN, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview: None,
                cache: None,
            })
        };
        let model = pipe(&model_layout, "corner", "surface", true, SAMPLES);
        let finish = pipe(&finish_layout, "whole", "finish", false, 1);
        if let Some(e) = pollster::block_on(device.pop_error_scope()) {
            eprintln!("thrivePaint: the graphics card can't draw 3D models: {e}");
            return None;
        }
        Some(Pipes { model, finish, model_layout, finish_layout, meshes: vec![], room: None })
    }

    /// The model on the card: put there if it isn't yet.
    fn mesh(&mut self, card: &Card, s: &Arc<Solid>) -> Result<usize, Not> {
        self.meshes.retain(|m| m.of.strong_count() > 0);
        if let Some(i) = self.meshes.iter().position(|m| std::ptr::eq(m.of.as_ptr(), Arc::as_ptr(s))) {
            let m = self.meshes.remove(i);
            self.meshes.push(m);
            return Ok(self.meshes.len() - 1);
        }
        let points: Vec<f32> = s.points.par_iter().flat_map_iter(|p| *p).collect();
        let faces: Vec<u32> = s.faces.par_iter().flat_map_iter(|f| [f.p[0], f.p[1], f.p[2], f.look]).collect();
        let normals: Vec<u32> = if s.corners.len() == s.faces.len() {
            s.corners
                .par_iter()
                .flat_map_iter(|c| {
                    let n = c.as_flattened();
                    let two = |a: i16, b: i16| a as u16 as u32 | (b as u16 as u32) << 16;
                    [two(n[0], n[1]), two(n[2], n[3]), two(n[4], n[5]), two(n[6], n[7]), two(n[8], 0)]
                })
                .collect()
        } else {
            vec![0; 5 * s.faces.len()]
        };
        let tints: Option<Vec<u32>> = (s.tints.len() == s.faces.len()).then(|| s.tints.par_iter().flat_map_iter(|t| t.map(u32::from_le_bytes)).collect());
        let most = card.limits.max_storage_buffer_binding_size as u64;
        let large = |b: usize| b as u64 > most || b as u64 > card.limits.max_buffer_size;
        if [points.len(), faces.len(), normals.len(), tints.as_ref().map_or(0, Vec::len)].iter().any(|n| large(4 * n)) {
            return Err(Not::Here);
        }
        let up = |data: &[u8]| {
            let b = card.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: (data.len() as u64).max(16).next_multiple_of(16), usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
            card.queue.write_buffer(&b, 0, data);
            b
        };
        let mesh = Mesh { of: Arc::downgrade(s), points: up(floats(&points)), faces: up(words(&faces)), normals: up(words(&normals)), tints: tints.as_deref().map(|t| up(words(t))) };
        if self.meshes.len() >= KEPT {
            self.meshes.remove(0);
        }
        self.meshes.push(mesh);
        Ok(self.meshes.len() - 1)
    }

    /// Where it is drawn, for a picture of `w` by `h` drawn `over` times as finely each way.
    fn room(&mut self, card: &Card, (w, h, over): (u32, u32, u32)) -> &Room {
        if self.room.as_ref().is_none_or(|r| r.size != (w, h, over)) {
            let texture = |w: u32, h: u32, format, samples, usage| {
                card.device.create_texture(&wgpu::TextureDescriptor {
                    label: None,
                    size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: samples,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage,
                    view_formats: &[],
                })
            };
            let target = wgpu::TextureUsages::RENDER_ATTACHMENT;
            let drawn = texture(w * over, h * over, DRAWN, SAMPLES, target | wgpu::TextureUsages::TEXTURE_BINDING).create_view(&Default::default());
            let deep = texture(w * over, h * over, DEEP, SAMPLES, target).create_view(&Default::default());
            let out = texture(w, h, DRAWN, 1, target | wgpu::TextureUsages::COPY_SRC);
            let line = (4 * w).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) as u64;
            let back = card.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: line * h as u64, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
            self.room = Some(Room { size: (w, h, over), drawn, deep, out, back });
        }
        self.room.as_ref().expect("made above")
    }
}

/// What card.wgsl's `v` is.
fn view(s: &Solid, part: &Part, eye: &Eye, style: &Style, (w, h): (u32, u32), over: u32) -> Vec<u8> {
    let axes = eye.axes();
    let lamp = Eye { roll: eye.roll - eye.lamp, mirror: false, ..*eye }.axes();
    let half = w.min(h) as f32 / 2.0;
    let four = |a: [f32; 3], w: f32| [a[0], a[1], a[2], w];
    let tinted = style.own_colors && s.tints.len() == s.faces.len();
    let f: [[f32; 4]; 9] = [
        four(axes[0], 0.0),
        four(axes[1], 0.0),
        four(axes[2], 0.0),
        four(lamp[0], 0.0),
        four(lamp[1], 0.0),
        four(lamp[2], 0.0),
        four(part.centre, 1.0 / part.radius),
        [2.0 * half / w as f32, 2.0 * half / h as f32, eye.zoom, eye.perspective as u8 as f32],
        [eye.shift.0, eye.shift.1, style.smooth as u8 as f32, tinted as u8 as f32],
    ];
    let mut bytes = floats(f.as_flattened()).to_vec();
    bytes.extend(words(&[over, SAMPLES, 0, 0]));
    bytes
}

/// The model as see.rs's `draw` makes it with nothing painted on it, `over` by `over` pixels of the
/// card's to each of these, each with four places. `only` as for `draw_all`.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw(s: &Arc<Solid>, part: &Part, eye: &Eye, style: &Style, (w, h): (u32, u32), over: u32, only: Option<Px>, stop: &Stop) -> Result<Vec<Px>, Not> {
    let card = card::card().ok_or(Not::Here)?;
    let most = card.limits.max_texture_dimension_2d;
    if w == 0 || h == 0 || w * over > most || h * over > most || part.faces.is_empty() {
        return Err(Not::Here);
    }
    if stop.on() {
        return Err(Not::Stopped);
    }
    card.job(|job| {
        let mut kept = lock(&PIPES);
        if kept.as_ref().is_none_or(|p| !std::ptr::eq(p.0.as_ptr(), Arc::as_ptr(&card)) || p.0.strong_count() == 0) {
            *kept = Some((Arc::downgrade(&card), Pipes::new(&card)));
        }
        let pipes = kept.as_mut().and_then(|p| p.1.as_mut()).ok_or(Not::Here)?;
        let m = pipes.mesh(&card, s)?;
        // The fourth: whether it shows, or only hides what is behind it.
        let shows = |i: usize| only.is_none_or(|c| s.tone(i) == c) as u8 as f32;
        let colors: Vec<f32> = s.looks.iter().enumerate().map(|(i, l)| (l.color.filter(|_| style.own_colors).unwrap_or(style.color), shows(i))).flat_map(|(c, k)| [bright(c[0]), bright(c[1]), bright(c[2]), k]).collect();
        let colors = if colors.is_empty() { vec![1.0; 4] } else { colors };
        let device = &card.device;
        let filled = |data: &[u8], usage: wgpu::BufferUsages| {
            let b = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: (data.len() as u64).max(16).next_multiple_of(16), usage: usage | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
            card.queue.write_buffer(&b, 0, data);
            b
        };
        let v = filled(&view(s, part, eye, style, (w, h), over), wgpu::BufferUsages::UNIFORM);
        let looks = filled(floats(&colors), wgpu::BufferUsages::STORAGE);
        let none = filled(&[0; 16], wgpu::BufferUsages::STORAGE);
        let mesh = &pipes.meshes[m];
        fn entry(b: u32, buf: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
            wgpu::BindGroupEntry { binding: b, resource: buf.as_entire_binding() }
        }
        let model = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipes.model_layout,
            entries: &[entry(0, &v), entry(1, &mesh.points), entry(2, &mesh.faces), entry(3, &mesh.normals), entry(4, mesh.tints.as_ref().unwrap_or(&none)), entry(5, &looks)],
        });
        let (model_pipe, finish_pipe, finish_layout) = (pipes.model.clone(), pipes.finish.clone(), pipes.finish_layout.clone());
        let room = pipes.room(&card, (w, h, over));
        let finish = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &finish_layout,
            entries: &[entry(0, &v), wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::TextureView(&room.drawn) }],
        });
        let out = room.out.create_view(&Default::default());
        let mut enc = device.create_command_encoder(&Default::default());
        {
            let clear = wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store };
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &room.drawn, depth_slice: None, resolve_target: None, ops: clear })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &room.deep,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&model_pipe);
            pass.set_bind_group(0, &model, &[]);
            pass.draw(3 * part.faces.start as u32..3 * part.faces.end as u32, 0..1);
        }
        {
            let ops = wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store };
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &out, depth_slice: None, resolve_target: None, ops })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&finish_pipe);
            pass.set_bind_group(0, &finish, &[]);
            pass.draw(0..3, 0..1);
        }
        let line = (4 * w).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: &room.out, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo { buffer: &room.back, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(line), rows_per_image: Some(h) } },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        card.queue.submit([enc.finish()]);
        let slice = room.back.slice(..line as u64 * h as u64);
        let mapped = Arc::new(AtomicBool::new(false));
        let m = mapped.clone();
        slice.map_async(wgpu::MapMode::Read, move |r| m.store(r.is_ok(), Ordering::Relaxed));
        job.wait()?;
        if !mapped.load(Ordering::Relaxed) {
            return Err(Not::Here);
        }
        let mut px = vec![[0u8; 4]; w as usize * h as usize];
        {
            let from = slice.get_mapped_range();
            px.par_chunks_mut(w as usize).zip(from.par_chunks(line as usize)).for_each(|(to, from)| to.as_flattened_mut().copy_from_slice(&from[..4 * w as usize]));
        }
        room.back.unmap();
        #[cfg(test)]
        DREW.fetch_add(1, Ordering::Relaxed);
        Ok(px)
    })
}
