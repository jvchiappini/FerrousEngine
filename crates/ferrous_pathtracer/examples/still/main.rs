//! Renders one demo picture without a window and writes a PPM.
//!
//! `still <formwork|detail|slab|below> <width> <height> <samples> <out.ppm>`

mod scenes;

use std::time::Instant;

use ferrous_pathtracer::{PathTracer, View};
use glam::vec3;

/// Above every layer of the pieces.
const FLOOR: u8 = 31;

fn device() -> (wgpu::Device, wgpu::Queue) {
    let instance = wgpu::Instance::default();
    let ask = |force| pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions { force_fallback_adapter: force, ..Default::default() }));
    let adapter = ask(false).or_else(|| ask(true)).expect("no GPU adapter");
    println!("adapter: {}", adapter.get_info().name);
    pollster::block_on(adapter.request_device(&Default::default(), None)).expect("device")
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let number = |i: usize| args[i].parse::<u32>().expect("number");
    let (name, size, samples) = (args[1].as_str(), (number(2), number(3)), number(4));
    let view = |eye, target, fov_x_degrees, lens_radius| View { eye, target, fov_x_degrees, lens_radius };
    let (mut scene, view, sun, floor) = match name {
        "formwork" => (scenes::formwork(), view(vec3(-2.75, 4.05, 2.75), vec3(1.08, 0.74, 0.02), 32.5, 0.004), vec3(-0.35, -0.62, 0.80), Some(-0.0262)),
        "detail" => (scenes::formwork(), view(vec3(-0.55, 2.55, 1.15), vec3(0.62, 1.42, 0.08), 35.0, 0.006), vec3(-0.35, -0.62, 0.80), Some(-0.0262)),
        "slab" => (scenes::slab(), view(vec3(-2.7, 3.85, 2.45), vec3(1.14, 0.76, 0.10), 31.5, 0.004), vec3(-0.50, -0.45, 0.80), Some(0.0)),
        _ => (scenes::slab(), view(vec3(-2.9, 3.35, -1.35), vec3(1.08, 0.80, 0.16), 29.5, 0.0), vec3(-0.75, 0.50, -0.22), None),
    };
    if let Some(z) = floor {
        scene.on_layer(FLOOR).floor(z);
    }
    let (device, queue) = device();
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut tracer = PathTracer::new(&device, &queue, &scene, view, size, format);
    tracer.look.sun_direction = sun;
    tracer.quality.samples = samples;
    tracer.quality.tile = 128;
    // The first tile compiles the shaders; it is not part of the timing.
    let mut warm = device.create_command_encoder(&Default::default());
    tracer.advance(&device, &mut warm, 1);
    queue.submit([warm.finish()]);
    device.poll(wgpu::Maintain::Wait);
    let start = Instant::now();
    while !tracer.progress().finished {
        let mut encoder = device.create_command_encoder(&Default::default());
        tracer.advance(&device, &mut encoder, 8);
        queue.submit([encoder.finish()]);
        device.poll(wgpu::Maintain::Wait);
    }
    println!("{} shapes, {} samples: {:.1} s", scene.len(), samples, start.elapsed().as_secs_f32());
    save(&device, &queue, &tracer, size, &args[5]);
}

fn save(device: &wgpu::Device, queue: &wgpu::Queue, tracer: &PathTracer, (w, h): (u32, u32), path: &str) {
    let extent = wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: extent,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let row = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: (row * h) as u64, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
    let mut encoder = device.create_command_encoder(&Default::default());
    tracer.resolve(device, &mut encoder, &texture.create_view(&Default::default()));
    let layout = wgpu::ImageDataLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None };
    encoder.copy_texture_to_buffer(texture.as_image_copy(), wgpu::ImageCopyBuffer { buffer: &buffer, layout }, extent);
    queue.submit([encoder.finish()]);
    buffer.slice(..).map_async(wgpu::MapMode::Read, |r| r.expect("read back"));
    device.poll(wgpu::Maintain::Wait);
    let data = buffer.slice(..).get_mapped_range();
    let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
    for line in data.chunks(row as usize) {
        out.extend(line[..(w * 4) as usize].chunks(4).flat_map(|p| [p[0], p[1], p[2]]));
    }
    std::fs::write(path, out).expect("write picture");
}
