use super::*;
use glam::Vec2;

fn approx(a: f32, b: f32, eps: f32) -> bool {
    (a - b).abs() <= eps
}

#[test]
fn orbit_keeps_pivot_and_distance_and_clamps_pitch() {
    let mut cam = BimCamera::new(16.0 / 9.0);
    let pivot = Vec3::new(3.0, 4.0, 5.0);
    cam.set_target(pivot);
    let distance = cam.distance();
    cam.orbit(0.4, 0.2);
    assert_eq!(cam.target(), pivot);
    assert!(approx(cam.distance(), distance, 1e-6));
    assert!(approx(cam.eye().distance(pivot), distance, 1e-4));
    cam.orbit(0.0, 100.0);
    assert!(cam.pitch() <= MAX_PITCH + 1e-5);
    cam.orbit(0.0, -200.0);
    assert!(cam.pitch() >= -MAX_PITCH - 1e-5);
}

#[test]
fn pan_moves_in_screen_plane_by_world_pixels() {
    let mut cam = BimCamera::new(16.0 / 9.0);
    cam.set_target(Vec3::ZERO);
    cam.set_standard_view(StandardView::Front);
    let viewport = Vec2::new(1000.0, 500.0);
    let before = cam.target();
    let eye_before = cam.eye();
    cam.pan_pixels(100.0, 0.0, viewport);
    let moved = cam.target() - before;
    assert!(
        moved.x < 0.0,
        "drag right moves scene right, camera left: {moved:?}"
    );
    assert!(approx(moved.y, 0.0, 1e-4));
    assert!(approx(moved.z, 0.0, 1e-4));
    assert!(approx((cam.eye() - eye_before - moved).length(), 0.0, 1e-4));
    let expected = 100.0 * cam.ortho_height() / viewport.y;
    assert!(approx(moved.length(), expected, 1e-2));
}

#[test]
fn zoom_toward_cursor_keeps_world_point_under_cursor() {
    for mode in [ProjectionMode::Perspective, ProjectionMode::Orthographic] {
        let mut cam = BimCamera::new(16.0 / 9.0);
        cam.set_target(Vec3::new(0.0, 0.0, 0.0));
        cam.set_projection(mode);
        let viewport = Vec2::new(800.0, 600.0);
        let cursor = Vec2::new(610.0, 180.0);
        let fixed = cam.point_on_pivot_plane(cursor, viewport);
        let before = cam.project_pixel(fixed, viewport).unwrap();
        let distance_before = cam.distance();
        cam.zoom_at_pixel(cursor, viewport, 0.5);
        let after = cam.project_pixel(fixed, viewport).unwrap();
        assert!(
            (after - before).length() < 1e-2,
            "mode={mode:?} before={before:?} after={after:?}"
        );
        assert!(approx(cam.distance(), distance_before * 0.5, 1e-3));
    }
}

fn box_corners(min: Vec3, max: Vec3) -> Vec<Vec3> {
    let mut out = Vec::new();
    for &x in &[min.x, max.x] {
        for &y in &[min.y, max.y] {
            for &z in &[min.z, max.z] {
                out.push(Vec3::new(x, y, z));
            }
        }
    }
    out
}

#[test]
fn frame_box_fits_all_corners_in_perspective_and_ortho() {
    let min = Vec3::new(-10.0, 0.0, -4.0);
    let max = Vec3::new(12.0, 18.0, 6.0);
    for aspect in [16.0 / 9.0, 9.0 / 16.0] {
        for mode in [ProjectionMode::Perspective, ProjectionMode::Orthographic] {
            let mut cam = BimCamera::new(aspect);
            cam.set_projection(mode);
            cam.frame_box(min, max);
            assert_eq!(cam.target(), (min + max) * 0.5);
            for corner in box_corners(min, max) {
                let ndc = cam.project_ndc(corner).expect("in front");
                assert!(
                    ndc.x.abs() <= 1.0 && ndc.y.abs() <= 1.0 && ndc.z >= 0.0 && ndc.z <= 1.0,
                    "aspect={aspect} mode={mode:?} corner={corner:?} ndc={ndc:?}"
                );
            }
        }
    }
}

#[test]
fn projection_switch_has_no_scale_jump_at_pivot() {
    let mut cam = BimCamera::new(16.0 / 9.0);
    cam.set_target(Vec3::new(1.0, 2.0, 3.0));
    cam.orbit(0.3, -0.2);
    let right = cam.right();
    let up = cam.up_vec();
    let samples = [
        cam.target() + right * 2.0 + up * 1.0,
        cam.target() - right * 1.5 + up * 0.5,
        cam.target() + right * 0.7 - up * 2.2,
    ];
    let before: Vec<_> = samples
        .iter()
        .map(|p| cam.project_ndc(*p).unwrap())
        .collect();
    cam.set_projection(ProjectionMode::Orthographic);
    let after: Vec<_> = samples
        .iter()
        .map(|p| cam.project_ndc(*p).unwrap())
        .collect();
    for (a, b) in before.iter().zip(&after) {
        assert!(
            approx(a.x, b.x, 1e-4) && approx(a.y, b.y, 1e-4),
            "{a:?} vs {b:?}"
        );
    }
    cam.set_projection(ProjectionMode::Perspective);
    let back: Vec<_> = samples
        .iter()
        .map(|p| cam.project_ndc(*p).unwrap())
        .collect();
    for (a, b) in before.iter().zip(&back) {
        assert!(
            approx(a.x, b.x, 1e-4) && approx(a.y, b.y, 1e-4),
            "{a:?} vs {b:?}"
        );
    }
}

