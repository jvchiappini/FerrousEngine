//! Step 6: verifies the 3D id buffer with non-blocking readback and renders
//! hovered/selected highlights.

use std::fs::File;
use std::io::BufWriter;
use std::time::{Duration, Instant};

use ferrous_bim::camera::BimCamera;
use ferrous_bim::headless::BimHarness;
use ferrous_bim::scene::{BimMaterial, BimScene};
use ferrous_bim::test_scene::box_scene;
use ferrous_bim::transform::LocalOrigin;
use glam::{Vec2, Vec3};

const WIDTH: u32 = 960;
const HEIGHT: u32 = 540;

fn write_png(path: &str, pixels: &[u8]) -> Result<(), String> {
    if let Some(parent) = std::path::Path::new(path).parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("mkdir: {e}"))?;
    }
    let file = File::create(path).map_err(|e| format!("create {path}: {e}"))?;
    let mut enc = png::Encoder::new(BufWriter::new(file), WIDTH, HEIGHT);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(pixels).map_err(|e| e.to_string())?;
    Ok(())
}

fn poll_pick(harness: &mut BimHarness, scene: &BimScene) -> Option<u64> {
    let start = Instant::now();
    loop {
        match harness.renderer.poll_pick(scene) {
            Some(Ok(id)) => return id,
            Some(Err(err)) => panic!("pick failed: {err}"),
            None if start.elapsed() > Duration::from_secs(5) => {
                panic!("pick readback timed out")
            }
            None => std::thread::sleep(Duration::from_millis(1)),
        }
    }
}

fn build_scene() -> (BimScene, f32) {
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
    let boxes = box_scene(500, 4);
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

fn main() {
    let out = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "tmp/bim-3d/step6_selection.png".to_string());
    let mut harness = BimHarness::new(WIDTH, HEIGHT).expect("headless GPU");
    let (mut scene, _span) = build_scene();
    let mut camera = BimCamera::new(WIDTH as f32 / HEIGHT as f32);
    let (min, max) = scene.local_bounds().unwrap();
    camera.frame_box(min, max);
    camera.orbit(0.35, 0.12);
    let core_camera = camera.to_core_camera();
    let _ = harness.render(&mut scene, &core_camera);

    let viewport = Vec2::new(WIDTH as f32, HEIGHT as f32);
    let target = scene.element(500).unwrap();
    let top = Vec3::new(
        target.world_center[0] as f32,
        target.world_center[1] as f32 + target.scale.y,
        target.world_center[2] as f32,
    );
    let pixel = camera.project_pixel(top, viewport).expect("box on screen");
    harness
        .renderer
        .request_pick(pixel.x as u32, pixel.y as u32)
        .expect("pick request");
    let picked = poll_pick(&mut harness, &scene);
    println!("picked at ({:.1},{:.1}) -> {picked:?}", pixel.x, pixel.y);
    assert_eq!(picked, Some(500), "id buffer must return element 500");

    harness
        .renderer
        .request_pick(2, 2)
        .expect("background pick");
    let background = poll_pick(&mut harness, &scene);
    println!("background pick -> {background:?}");
    assert_eq!(background, None);

    harness.renderer.set_selected(picked);
    harness.renderer.set_hovered(Some(499));
    let stats = harness.render(&mut scene, &core_camera);
    let mut pixels = Vec::new();
    harness.read_pixels_into(&mut pixels).expect("readback");
    write_png(&out, &pixels).expect("write png");
    println!(
        "captured {out}: id_draw_calls={} selected={:?} hovered={:?} gpu_bytes={}",
        stats.id_draw_calls,
        harness.renderer.selected(),
        harness.renderer.hovered(),
        stats.gpu_bytes
    );
}
