//! Drives the progressive picture: tiles, running average, cleaning, grading.

use bytemuck::{Pod, Zeroable};
use glam::{Vec3, Vec4};
use wgpu::util::DeviceExt;

use crate::scene::{Layers, PathScene};
use crate::targets::{self, draw, pipeline, texture_entry, uniform_entry, Targets, AUX, COLOR};
use crate::View;

const SCENE_WIDTH: u32 = 1024;
const CLEAN_PASSES: i32 = 4;

/// Light and grading of the picture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    pub sun_direction: Vec3,
    /// Apparent radius of the sun in radians: larger is softer.
    pub sun_radius: f32,
    pub sun_color: Vec3,
    pub background: f32,
    pub sky_level: f32,
    pub softbox_level: f32,
    /// 0..1, how much darker the light coming from below is.
    pub under_shade: f32,
    pub exposure: f32,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            sun_direction: glam::vec3(-0.35, -0.62, 0.80),
            sun_radius: 0.045,
            sun_color: glam::vec3(3.456, 3.204, 2.808),
            background: 2.6,
            sky_level: 0.62,
            softbox_level: 0.75,
            under_shade: 0.62,
            exposure: 0.80,
        }
    }
}

/// How much work the picture takes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Quality {
    pub samples: u32,
    pub bounces: u32,
    /// Side of a tile in pixels: small tiles keep the page responsive.
    pub tile: u32,
    /// Strength of the cleaning, faded as samples arrive; 0 turns it off.
    pub clean: f32,
}

impl Default for Quality {
    fn default() -> Self {
        Self { samples: 256, bounces: 6, tile: 256, clean: 0.55 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    /// Complete samples per pixel so far.
    pub samples: u32,
    pub finished: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Frame {
    eye: [f32; 4],
    forward: [f32; 4],
    right: [f32; 4],
    up: [f32; 4],
    sun_dir: [f32; 4],
    sun_color: [f32; 4],
    sky: [f32; 4],
    lens: [f32; 4],
    counts: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Resolve {
    step: i32,
    strength: f32,
    exposure: f32,
    encode_srgb: f32,
}

/// WGSL of the tracing and of the finishing passes.
pub fn shader_sources() -> [String; 2] {
    let trace = concat!(include_str!("shaders/common.wgsl"), include_str!("shaders/geometry.wgsl"), include_str!("shaders/materials.wgsl"), include_str!("shaders/trace.wgsl"));
    [trace.to_owned(), include_str!("shaders/resolve.wgsl").to_owned()]
}

struct Pipelines {
    trace: wgpu::RenderPipeline,
    split: wgpu::RenderPipeline,
    clean: wgpu::RenderPipeline,
    grade: wgpu::RenderPipeline,
    scene: wgpu::BindGroupLayout,
    previous: wgpu::BindGroupLayout,
    finish: wgpu::BindGroupLayout,
}

impl Pipelines {
    fn new(device: &wgpu::Device, output: wgpu::TextureFormat) -> Self {
        let layout = |label, entries: &[wgpu::BindGroupLayoutEntry]| device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(label), entries });
        let scene = layout("pt scene", &[uniform_entry(), texture_entry(1)]);
        let previous = layout("pt previous", &[0, 1, 2].map(texture_entry));
        let finish = layout("pt finish", &[uniform_entry(), texture_entry(1), texture_entry(2), texture_entry(3)]);
        let [trace, resolve] = shader_sources().map(|code| device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("path tracer"), source: wgpu::ShaderSource::Wgsl(code.into()) }));
        Self {
            trace: pipeline(device, &trace, "fs_trace", &[&scene, &previous], &[COLOR, AUX, AUX]),
            split: pipeline(device, &resolve, "fs_split", &[&finish], &[AUX]),
            clean: pipeline(device, &resolve, "fs_clean", &[&finish], &[AUX]),
            grade: pipeline(device, &resolve, "fs_grade", &[&finish], &[output]),
            scene,
            previous,
            finish,
        }
    }
}