#[test]
fn standard_views_place_eye_on_norm_axes() {
    let expected = [
        (StandardView::Front, Vec3::Z),
        (StandardView::Back, Vec3::NEG_Z),
        (StandardView::Right, Vec3::X),
        (StandardView::Left, Vec3::NEG_X),
        (StandardView::Top, Vec3::Y),
        (StandardView::Bottom, Vec3::NEG_Y),
        (StandardView::Iso, Vec3::ONE.normalize()),
    ];
    for (view, dir) in expected {
        let mut cam = BimCamera::new(1.0);
        cam.set_target(Vec3::new(2.0, 3.0, 4.0));
        cam.set_standard_view(view);
        let actual = (cam.eye() - cam.target()).normalize();
        assert!(
            (actual - dir).length() < 1e-4,
            "view={view:?} actual={actual:?}"
        );
        assert!(
            cam.up_vec().length() > 0.99,
            "view={view:?} up={:?}",
            cam.up_vec()
        );
    }
}

#[test]
fn to_core_camera_matches_view_proj() {
    let mut cam = BimCamera::new(4.0 / 3.0);
    cam.set_target(Vec3::new(5.0, -2.0, 1.0));
    cam.orbit(0.5, 0.3);
    let core = cam.to_core_camera();
    let core_vp = crate::uniforms::view_projection(&core);
    let diff = (core_vp - cam.view_proj()).to_cols_array();
    assert!(diff.iter().all(|v| v.abs() < 1e-4));
}

/// Al acercarse, nada que quede delante del ojo se corta.
#[test]
fn zooming_in_never_cuts_the_model() {
    let (min, max) = (Vec3::new(-2.0, -3.0, -0.1), Vec3::new(2.0, 1.0, 0.1));
    let mut cam = BimCamera::new(16.0 / 9.0);
    cam.set_standard_view(StandardView::Iso);
    cam.frame_box(min, max);
    for _ in 0..30 {
        cam.zoom_at_pixel(Vec2::new(800.0, 450.0), Vec2::new(1600.0, 900.0), 0.85);
        cam.fit_depth(min, max);
        for i in 0..8 {
            let corner = Vec3::new(
                if i & 1 == 0 { min.x } else { max.x },
                if i & 2 == 0 { min.y } else { max.y },
                if i & 4 == 0 { min.z } else { max.z },
            );
            let depth = (corner - cam.eye()).dot(cam.forward());
            assert!(depth <= cam.far(), "far plane cuts {corner}");
            assert!(
                depth <= cam.far() / 5_000.0 * 1.01 || depth >= cam.near(),
                "near plane cuts {corner}"
            );
        }
        assert!(cam.near() > 0.0 && cam.near() <= cam.distance());
    }
}

/// A long beam touches the margin on the axis that limits it, and is centred.
#[test]
fn fit_box_fills_the_view_with_a_long_piece() {
    let (min, max) = (Vec3::new(0.0, -0.6, -0.15), Vec3::new(10.0, 0.0, 0.15));
    for aspect in [21.0 / 9.0, 9.0 / 16.0] {
        for mode in [ProjectionMode::Perspective, ProjectionMode::Orthographic] {
            for view in [StandardView::Iso, StandardView::Front, StandardView::Top] {
                let mut cam = BimCamera::new(aspect);
                cam.set_projection(mode);
                cam.set_standard_view(view);
                cam.fit_box(min, max);
                let seen: Vec<Vec3> = box_corners(min, max)
                    .into_iter()
                    .map(|c| cam.project_ndc(c).expect("in front"))
                    .collect();
                let reach = |pick: fn(&Vec3) -> f32| {
                    let low = seen.iter().map(pick).fold(f32::MAX, f32::min);
                    let high = seen.iter().map(pick).fold(f32::MIN, f32::max);
                    assert!((low + high).abs() < 2e-3, "centred: {low} {high}");
                    high
                };
                let most = reach(|p| p.x).max(reach(|p| p.y));
                assert!(
                    (most - 0.9).abs() < 2e-3,
                    "{aspect} {mode:?} {view:?}: {most}"
                );
                assert!(seen.iter().all(|p| (0.0..=1.0).contains(&p.z)));
            }
        }
    }
}
