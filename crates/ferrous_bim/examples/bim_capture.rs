//! Renders a BIM test scene headlessly to a PNG for visual review.

use std::fs::File;
use std::io::BufWriter;

use ferrous_bim::clip::ClipPlane;
use ferrous_bim::headless::BimHarness;
use ferrous_bim::scene::{BimMaterial, BimScene};
use ferrous_bim::test_scene::box_scene;
use ferrous_bim::transform::LocalOrigin;
use ferrous_bim::uniforms::BimLighting;
use ferrous_core::scene::Camera;
use glam::Vec3;

const WIDTH: u32 = 960;
const HEIGHT: u32 = 540;

fn write_png(path: &str, width: u32, height: u32, pixels: &[u8]) -> Result<(), String> {
    if let Some(parent) = std::path::Path::new(path).parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("mkdir: {e}"))?;
    }
    let file = File::create(path).map_err(|e| format!("create {path}: {e}"))?;
    let mut enc = png::Encoder::new(BufWriter::new(file), width, height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(pixels).map_err(|e| e.to_string())?;
    Ok(())
}

fn build_scene(box_count: usize) -> (BimScene, f32) {
    let mut scene = BimScene::new(LocalOrigin::default());
    let colors: [[f32; 4]; 4] = [
        [0.72, 0.70, 0.66, 1.0],
        [0.45, 0.52, 0.58, 1.0],
        [0.58, 0.45, 0.36, 1.0],
        [0.30, 0.36, 0.40, 1.0],
    ];
    for base_color in colors {
        scene.add_material(BimMaterial {
            base_color,
            roughness: 0.65,
            metallic: 0.05,
            emissive: 0.0,
            alpha_mode: ferrous_core::scene::AlphaMode::Opaque,
            finish: Default::default(),
        });
    }
    let boxes = box_scene(box_count, 4);
    let side = (boxes.len() as f32).sqrt().ceil();
    let span = side * 2.0;
    for (index, b) in boxes.into_iter().enumerate() {
        scene
            .add_box_world(
                (index + 1) as u64,
                [b.center[0] as f64, b.center[1] as f64, b.center[2] as f64],
                Vec3::from_array(b.half_extents),
                b.material,
            )
            .unwrap();
    }
    let ground = scene.add_material(BimMaterial {
        base_color: [0.22, 0.24, 0.26, 1.0],
        roughness: 0.9,
        metallic: 0.0,
        emissive: 0.0,
        alpha_mode: ferrous_core::scene::AlphaMode::Opaque,
        finish: Default::default(),
    });
    scene
        .add_box_local(
            99_999,
            Vec3::new(0.0, -0.3, 0.0),
            Vec3::new(span * 0.8, 0.3, span * 0.8),
            ground,
        )
        .unwrap();
    (scene, span)
}

fn configure_camera(clip_mode: &str, span: f32) -> Camera {
    let mut camera = Camera::new();
    if clip_mode == "shadows" {
        camera.eye = Vec3::new(span * 0.75, span * 0.65, span * 1.05);
        camera.target = Vec3::new(-1.0, 1.0, -1.0);
    } else if clip_mode.is_empty() {
        camera.eye = Vec3::new(span * 0.75, span * 0.8, span * 1.05);
        camera.target = Vec3::new(0.0, 2.0, 0.0);
    } else {
        camera.target = Vec3::new(-span * 0.20, 1.5, -span * 0.20);
        camera.eye = camera.target + Vec3::new(span * 0.52, span * 0.50, span * 0.70);
    }
    camera.set_fov_degrees(45.0);
    camera.set_near_far(0.5, span * 8.0 + 100.0);
    if let ferrous_core::scene::camera::Projection::Perspective { aspect_ratio, .. } =
        &mut camera.projection
    {
        *aspect_ratio = WIDTH as f32 / HEIGHT as f32;
    }
    camera
}

fn apply_mode(harness: &mut BimHarness, clip_mode: &str) {
    if clip_mode == "single" {
        harness.renderer.set_clip_planes(&[ClipPlane::new(
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
        )]);
    } else if clip_mode == "double" {
        harness.renderer.set_clip_planes(&[
            ClipPlane::new(Vec3::new(1.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0)),
            ClipPlane::new(Vec3::new(0.0, 0.0, 1.0), Vec3::new(0.0, 0.0, 1.0)),
        ]);
    } else if clip_mode == "shadows" {
        harness.renderer.set_lighting(BimLighting {
            to_light: Vec3::new(0.75, 0.55, 0.35).normalize().to_array(),
            intensity: 3.6,
            ..Default::default()
        });
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let out = args
        .get(1)
        .cloned()
        .unwrap_or_else(|| "tmp/bim-3d/step2_meshes.png".to_string());
    let clip_mode = args.get(2).map(String::as_str).unwrap_or("");
    let mut harness = BimHarness::new(WIDTH, HEIGHT).expect("headless GPU");
    apply_mode(&mut harness, clip_mode);
    let box_count = if clip_mode == "shadows" { 36 } else { 500 };
    let (mut scene, span) = build_scene(box_count);
    let camera = configure_camera(clip_mode, span);
    let stats = harness.render(&mut scene, &camera);
    let mut pixels = Vec::new();
    harness.read_pixels_into(&mut pixels).expect("readback");
    write_png(&out, WIDTH, HEIGHT, &pixels).expect("write png");
    println!(
        "captured {out}: draw_calls={} edge_draws={} cap_passes={} shadow_draws={} instances={} triangles={} gpu_bytes={} adapter={}",
        stats.draw_calls,
        stats.edge_draw_calls,
        stats.cap_passes,
        stats.shadow_draw_calls,
        stats.instances_drawn,
        stats.triangles,
        stats.gpu_bytes,
        harness.adapter_name()
    );
}
