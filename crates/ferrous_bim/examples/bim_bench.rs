//! Step 2 benchmark: the BIM path with the same 5 000 / 20 000 box scene.
//!
//! Reports CPU ms/frame, draw calls, GPU bytes, steady-state upload bytes and
//! the bytes uploaded when one element changes (expected: one 128-byte slot).

use std::time::Instant;

use ferrous_bim::headless::BimHarness;
use ferrous_bim::scene::{BimMaterial, BimScene};
use ferrous_bim::test_scene::box_scene;
use ferrous_bim::transform::LocalOrigin;
use ferrous_core::scene::Camera;
use glam::{Quat, Vec3};

const WIDTH: u32 = 800;
const HEIGHT: u32 = 450;
const WARMUP_FRAMES: usize = 3;
const MEASURED_FRAMES: usize = 8;

fn palette() -> [BimMaterial; 4] {
    let colors: [[f32; 4]; 4] = [
        [0.72, 0.70, 0.66, 1.0],
        [0.45, 0.52, 0.58, 1.0],
        [0.58, 0.45, 0.36, 1.0],
        [0.30, 0.36, 0.40, 1.0],
    ];
    colors.map(|base_color| BimMaterial {
        base_color,
        roughness: 0.65,
        metallic: 0.05,
        emissive: 0.0,
        alpha_mode: ferrous_core::scene::AlphaMode::Opaque,
        finish: Default::default(),
    })
}

fn build_scene(count: usize) -> BimScene {
    let mut scene = BimScene::new(LocalOrigin::default());
    for m in palette() {
        scene.add_material(m);
    }
    for (index, b) in box_scene(count, 4).into_iter().enumerate() {
        scene
            .add_box_world(
                (index + 1) as u64,
                [b.center[0] as f64, b.center[1] as f64, b.center[2] as f64],
                Vec3::from_array(b.half_extents),
                b.material,
            )
            .expect("unique id, known material");
    }
    scene
}

fn camera_for(count: usize) -> Camera {
    let side = (count as f32).sqrt().ceil();
    let span = side * 2.0;
    let mut cam = Camera::new();
    cam.eye = Vec3::new(span * 0.65, span * 0.75, span * 0.95);
    cam.target = Vec3::new(0.0, 2.0, 0.0);
    cam.set_fov_degrees(45.0);
    cam.set_near_far(0.5, span * 8.0 + 100.0);
    if let ferrous_core::scene::camera::Projection::Perspective { aspect_ratio, .. } =
        &mut cam.projection
    {
        *aspect_ratio = WIDTH as f32 / HEIGHT as f32;
    }
    cam
}

fn measure(count: usize) -> String {
    let mut harness = BimHarness::new(WIDTH, HEIGHT).expect("headless GPU context");
    let adapter = harness.adapter_name();
    let mut scene = build_scene(count);
    let camera = camera_for(count);
    let mut first_upload = 0u64;
    let mut steady_upload = 0u64;
    let mut draw_calls = 0u32;
    let mut triangles = 0u64;
    let mut gpu_bytes = 0u64;
    let mut frame_ms = Vec::with_capacity(MEASURED_FRAMES);
    for frame in 0..(WARMUP_FRAMES + MEASURED_FRAMES) {
        let start = Instant::now();
        let stats = harness.render(&mut scene, &camera);
        let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
        if frame == 0 {
            first_upload = stats.upload_bytes;
        }
        if frame >= WARMUP_FRAMES {
            frame_ms.push(elapsed_ms);
            steady_upload = stats.upload_bytes;
            draw_calls = stats.draw_calls;
            triangles = stats.triangles;
            gpu_bytes = stats.gpu_bytes;
        }
    }
    frame_ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let median = frame_ms[frame_ms.len() / 2];
    let mean = frame_ms.iter().sum::<f64>() / frame_ms.len() as f64;

    assert!(scene.set_element_transform(
        42,
        [10.0, 3.0, -5.0],
        Vec3::new(1.0, 3.0, 1.0),
        Quat::IDENTITY,
    ));
    let update_start = Instant::now();
    let update = harness.render(&mut scene, &camera);
    let update_ms = update_start.elapsed().as_secs_f64() * 1000.0;

    let no_change_start = Instant::now();
    let mut no_change_redraws = 0u32;
    for _ in 0..MEASURED_FRAMES {
        if harness.render_if_dirty(&mut scene, &camera).is_some() {
            no_change_redraws += 1;
        }
    }
    let no_change_ms = no_change_start.elapsed().as_secs_f64() * 1000.0 / MEASURED_FRAMES as f64;

    let mut moved = camera.clone();
    moved.eye += Vec3::new(1.0, 0.0, 0.0);
    let camera_only = harness
        .render_if_dirty(&mut scene, &moved)
        .expect("camera move redraws");
    assert!(scene.set_element_transform(
        43,
        [8.0, 2.0, -4.0],
        Vec3::new(1.0, 2.0, 1.0),
        Quat::IDENTITY,
    ));
    let scene_change = harness
        .render_if_dirty(&mut scene, &moved)
        .expect("scene change redraws");
    let after_change = harness.render_if_dirty(&mut scene, &moved).is_some();
    format!(
        "{{\"path\":\"bim\",\"boxes\":{count},\"materials\":4,\"adapter\":\"{adapter}\",\"width\":{WIDTH},\"height\":{HEIGHT},\"cpu_ms_median\":{median:.3},\"cpu_ms_mean\":{mean:.3},\"draw_calls\":{draw_calls},\"triangles\":{triangles},\"first_frame_upload_bytes\":{first_upload},\"steady_state_upload_bytes\":{steady_upload},\"single_element_update_bytes\":{},\"single_element_update_ranges\":{},\"single_element_update_ms\":{update_ms:.3},\"no_change_redraws\":{no_change_redraws},\"no_change_ms\":{no_change_ms:.4},\"camera_only_shadow_rendered\":{},\"camera_only_color_rendered\":{},\"scene_change_shadow_rendered\":{},\"scene_change_color_rendered\":{},\"scene_change_upload_bytes\":{},\"after_change_redraw\":{after_change},\"gpu_bytes\":{gpu_bytes}}}",
        update.upload_bytes,
        update.upload_ranges,
        camera_only.shadow_rendered,
        camera_only.color_rendered,
        scene_change.shadow_rendered,
        scene_change.color_rendered,
        scene_change.upload_bytes
    )
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let counts: Vec<usize> = if args.len() > 1 {
        args[1..].iter().filter_map(|s| s.parse().ok()).collect()
    } else {
        vec![5_000, 20_000]
    };
    for count in counts {
        println!("{}", measure(count));
    }
}
