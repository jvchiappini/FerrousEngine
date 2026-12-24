//! Headless integration checks for the BIM layer (native GPU or lavapipe).
//! Each test skips cleanly when no adapter/device is available.

use std::time::{Duration, Instant};

use ferrous_bim::camera::{BimCamera, StandardView};
use ferrous_bim::clip::ClipPlane;
use ferrous_bim::headless::BimHarness;
use ferrous_bim::scene::{BimMaterial, BimScene};
use ferrous_bim::transform::LocalOrigin;
use ferrous_bim::uniforms::BimLighting;
use glam::{Vec2, Vec3};

const W: u32 = 160;
const H: u32 = 120;

fn harness() -> Option<BimHarness> {
    BimHarness::new(W, H).ok()
}

fn pixel(pixels: &[u8], x: u32, y: u32) -> [u8; 4] {
    let i = ((y * W + x) * 4) as usize;
    [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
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

fn simple_box_scene() -> BimScene {
    let mut scene = BimScene::new(LocalOrigin::default());
    let mat = scene.add_material(BimMaterial {
        base_color: [0.75, 0.75, 0.72, 1.0],
        roughness: 0.7,
        metallic: 0.0,
        emissive: 0.0,
        alpha_mode: ferrous_core::scene::AlphaMode::Opaque,
        finish: Default::default(),
    });
    scene.add_box_local(7, Vec3::ZERO, Vec3::ONE, mat).unwrap();
    scene
        .add_box_local(8, Vec3::new(3.0, 0.0, 0.0), Vec3::ONE, mat)
        .unwrap();
    scene
}

#[test]
fn id_buffer_picks_element_and_background_async() {
    let Some(mut harness) = harness() else {
        return;
    };
    let mut scene = simple_box_scene();
    let mut camera = BimCamera::new(W as f32 / H as f32);
    camera.set_target(Vec3::ZERO);
    camera.set_distance(9.0);
    camera.set_standard_view(StandardView::Front);
    let core = camera.to_core_camera();
    harness.render(&mut scene, &core);

    let viewport = Vec2::new(W as f32, H as f32);
    let pixel = camera
        .project_pixel(Vec3::new(0.0, 0.0, 1.0), viewport)
        .unwrap();
    harness
        .renderer
        .request_pick(pixel.x as u32, pixel.y as u32)
        .unwrap();
    assert_eq!(poll_pick(&mut harness, &scene), Some(7));

    harness.renderer.request_pick(1, 1).unwrap();
    assert_eq!(poll_pick(&mut harness, &scene), None);
}

#[test]
fn clip_plane_cap_fills_cut_face() {
    let Some(mut harness) = harness() else {
        return;
    };
    let mut scene = BimScene::new(LocalOrigin::default());
    let mat = scene.add_material(BimMaterial {
        base_color: [0.72, 0.72, 0.70, 1.0],
        roughness: 0.7,
        metallic: 0.0,
        emissive: 0.0,
        alpha_mode: ferrous_core::scene::AlphaMode::Opaque,
        finish: Default::default(),
    });
    scene.add_box_local(1, Vec3::ZERO, Vec3::ONE, mat).unwrap();
    let mut camera = BimCamera::new(W as f32 / H as f32);
    camera.set_target(Vec3::ZERO);
    camera.set_distance(8.0);
    camera.set_standard_view(StandardView::Right);
    let core = camera.to_core_camera();
    harness.render(&mut scene, &core);
    let mut pixels = Vec::new();
    harness.read_pixels_into(&mut pixels).unwrap();
    let before = pixel(&pixels, W / 2, H / 2);
    assert!(
        before[0] < 230 && before[0].abs_diff(before[2]) < 45,
        "uncut face should be neutral grey, got {before:?}"
    );

    harness
        .renderer
        .set_clip_planes(&[ClipPlane::new(Vec3::new(1.0, 0.0, 0.0), Vec3::ZERO)]);
    harness.render(&mut scene, &core);
    harness.read_pixels_into(&mut pixels).unwrap();
    let after = pixel(&pixels, W / 2, H / 2);
    assert!(
        after[0] > after[1] + 15 && after[1] > after[2] + 10,
        "cut face should be filled warm orange, got {after:?}"
    );
}

#[test]
fn on_demand_skips_unchanged_and_shadow_on_camera_only() {
    let Some(mut harness) = harness() else {
        return;
    };
    let mut scene = simple_box_scene();
    let mut camera = BimCamera::new(W as f32 / H as f32);
    camera.set_target(Vec3::ZERO);
    camera.set_distance(10.0);
    let core = camera.to_core_camera();

    let first = harness.render(&mut scene, &core);
    assert!(first.shadow_rendered && first.color_rendered);
    assert!(harness.render_if_dirty(&mut scene, &core).is_none());

    let mut moved = camera;
    moved.orbit(0.2, 0.05);
    let moved_core = moved.to_core_camera();
    let camera_only = harness
        .render_if_dirty(&mut scene, &moved_core)
        .expect("camera move must redraw colour");
    assert!(camera_only.color_rendered);
    assert!(!camera_only.shadow_rendered);
    assert!(harness.render_if_dirty(&mut scene, &moved_core).is_none());

    assert!(scene.set_element_transform(
        7,
        [0.0, 1.0, 0.0],
        Vec3::new(1.0, 2.0, 1.0),
        glam::Quat::IDENTITY,
    ));
    let scene_change = harness
        .render_if_dirty(&mut scene, &moved_core)
        .expect("scene change must redraw");
    assert!(scene_change.shadow_rendered && scene_change.color_rendered);
    assert_eq!(scene_change.upload_bytes, 128);
    assert!(harness.render_if_dirty(&mut scene, &moved_core).is_none());

    harness.renderer.set_selected(Some(7));
    let selection = harness
        .render_if_dirty(&mut scene, &moved_core)
        .expect("selection change redraws colour");
    assert!(selection.color_rendered && !selection.shadow_rendered);
    assert!(harness.render_if_dirty(&mut scene, &moved_core).is_none());
}

#[test]
fn shadow_map_darkens_ground_behind_box() {
    let Some(mut harness) = harness() else {
        return;
    };
    let mut scene = BimScene::new(LocalOrigin::default());
    let ground = scene.add_material(BimMaterial {
        base_color: [0.78, 0.78, 0.78, 1.0],
        roughness: 0.9,
        metallic: 0.0,
        emissive: 0.0,
        alpha_mode: ferrous_core::scene::AlphaMode::Opaque,
        finish: Default::default(),
    });
    let box_mat = scene.add_material(BimMaterial {
        base_color: [0.55, 0.42, 0.30, 1.0],
        roughness: 0.7,
        metallic: 0.0,
        emissive: 0.0,
        alpha_mode: ferrous_core::scene::AlphaMode::Opaque,
        finish: Default::default(),
    });
    scene
        .add_box_local(
            1,
            Vec3::new(0.0, -0.1, 0.0),
            Vec3::new(6.0, 0.1, 6.0),
            ground,
        )
        .unwrap();
    scene
        .add_box_local(
            2,
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.5, 1.0, 0.5),
            box_mat,
        )
        .unwrap();
    harness.renderer.set_lighting(BimLighting {
        to_light: Vec3::new(0.8, 0.5, 0.2).normalize().to_array(),
        intensity: 3.6,
        ..Default::default()
    });

    let mut camera = BimCamera::new(W as f32 / H as f32);
    camera.set_target(Vec3::ZERO);
    camera.set_distance(12.0);
    camera.set_standard_view(StandardView::Top);
    camera.frame_box(Vec3::new(-6.0, -0.2, -6.0), Vec3::new(6.0, 2.0, 6.0));
    let core = camera.to_core_camera();
    let stats = harness.render(&mut scene, &core);
    assert!(stats.shadow_rendered && stats.shadow_draw_calls > 0);

    let viewport = Vec2::new(W as f32, H as f32);
    let shadow_px = camera
        .project_pixel(Vec3::new(-2.7, 0.0, -0.3), viewport)
        .unwrap();
    let lit_px = camera
        .project_pixel(Vec3::new(3.5, 0.0, 3.5), viewport)
        .unwrap();
    let mut pixels = Vec::new();
    harness.read_pixels_into(&mut pixels).unwrap();
    let shadow = pixel(&pixels, shadow_px.x as u32, shadow_px.y as u32);
    let lit = pixel(&pixels, lit_px.x as u32, lit_px.y as u32);
    let shadow_lum = shadow[0] as u32 + shadow[1] as u32 + shadow[2] as u32;
    let lit_lum = lit[0] as u32 + lit[1] as u32 + lit[2] as u32;
    assert!(
        shadow_lum + 30 < lit_lum,
        "shadowed ground should be darker: shadow={shadow:?} lit={lit:?}"
    );
}

#[test]
fn utm_seven_million_scene_stays_local_and_pickable() {
    let Some(mut harness) = harness() else {
        return;
    };
    let origin = LocalOrigin::new([500_000.0, 7_000_000.0, 0.0]);
    let mut scene = BimScene::new(origin);
    let mat = scene.add_material(BimMaterial {
        base_color: [0.7, 0.7, 0.68, 1.0],
        roughness: 0.7,
        metallic: 0.0,
        emissive: 0.0,
        alpha_mode: ferrous_core::scene::AlphaMode::Opaque,
        finish: Default::default(),
    });
    scene
        .add_box_world(
            11,
            [500_000.0, 7_000_000.0, 0.0],
            Vec3::new(1.0, 1.0, 1.0),
            mat,
        )
        .unwrap();
    let (min, max) = scene.local_bounds().unwrap();
    assert!(min.x.abs() < 2.0 && max.x.abs() < 2.0);
    let mut camera = BimCamera::new(W as f32 / H as f32);
    camera.frame_box(min, max);
    let core = camera.to_core_camera();
    let stats = harness.render(&mut scene, &core);
    assert_eq!(stats.draw_calls, 1);
    let viewport = Vec2::new(W as f32, H as f32);
    let px = camera.project_pixel(Vec3::ZERO, viewport).unwrap();
    harness
        .renderer
        .request_pick(px.x as u32, px.y as u32)
        .unwrap();
    assert_eq!(poll_pick(&mut harness, &scene), Some(11));
}

#[test]
fn msaa_toggle_keeps_id_pick_working() {
    let Some(mut harness) = harness() else {
        return;
    };
    let mut scene = simple_box_scene();
    let mut camera = BimCamera::new(W as f32 / H as f32);
    camera.set_target(Vec3::ZERO);
    camera.set_distance(9.0);
    camera.set_standard_view(StandardView::Front);
    let core = camera.to_core_camera();
    let viewport = Vec2::new(W as f32, H as f32);
    let px = camera
        .project_pixel(Vec3::new(0.0, 0.0, 1.0), viewport)
        .unwrap();

    harness.renderer.set_msaa_samples(4);
    assert_eq!(harness.renderer.msaa_samples(), 4);
    harness.render(&mut scene, &core);
    harness
        .renderer
        .request_pick(px.x as u32, px.y as u32)
        .unwrap();
    assert_eq!(poll_pick(&mut harness, &scene), Some(7));

    harness.renderer.set_msaa_samples(1);
    assert_eq!(harness.renderer.msaa_samples(), 1);
    harness.render(&mut scene, &core);
    harness
        .renderer
        .request_pick(px.x as u32, px.y as u32)
        .unwrap();
    assert_eq!(poll_pick(&mut harness, &scene), Some(7));
}

#[test]
fn transparent_shell_blends_and_does_not_block_pick_with_cut() {
    let Some(mut harness) = harness() else {
        return;
    };
    let mut scene = BimScene::new(LocalOrigin::default());
    let inner = scene.add_material(BimMaterial {
        base_color: [0.82, 0.22, 0.14, 1.0],
        roughness: 0.55,
        metallic: 0.0,
        emissive: 0.0,
        alpha_mode: ferrous_core::scene::AlphaMode::Opaque,
        finish: Default::default(),
    });
    let shell = scene.add_material(BimMaterial {
        base_color: [0.18, 0.45, 0.95, 0.35],
        roughness: 0.3,
        metallic: 0.0,
        emissive: 0.0,
        alpha_mode: ferrous_core::scene::AlphaMode::Blend,
        finish: Default::default(),
    });
    scene
        .add_box_local(1, Vec3::ZERO, Vec3::splat(0.7), inner)
        .unwrap();
    scene
        .add_box_local(2, Vec3::ZERO, Vec3::splat(1.6), shell)
        .unwrap();
    let mut camera = BimCamera::new(W as f32 / H as f32);
    camera.set_target(Vec3::ZERO);
    camera.set_distance(9.0);
    camera.set_standard_view(StandardView::Front);
    let core = camera.to_core_camera();
    let viewport = Vec2::new(W as f32, H as f32);
    let px = camera
        .project_pixel(Vec3::new(0.0, 0.0, 0.7), viewport)
        .unwrap();

    harness.render(&mut scene, &core);
    harness
        .renderer
        .request_pick(px.x as u32, px.y as u32)
        .unwrap();
    assert_eq!(
        poll_pick(&mut harness, &scene),
        Some(1),
        "pick must pass through the transparent shell to the opaque piece"
    );

    let mut with_shell = Vec::new();
    harness.read_pixels_into(&mut with_shell).unwrap();
    assert!(scene.set_element_visible(2, false));
    harness.render(&mut scene, &core);
    let mut without_shell = Vec::new();
    harness.read_pixels_into(&mut without_shell).unwrap();
    let center = pixel(&with_shell, px.x as u32, px.y as u32);
    let inner_only = pixel(&without_shell, px.x as u32, px.y as u32);
    let diff = (0..3)
        .map(|i| center[i].abs_diff(inner_only[i]) as u32)
        .sum::<u32>();
    assert!(
        diff > 8,
        "blend shell must tint the pixel: {center:?} vs {inner_only:?}"
    );

    harness
        .renderer
        .set_clip_planes(&[ClipPlane::new(Vec3::new(1.0, 0.0, 0.0), Vec3::ZERO)]);
    harness.render(&mut scene, &core);
    let cut_px = camera
        .project_pixel(Vec3::new(-0.3, 0.0, 0.7), viewport)
        .unwrap();
    harness
        .renderer
        .request_pick(cut_px.x as u32, cut_px.y as u32)
        .unwrap();
    assert_eq!(poll_pick(&mut harness, &scene), Some(1));
}
