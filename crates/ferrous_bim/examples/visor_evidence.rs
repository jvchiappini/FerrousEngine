//! Generates the visual evidence captures for the BIM viewer stage 1:
//! boxes with/without MSAA, an opaque piece inside a transparent cut shell,
//! and a tube swept through three bends.

use std::fs::File;
use std::io::BufWriter;
use std::time::{Duration, Instant};

use ferrous_bim::camera::{BimCamera, StandardView};
use ferrous_bim::clip::ClipPlane;
use ferrous_bim::geometry::BimMesh;
use ferrous_bim::headless::BimHarness;
use ferrous_bim::scene::{BimMaterial, BimScene};
use ferrous_bim::test_scene::box_scene;
use ferrous_bim::transform::LocalOrigin;
use ferrous_core::scene::AlphaMode;
use ferrous_core::scene::Camera;
use ferrous_core::sweep::TubeParams;
use glam::{Quat, Vec2, Vec3};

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

fn save(harness: &BimHarness, path: &str) {
    let mut pixels = Vec::new();
    harness.read_pixels_into(&mut pixels).expect("readback");
    write_png(path, &pixels).expect("write png");
    println!("captured {path}");
}

fn material(base_color: [f32; 4], roughness: f32, metallic: f32, alpha: AlphaMode) -> BimMaterial {
    BimMaterial {
        base_color,
        roughness,
        metallic,
        emissive: 0.0,
        alpha_mode: alpha,
        finish: Default::default(),
    }
}

fn boxes_scene() -> (BimScene, Camera) {
    let mut scene = BimScene::new(LocalOrigin::default());
    let colors: [[f32; 4]; 4] = [
        [0.72, 0.70, 0.66, 1.0],
        [0.45, 0.52, 0.58, 1.0],
        [0.58, 0.45, 0.36, 1.0],
        [0.30, 0.36, 0.40, 1.0],
    ];
    for c in colors {
        scene.add_material(material(c, 0.65, 0.05, AlphaMode::Opaque));
    }
    let boxes = box_scene(400, 4);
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
    let ground = scene.add_material(material(
        [0.22, 0.24, 0.26, 1.0],
        0.9,
        0.0,
        AlphaMode::Opaque,
    ));
    scene
        .add_box_local(
            99_999,
            Vec3::new(0.0, -0.3, 0.0),
            Vec3::new(span * 0.8, 0.3, span * 0.8),
            ground,
        )
        .unwrap();
    let mut camera = Camera::new();
    camera.eye = Vec3::new(span * 0.75, span * 0.8, span * 1.05);
    camera.target = Vec3::new(0.0, 2.0, 0.0);
    camera.set_fov_degrees(45.0);
    camera.set_near_far(0.5, span * 8.0 + 100.0);
    if let ferrous_core::scene::camera::Projection::Perspective { aspect_ratio, .. } =
        &mut camera.projection
    {
        *aspect_ratio = WIDTH as f32 / HEIGHT as f32;
    }
    (scene, camera)
}

fn transparent_cut_scene() -> (BimScene, BimCamera, u64) {
    let mut scene = BimScene::new(LocalOrigin::default());
    let inner = scene.add_material(material(
        [0.78, 0.24, 0.16, 1.0],
        0.55,
        0.1,
        AlphaMode::Opaque,
    ));
    let shell = scene.add_material(material(
        [0.20, 0.52, 0.92, 0.32],
        0.25,
        0.0,
        AlphaMode::Blend,
    ));
    scene
        .add_box_local(1, Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.7, 0.7, 0.7), inner)
        .unwrap();
    scene
        .add_box_local(2, Vec3::new(0.0, 1.0, 0.0), Vec3::new(1.7, 1.7, 1.7), shell)
        .unwrap();
    let mut camera = BimCamera::new(WIDTH as f32 / HEIGHT as f32);
    camera.set_target(Vec3::new(0.0, 1.0, 0.0));
    camera.set_distance(8.5);
    camera.set_near_far(0.1, 100.0);
    camera.set_standard_view(StandardView::Right);
    camera.orbit(0.55, 0.28);
    (scene, camera, 1)
}

