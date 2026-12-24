//! Renderer capture for a half section: a closed transparent box around an
//! opaque piece, cut through its centre, with the filled cut face visible.

use std::fs::File;
use std::io::BufWriter;

use ferrous_bim::camera::{BimCamera, StandardView};
use ferrous_bim::clip::ClipPlane;
use ferrous_bim::headless::BimHarness;
use ferrous_bim::scene::{BimMaterial, BimScene};
use ferrous_bim::transform::LocalOrigin;
use ferrous_core::scene::AlphaMode;
use glam::Vec3;

fn material(base_color: [f32; 4], roughness: f32, metallic: f32, alpha: AlphaMode) -> BimMaterial {
    BimMaterial {
        base_color,
        roughness,
        metallic,
        emissive: 0.0,
        alpha_mode: alpha,
    }
}

fn scene() -> BimScene {
    let mut scene = BimScene::new(LocalOrigin::default());
    let inner = scene.add_material(material(
        [0.16, 0.34, 0.52, 1.0],
        0.55,
        0.1,
        AlphaMode::Opaque,
    ));
    let shell = scene.add_material(material(
        [0.22, 0.55, 0.90, 0.30],
        0.25,
        0.0,
        AlphaMode::Blend,
    ));
    scene
        .add_box_local(1, Vec3::ZERO, Vec3::new(1.0, 1.0, 1.0), inner)
        .unwrap();
    scene
        .add_box_local(2, Vec3::ZERO, Vec3::new(1.8, 1.8, 1.8), shell)
        .unwrap();
    scene
}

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

fn capture(dir: &str, width: u32, height: u32) -> Result<(), String> {
    let mut harness = BimHarness::new(width, height).map_err(|e| format!("headless GPU: {e:?}"))?;
    let mut scene = scene();
    harness
        .renderer
        .set_clip_planes(&[ClipPlane::new(Vec3::new(1.0, 0.0, 0.0), Vec3::ZERO)]);
    let mut camera = BimCamera::new(width as f32 / height as f32);
    camera.set_target(Vec3::new(0.0, 0.0, 0.0));
    camera.set_distance(8.5);
    camera.set_near_far(0.1, 200.0);
    camera.set_standard_view(StandardView::Right);
    camera.orbit(-0.38, 0.30);
    let core = camera.to_core_camera();
    harness.render(&mut scene, &core);
    let mut pixels = Vec::new();
    harness
        .read_pixels_into(&mut pixels)
        .map_err(|e| format!("{e:?}"))?;
    let path = format!("{dir}/corte_{width}x{height}.png");
    write_png(&path, width, height, &pixels)?;
    println!("captured {path}");
    Ok(())
}

fn main() {
    let dir = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "tmp/visor2".to_string());
    capture(&dir, 1600, 900).expect("1600x900 capture");
    capture(&dir, 375, 667).expect("375px capture");
}
