//! Measurement rig: fixed camera and a 24-camera tour for the two demo scenes.
//!
//! `bench [--target <rmse>] [--samples <n>] [--tour-samples <n>] [--json <path>]`
//! `bench --reference <formwork|slab> <dir>` (1024 passes, kept outside git)
//!
//! A reference image is a PPM rendered with the full path tracer, without the
//! irradiance atlas. Error is the relative RMSE against that reference on the
//! resolved 8-bit picture: rmse(a,b) / rmse(b,0).

#[path = "../still/scenes.rs"]
mod scenes;

use std::path::{Path, PathBuf};
use std::time::Instant;

use ferrous_pathtracer::{PathTracer, View};
use glam::{vec3, Vec3};
use serde_json::json;

const SIZE: (u32, u32) = (960, 640);
const FLOOR: u8 = 31;
const REF_SAMPLES: u32 = 1024;
const CAMERAS: u32 = 24;

fn device() -> (wgpu::Device, wgpu::Queue) {
    let instance = wgpu::Instance::default();
    let ask = |force| pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions { force_fallback_adapter: force, ..Default::default() }));
    let adapter = ask(false).or_else(|| ask(true)).expect("no GPU adapter");
    println!("adapter: {}", adapter.get_info().name);
    pollster::block_on(adapter.request_device(&Default::default(), None)).expect("device")
}

struct Demo {
    scene: ferrous_pathtracer::PathScene,
    view: View,
    sun: Vec3,
    target: Vec3,
}

fn demo(name: &str) -> Demo {
    let view = |eye, target, fov_x_degrees, lens_radius| View { eye, target, fov_x_degrees, lens_radius };
    let mut scene = if name == "formwork" { scenes::formwork() } else { scenes::slab() };
    let floor = if name == "formwork" { -0.0262 } else { 0.0 };
    scene.on_layer(FLOOR).floor(floor);
    let (view, sun, target) = match name {
        "formwork" => (
            view(vec3(-2.75, 4.05, 2.75), vec3(1.08, 0.74, 0.02), 32.5, 0.004),
            vec3(-0.35, -0.62, 0.80),
            vec3(1.08, 0.74, 0.02),
        ),
        _ => (
            view(vec3(-2.7, 3.85, 2.45), vec3(1.14, 0.76, 0.10), 31.5, 0.004),
            vec3(-0.50, -0.45, 0.80),
            vec3(1.14, 0.76, 0.10),
        ),
    };
    Demo { scene, view, sun, target }
}

fn tour_view(base: &View, target: Vec3, i: u32) -> View {
    let t = i as f32 / CAMERAS as f32 * std::f32::consts::TAU;
    let distance = 5.2 + 0.9 * (2.0 * t).sin();
    let tilt = 0.52 + 0.22 * (3.0 * t).cos();
    let eye = target + vec3(distance * tilt.cos() * t.cos(), distance * tilt.cos() * t.sin(), distance * tilt.sin());
    View { eye, target, fov_x_degrees: base.fov_x_degrees, lens_radius: base.lens_radius }
}

fn reference_path(dir: &Path, scene: &str) -> PathBuf {
    dir.join(format!("{scene}_fixed_{REF_SAMPLES}.ppm"))
}

fn read_rgba(device: &wgpu::Device, queue: &wgpu::Queue, tracer: &PathTracer, size: (u32, u32), format: wgpu::TextureFormat) -> Vec<u8> {
    let (w, h) = size;
    let extent = wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("bench readback"),
        size: extent,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let row = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("bench pixels"),
        size: u64::from(row) * u64::from(h),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    tracer.resolve(device, &mut encoder, &texture.create_view(&Default::default()));
    let layout = wgpu::ImageDataLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) };
    encoder.copy_texture_to_buffer(texture.as_image_copy(), wgpu::ImageCopyBuffer { buffer: &buffer, layout }, extent);
    queue.submit([encoder.finish()]);
    buffer.slice(..).map_async(wgpu::MapMode::Read, |r| r.expect("read back"));
    device.poll(wgpu::Maintain::Wait);
    let data = buffer.slice(..).get_mapped_range();
    data.chunks(row as usize).flat_map(|line| line[..(w * 4) as usize].to_vec()).collect()
}