fn tube_scene() -> (BimScene, BimCamera) {
    let mut scene = BimScene::new(LocalOrigin::default());
    let steel = scene.add_material(material(
        [0.62, 0.64, 0.68, 1.0],
        0.28,
        0.85,
        AlphaMode::Opaque,
    ));
    let points = [
        Vec3::new(-3.2, 0.2, -2.0),
        Vec3::new(1.0, 0.2, -2.0),
        Vec3::new(1.0, 0.2, 1.2),
        Vec3::new(-1.2, 1.1, 1.2),
        Vec3::new(-3.2, 1.1, 1.2),
    ];
    let params = TubeParams {
        radius: 0.16,
        bend_radius: 0.55,
        radial_segments: 32,
        bend_segments: 10,
        caps: true,
    };
    let mesh = scene.add_mesh(BimMesh::tube(&points, &params));
    scene
        .add_element(1, mesh, [0.0, 0.0, 0.0], Vec3::ONE, Quat::IDENTITY, steel)
        .unwrap();
    let mut camera = BimCamera::new(WIDTH as f32 / HEIGHT as f32);
    camera.set_target(Vec3::new(-1.1, 0.55, -0.3));
    camera.set_distance(8.8);
    camera.set_near_far(0.1, 100.0);
    camera.set_standard_view(StandardView::Iso);
    camera.orbit(0.35, 0.22);
    (scene, camera)
}

fn poll_pick(harness: &mut BimHarness, scene: &BimScene) -> Option<u64> {
    let start = Instant::now();
    loop {
        match harness.renderer.poll_pick(scene) {
            Some(Ok(id)) => return id,
            Some(Err(err)) => panic!("pick failed: {err}"),
            None if start.elapsed() > Duration::from_secs(5) => panic!("pick timed out"),
            None => std::thread::sleep(Duration::from_millis(1)),
        }
    }
}

fn main() {
    let dir = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "tmp/visor".to_string());
    let mut harness = BimHarness::new(WIDTH, HEIGHT).expect("headless GPU");

    let (mut boxes, camera) = boxes_scene();
    harness.renderer.set_msaa_samples(4);
    harness.render(&mut boxes, &camera);
    save(&harness, &format!("{dir}/boxes_msaa4.png"));
    harness.renderer.set_msaa_samples(1);
    harness.render(&mut boxes, &camera);
    save(&harness, &format!("{dir}/boxes_no_msaa.png"));
    harness.renderer.set_msaa_samples(4);

    harness.renderer.clear_clip_planes();
    harness.renderer.set_selected(None);
    let (mut transparent, cam, inner_id) = transparent_cut_scene();
    harness
        .renderer
        .set_clip_planes(&[ClipPlane::new(Vec3::X, Vec3::new(0.25, 0.0, 0.0))]);
    let core = cam.to_core_camera();
    harness.render(&mut transparent, &core);
    let viewport = Vec2::new(WIDTH as f32, HEIGHT as f32);
    let px = cam
        .project_pixel(Vec3::new(-0.25, 1.0, -0.7), viewport)
        .expect("project inner");
    harness
        .renderer
        .request_pick(px.x as u32, px.y as u32)
        .expect("pick request");
    let picked = poll_pick(&mut harness, &transparent);
    assert_eq!(
        picked,
        Some(inner_id),
        "opaque piece picked through transparent shell"
    );
    save(&harness, &format!("{dir}/transparent_cut.png"));

    harness.renderer.clear_clip_planes();
    let (mut tube, cam) = tube_scene();
    let core = cam.to_core_camera();
    harness.render(&mut tube, &core);
    save(&harness, &format!("{dir}/tube_three_bends.png"));
    println!("done: picked opaque piece id {picked:?} through transparent shell");
}
