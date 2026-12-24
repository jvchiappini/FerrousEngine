//! Edge depth-bias checks: a back edge must never show through an opaque
//! face, near or far, in perspective or orthographic, while the front edge
//! stays visible along its whole length.

use ferrous_bim::camera::{BimCamera, ProjectionMode, StandardView};
use ferrous_bim::headless::BimHarness;
use ferrous_bim::scene::{BimMaterial, BimScene};
use ferrous_bim::transform::LocalOrigin;
use ferrous_core::scene::AlphaMode;
use glam::{Quat, Vec2, Vec3};

const W: u32 = 480;
const H: u32 = 360;

const HALF: Vec3 = Vec3::new(2.0, 2.0, 1.0);
const YAW: f32 = 0.44;

fn box_scene() -> BimScene {
    let mut scene = BimScene::new(LocalOrigin::default());
    let mat = scene.add_material(BimMaterial {
        base_color: [0.74, 0.74, 0.72, 1.0],
        roughness: 0.8,
        metallic: 0.0,
        emissive: 0.0,
        alpha_mode: AlphaMode::Opaque,
        finish: Default::default(),
    });
    scene
        .add_element(1, 0, [0.0, 0.0, 0.0], HALF, Quat::from_rotation_y(YAW), mat)
        .unwrap();
    scene
}

fn interior_edges() -> (Vec3, Vec3) {
    let rotation = Quat::from_rotation_y(YAW);
    let mut nearest = (f32::NEG_INFINITY, Vec3::ZERO);
    let mut farthest = (f32::INFINITY, Vec3::ZERO);
    for &sx in &[-1.0f32, 1.0] {
        for &sz in &[-1.0f32, 1.0] {
            let p = rotation * Vec3::new(sx * HALF.x, 0.0, sz * HALF.z);
            if p.z > nearest.0 {
                nearest = (p.z, p);
            }
            if p.z < farthest.0 {
                farthest = (p.z, p);
            }
        }
    }
    (nearest.1, farthest.1)
}

fn lum(px: [u8; 4]) -> u32 {
    px[0] as u32 + px[1] as u32 + px[2] as u32
}

fn pixel(pixels: &[u8], x: u32, y: u32) -> [u8; 4] {
    let i = ((y * W + x) * 4) as usize;
    [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
}

fn camera_for(ortho: bool, far: f32, distance: f32) -> BimCamera {
    let mut camera = BimCamera::new(W as f32 / H as f32);
    camera.set_target(Vec3::ZERO);
    camera.set_standard_view(StandardView::Front);
    if ortho {
        camera.set_projection(ProjectionMode::Orthographic);
        let extent = 2.4;
        camera.frame_box(Vec3::splat(-extent), Vec3::splat(extent));
    } else {
        camera.set_distance(distance);
    }
    camera.set_near_far(0.1, far);
    camera
}

fn check_case(ortho: bool, far: f32, distance: f32, label: &str) {
    let Some(mut harness) = BimHarness::new(W, H).ok() else {
        return;
    };
    harness.renderer.set_edge_width_px(3.0);
    let mut scene = box_scene();
    let camera = camera_for(ortho, far, distance);
    let core = camera.to_core_camera();
    harness.render(&mut scene, &core);
    let mut pixels = Vec::new();
    harness.read_pixels_into(&mut pixels).unwrap();

    let (near_edge, far_edge) = interior_edges();
    let viewport = Vec2::new(W as f32, H as f32);
    let center = camera.project_pixel(Vec3::ZERO, viewport).unwrap();
    let face = pixel(&pixels, center.x.round() as u32, center.y.round() as u32);
    let face_lum = lum(face);

    let mut front_hits = 0u32;
    let mut back_leaks = 0u32;
    for t in [0.35f32, 0.5, 0.65] {
        let y = (t - 0.5) * 2.0 * HALF.y;
        let rotation = Quat::from_rotation_y(YAW);
        let near_world = Vec3::new(
            near_edge.x,
            rotation.mul_vec3(Vec3::new(0.0, y, 0.0)).y,
            near_edge.z,
        );
        let far_world = Vec3::new(
            far_edge.x,
            rotation.mul_vec3(Vec3::new(0.0, y, 0.0)).y,
            far_edge.z,
        );
        let np = camera.project_pixel(near_world, viewport).unwrap();
        let fp = camera.project_pixel(far_world, viewport).unwrap();
        let front_px = pixel(&pixels, np.x.round() as u32, np.y.round() as u32);
        let back_px = pixel(&pixels, fp.x.round() as u32, fp.y.round() as u32);
        if face_lum > lum(front_px) + 60 {
            front_hits += 1;
        }
        if face_lum > lum(back_px) + 60 {
            back_leaks += 1;
        }
    }
    assert_eq!(
        front_hits, 3,
        "{label}: front edge must be visible along its length (face={face:?}, hits={front_hits})"
    );
    assert_eq!(
        back_leaks, 0,
        "{label}: back edge must stay hidden behind the opaque face (face={face:?}, leaks={back_leaks})"
    );
}

#[test]
fn edges_hide_back_and_show_front_perspective() {
    check_case(false, 10_000.0, 6.0, "perspective near");
    check_case(false, 10_000.0, 40.0, "perspective far");
}

#[test]
fn edges_hide_back_and_show_front_orthographic() {
    check_case(true, 200.0, 6.0, "orthographic near");
    check_case(true, 1.0e6, 6.0, "orthographic far");
}