fn ppm_bytes(rgba: &[u8]) -> Vec<u8> {
    let mut out = format!("P6\n{} {}\n255\n", SIZE.0, SIZE.1).into_bytes();
    out.extend(rgba.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]));
    out
}

fn parse_ppm(data: &[u8]) -> Vec<u8> {
    let mut fields = Vec::new();
    let mut at = 0;
    while fields.len() < 4 {
        while data[at].is_ascii_whitespace() {
            at += 1;
        }
        if data[at] == b'#' {
            while data[at] != b'\n' {
                at += 1;
            }
            continue;
        }
        let start = at;
        while !data[at].is_ascii_whitespace() {
            at += 1;
        }
        fields.push(String::from_utf8_lossy(&data[start..at]).to_string());
    }
    at += 1;
    let (w, h): (u32, u32) = (fields[1].parse().unwrap(), fields[2].parse().unwrap());
    assert_eq!((w, h), SIZE, "reference size does not match");
    let rgb = &data[at..at + (w * h * 3) as usize];
    rgb.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect()
}

fn relative_rmse(a: &[u8], b: &[u8]) -> f32 {
    let mut err = 0.0_f64;
    let mut ref2 = 0.0_f64;
    let mut n = 0.0_f64;
    for (pa, pb) in a.chunks_exact(4).zip(b.chunks_exact(4)) {
        for c in 0..3 {
            let x = f64::from(pa[c]) / 255.0;
            let y = f64::from(pb[c]) / 255.0;
            err += (x - y) * (x - y);
            ref2 += y * y;
            n += 1.0;
        }
    }
    ((err / n).sqrt() / ((ref2 / n).sqrt()).max(1e-6)) as f32
}

fn make_reference(name: &str, dir: &Path) {
    let d = demo(name);
    let (device, queue) = device();
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut tracer = PathTracer::new(&device, &queue, &d.scene, d.view, SIZE, format);
    tracer.look.sun_direction = d.sun;
    tracer.quality.samples = REF_SAMPLES;
    tracer.quality.tile = 128;
    tracer.set_atlas(false);
    let mut warm = device.create_command_encoder(&Default::default());
    tracer.advance(&device, &mut warm, 1);
    queue.submit([warm.finish()]);
    device.poll(wgpu::Maintain::Wait);
    let start = Instant::now();
    while !tracer.progress().finished {
        let mut encoder = device.create_command_encoder(&Default::default());
        tracer.advance(&device, &mut encoder, tracer.tiles_per_sample());
        queue.submit([encoder.finish()]);
        device.poll(wgpu::Maintain::Wait);
    }
    std::fs::create_dir_all(dir).expect("reference dir");
    let rgba = read_rgba(&device, &queue, &tracer, SIZE, format);
    std::fs::write(reference_path(dir, name), ppm_bytes(&rgba)).expect("reference");
    println!("{name}: {} samples in {:.1} s", REF_SAMPLES, start.elapsed().as_secs_f32());
}