pub struct PathTracer {
    pipelines: Pipelines,
    targets: Targets,
    scene_view: wgpu::TextureView,
    scene_counts: [u32; 2],
    scene_texels: u32,
    output: wgpu::TextureFormat,
    pub look: Look,
    pub quality: Quality,
    view: View,
    sample: u32,
    tile: u32,
}

impl PathTracer {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, scene: &PathScene, view: View, size: (u32, u32), output: wgpu::TextureFormat) -> Self {
        let (scene_view, scene_counts, scene_texels) = upload(device, queue, scene, Layers::ALL);
        let size = (size.0.max(1), size.1.max(1));
        Self {
            pipelines: Pipelines::new(device, output),
            targets: Targets::new(device, size),
            scene_view,
            scene_counts,
            scene_texels,
            output,
            look: Look::default(),
            quality: Quality::default(),
            view,
            sample: 0,
            tile: 0,
        }
    }

    /// Changes the piece or which of its layers are seen.
    pub fn set_scene(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, scene: &PathScene, visible: Layers) {
        (self.scene_view, self.scene_counts, self.scene_texels) = upload(device, queue, scene, visible);
        self.restart();
    }

    /// GPU bytes used by the picture targets and the packed scene.
    pub fn memory_bytes(&self) -> u64 {
        let pixels = u64::from(self.targets.size.0) * u64::from(self.targets.size.1);
        pixels * 80 + u64::from(self.scene_texels) * 16
    }

    pub fn set_view(&mut self, view: View) {
        if view != self.view {
            self.view = view;
            self.restart();
        }
    }

    pub fn resize(&mut self, device: &wgpu::Device, size: (u32, u32)) {
        let size = (size.0.max(1), size.1.max(1));
        if size != self.targets.size {
            self.targets = Targets::new(device, size);
            self.restart();
        }
    }

    /// Forgets the picture, for instance after changing `look`.
    pub fn restart(&mut self) {
        self.sample = 0;
        self.tile = 0;
    }

    pub fn progress(&self) -> Progress {
        Progress { samples: self.sample, finished: self.sample >= self.quality.samples }
    }

    fn grid(&self) -> (u32, u32) {
        let side = self.quality.tile.max(16);
        (self.targets.size.0.div_ceil(side), self.targets.size.1.div_ceil(side))
    }

    pub fn tiles_per_sample(&self) -> u32 {
        let (x, y) = self.grid();
        x * y
    }

    /// Records up to `tiles` tiles. The host raises or lowers `tiles` with the
    /// time a frame takes; once finished this records nothing.
    pub fn advance(&mut self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, tiles: u32) -> Progress {
        let (columns, rows) = self.grid();
        let side = self.quality.tile.max(16);
        let mut left = tiles.max(1);
        while left > 0 && !self.progress().finished {
            let count = left.min(columns * rows - self.tile);
            let scene = self.scene_group(device);
            let odd = (self.sample % 2) as usize;
            let views = &self.targets.averages[odd].views;
            let previous = group(device, &self.pipelines.previous, None, &self.targets.averages[1 - odd].views.each_ref());
            for tile in self.tile..self.tile + count {
                let (x, y) = (tile % columns * side, tile / columns * side);
                let area = [x, y, side.min(self.targets.size.0 - x), side.min(self.targets.size.1 - y)];
                draw(encoder, &self.pipelines.trace, &[&scene, &previous], &views.each_ref(), area, wgpu::LoadOp::Load);
            }
            left -= count;
            self.tile += count;
            if self.tile == columns * rows {
                self.tile = 0;
                self.sample += 1;
            }
        }
        self.progress()
    }

    /// Writes the current picture, cleaned and graded, into `output`.
    pub fn resolve(&self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, output: &wgpu::TextureView) {
        if self.sample == 0 {
            return;
        }
        let average = &self.targets.averages[((self.sample - 1) % 2) as usize].views;
        let area = [0, 0, self.targets.size.0, self.targets.size.1];
        let clear = wgpu::LoadOp::Clear(wgpu::Color::BLACK);
        // Fewer samples need more cleaning; a finished picture keeps its grain of detail.
        let strength = self.quality.clean * (16.0 / self.sample as f32).sqrt().min(1.0);
        let finish = |step: i32, source: &wgpu::TextureView| {
            let params = Resolve { step, strength: strength.max(1e-4), exposure: self.look.exposure, encode_srgb: if self.output.is_srgb() { 0.0 } else { 1.0 } };
            group(device, &self.pipelines.finish, Some(bytemuck::bytes_of(&params)), &[source, &average[1], &average[2]])
        };
        let clean = &self.targets.clean;
        draw(encoder, &self.pipelines.split, &[&finish(1, &average[0])], &[&clean[0]], area, clear);
        let passes = if self.quality.clean > 0.0 { CLEAN_PASSES } else { 0 };
        for i in 0..passes {
            let (from, to) = ((i % 2) as usize, ((i + 1) % 2) as usize);
            draw(encoder, &self.pipelines.clean, &[&finish(1 << i, &clean[from])], &[&clean[to]], area, clear);
        }
        draw(encoder, &self.pipelines.grade, &[&finish(1, &clean[(passes % 2) as usize])], &[output], area, clear);
    }

    fn scene_group(&self, device: &wgpu::Device) -> wgpu::BindGroup {
        let (w, h) = (self.targets.size.0 as f32, self.targets.size.1 as f32);
        let [forward, right, up] = self.view.axes();
        let look = &self.look;
        let with = |v: Vec3, w: f32| v.extend(w).to_array();
        let frame = Frame {
            eye: with(self.view.eye, (self.view.fov_x_degrees.to_radians() / 2.0).tan()),
            forward: with(forward, h / w),
            right: with(right, w),
            up: with(up, h),
            sun_dir: with(look.sun_direction.normalize_or(Vec3::Z), look.sun_radius),
            sun_color: with(look.sun_color, look.background),
            sky: Vec4::new(look.sky_level, look.softbox_level, look.under_shade, 0.0).to_array(),
            lens: [self.view.lens_radius, self.view.eye.distance(self.view.target), 0.0, 0.0],
            counts: [self.sample, self.quality.bounces, self.scene_counts[0], self.scene_counts[1]],
        };
        group(device, &self.pipelines.scene, Some(bytemuck::bytes_of(&frame)), &[&self.scene_view])
    }
}