fn run_scene(name: &str, ref_dir: &Path, target: f32, max_samples: u32, tour_samples: u32) -> serde_json::Value {
    let d = demo(name);
    let (device, queue) = device();
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut tracer = PathTracer::new(&device, &queue, &d.scene, d.view, SIZE, format);
    tracer.look.sun_direction = d.sun;
    tracer.quality.tile = 128;
    tracer.quality.bounces = 6;
    tracer.quality.samples = max_samples;
    let mut warm = device.create_command_encoder(&Default::default());
    tracer.advance(&device, &mut warm, 1);
    queue.submit([warm.finish()]);
    device.poll(wgpu::Maintain::Wait);

    let reference = std::fs::read(reference_path(ref_dir, name)).ok().map(|d| parse_ppm(&d));
    let mut render_ms = 0.0_f64;
    let mut passes = 0u32;
    let mut ms_to_target = None;
    let mut passes_to_target = None;
    let mut final_rmse = None;
    let target_pass = (target * max_samples as f32) as u32;
    let _ = target_pass;
    let mut check_at = 1u32;
    while passes < max_samples {
        let t0 = Instant::now();
        let mut encoder = device.create_command_encoder(&Default::default());
        tracer.advance(&device, &mut encoder, tracer.tiles_per_sample());
        queue.submit([encoder.finish()]);
        device.poll(wgpu::Maintain::Wait);
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        render_ms += ms;
        passes += 1;
        let has_ref = reference.is_some();
        let checkpoint = passes == check_at || passes == max_samples || passes == 1 || passes == 2 || passes == 4;
        if has_ref && checkpoint {
            let rgba = read_rgba(&device, &queue, &tracer, SIZE, format);
            let rmse = relative_rmse(&rgba, reference.as_ref().unwrap());
            final_rmse = Some(rmse);
            if ms_to_target.is_none() && rmse <= target {
                ms_to_target = Some(render_ms);
                passes_to_target = Some(passes);
            }
        }
        if passes >= check_at {
            check_at = check_at.saturating_mul(2);
        }
    }
    if let Some(reference) = &reference {
        let rgba = read_rgba(&device, &queue, &tracer, SIZE, format);
        let rmse = relative_rmse(&rgba, reference);
        final_rmse = Some(rmse);
        if ms_to_target.is_none() && rmse <= target {
            ms_to_target = Some(render_ms);
            passes_to_target = Some(passes);
        }
    }

    let tour_start = Instant::now();
    for i in 0..CAMERAS {
        tracer.set_view(tour_view(&d.view, d.target, i));
        for _ in 0..tour_samples {
            let mut encoder = device.create_command_encoder(&Default::default());
            tracer.advance(&device, &mut encoder, tracer.tiles_per_sample());
            queue.submit([encoder.finish()]);
            device.poll(wgpu::Maintain::Wait);
        }
    }
    let tour_ms = tour_start.elapsed().as_secs_f64() * 1000.0;

    let rays_per_pixel = (tracer.quality.bounces * 2) as f32;
    json!({
        "scene": name,
        "mode": "full",
        "resolution": [SIZE.0, SIZE.1],
        "fixed": {
            "samples": max_samples,
            "ms_per_pass": render_ms / f64::from(max_samples),
            "ms_to_target": ms_to_target,
            "passes_to_target": passes_to_target,
            "target_relative_rmse": target,
            "final_relative_rmse": final_rmse,
            "reference": reference.is_some(),
        },
        "tour": {
            "views": CAMERAS,
            "samples_per_view": tour_samples,
            "ms_total": tour_ms,
            "ms_per_view": tour_ms / f64::from(CAMERAS),
        },
        "rays_per_pixel": rays_per_pixel,
        "gpu_memory_bytes": tracer.memory_bytes(),
    })
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |name: &str| args.iter().position(|a| a == name);
    let value = |name: &str, default: &str| -> String {
        flag(name).and_then(|i| args.get(i + 1)).cloned().unwrap_or_else(|| default.to_string())
    };
    let dir = PathBuf::from(std::env::var("FERROUS_REF_DIR").unwrap_or_else(|_| "/opt/softwaremaker/ci/ferrous-ref".to_string()));
    if let Some(i) = flag("--reference") {
        let name = args.get(i + 1).expect("scene").clone();
        let out = args.get(i + 2).map(PathBuf::from).unwrap_or(dir);
        make_reference(&name, &out);
        return;
    }
    let target: f32 = value("--target", "0.04").parse().expect("target");
    let samples: u32 = value("--samples", "16").parse().expect("samples");
    let tour_samples: u32 = value("--tour-samples", "1").parse().expect("tour samples");
    let scenes: Vec<String> = match value("--scene", "all").as_str() {
        "formwork" => vec!["formwork".into()],
        "slab" => vec!["slab".into()],
        _ => vec!["formwork".into(), "slab".into()],
    };
    let results: Vec<_> = scenes.iter().map(|name| run_scene(name, &dir, target, samples, tour_samples)).collect();
    let out = json!({ "results": results });
    let text = serde_json::to_string_pretty(&out).expect("json");
    if let Some(i) = flag("--json") {
        if let Some(path) = args.get(i + 1) {
            std::fs::write(path, &text).expect("write json");
        }
    }
    println!("{text}");
}