/// Bind group with an optional uniform at 0 followed by the textures.
fn group(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, uniform: Option<&[u8]>, views: &[&wgpu::TextureView]) -> wgpu::BindGroup {
    let buffer = uniform.map(|contents| device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("pt uniform"), contents, usage: wgpu::BufferUsages::UNIFORM }));
    let mut entries: Vec<_> = buffer.iter().map(|b| wgpu::BindGroupEntry { binding: 0, resource: b.as_entire_binding() }).collect();
    let first = entries.len() as u32;
    entries.extend(views.iter().enumerate().map(|(i, v)| wgpu::BindGroupEntry { binding: first + i as u32, resource: wgpu::BindingResource::TextureView(v) }));
    device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("pt group"), layout, entries: &entries })
}

fn upload(device: &wgpu::Device, queue: &wgpu::Queue, scene: &PathScene, visible: Layers) -> (wgpu::TextureView, [u32; 2], u32) {
    let packed = scene.pack(visible);
    let rows = (packed.texels.len() as u32).div_ceil(SCENE_WIDTH).max(1);
    let mut texels = packed.texels;
    texels.resize((SCENE_WIDTH * rows) as usize, [0.0; 4]);
    let texture = targets::texture(device, "pt scene", (SCENE_WIDTH, rows), COLOR, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST);
    queue.write_texture(
        texture.as_image_copy(),
        bytemuck::cast_slice(&texels),
        wgpu::ImageDataLayout { offset: 0, bytes_per_row: Some(SCENE_WIDTH * 16), rows_per_image: Some(rows) },
        texture.size(),
    );
    (texture.create_view(&Default::default()), [packed.node_count, packed.first_prim], SCENE_WIDTH * rows)
}
