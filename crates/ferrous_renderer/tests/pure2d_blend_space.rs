//! Blend-space tests for the Pure2D path (prompt 20 P0, D-0065).
//!
//! These pin the two spaces the engine exposes:
//!
//! - `Linear`: the historical behaviour.  A 50 % coverage edge of black on
//!   white reads sRGB 188 because the 0.5-linear midpoint is encoded.
//! - `Srgb`: display-referred blending.  The same edge reads sRGB 128 because
//!   the blend happens on the encoded values.
//!
//! Every per-draw and layer blend mode is exercised in both spaces, with the
//! expected byte computed from the documented formulas.  Each test skips
//! cleanly when no GPU adapter is available.

use std::sync::Mutex;

use ferrous_2d::render::{BlendMode2d, BlendSpace2d, CompositeMode2d, Layer2d, ShapeInstance};
use ferrous_renderer::headless::{Pure2dHarness, DEFAULT_FORMAT};
use glam::Vec2;

static GPU_LOCK: Mutex<()> = Mutex::new(());

const SIZE: u32 = 64;

fn harness() -> Option<Pure2dHarness> {
    match Pure2dHarness::new(SIZE, SIZE, DEFAULT_FORMAT) {
        Ok(h) => Some(h),
        Err(err) => {
            println!("[skip] headless GPU unavailable: {err}");
            None
        }
    }
}

/// Exact piecewise sRGB encode of a linear channel.
fn encode(linear: f32) -> f32 {
    let c = linear.clamp(0.0, 1.0);
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

fn to_space(value: f32, space: BlendSpace2d) -> f32 {
    if space.is_srgb() {
        encode(value)
    } else {
        value
    }
}

fn byte(value: f32) -> u8 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let code = (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    code
}

/// A rectangle whose right edge sits exactly on the centre of pixel column 50,
/// so its coverage at that pixel centre is 0.5.
fn half_covered_rect(color: [f32; 4]) -> ShapeInstance {
    ShapeInstance::rect(Vec2::new(-31.5, 0.0), Vec2::new(100.0, 64.0), color)
}

fn render_edge(space: BlendSpace2d, color: [f32; 4]) -> [u8; 4] {
    let mut h = harness().expect("a usable adapter");
    h.renderer_mut().set_blend_space_2d(space);
    h.begin_frame();
    h.set_clear_color(wgpu::Color {
        r: 1.0,
        g: 1.0,
        b: 1.0,
        a: 1.0,
    });
    h.draw_shape(half_covered_rect(color));
    h.render_frame_blocking();
    h.read_pixel(50, 32)
}

#[test]
fn a_half_covered_black_edge_reads_128_in_srgb_and_188_in_linear() {
    let _guard = GPU_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let black = [0.0f32, 0.0, 0.0, 1.0];

    let linear = render_edge(BlendSpace2d::Linear, black);
    let srgb = render_edge(BlendSpace2d::Srgb, black);

    for channel in 0..3 {
        assert!(
            linear[channel].abs_diff(188) <= 1,
            "linear edge channel {channel} was {} (expected 188)",
            linear[channel]
        );
        assert!(
            srgb[channel].abs_diff(128) <= 1,
            "srgb edge channel {channel} was {} (expected 128)",
            srgb[channel]
        );
    }
}

#[test]
fn a_half_covered_white_edge_reads_the_expected_value_in_each_space() {
    let _guard = GPU_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    // White over the clear white is white everywhere; use a black clear instead
    // so the 50 % white edge is measurable.
    let mut h = harness().expect("a usable adapter");
    h.set_clear_color(wgpu::Color::BLACK);
    for (space, expected) in [(BlendSpace2d::Linear, 188u8), (BlendSpace2d::Srgb, 128u8)] {
        h.renderer_mut().set_blend_space_2d(space);
        h.begin_frame();
        h.draw_shape(half_covered_rect([1.0, 1.0, 1.0, 1.0]));
        h.render_frame_blocking();
        let pixel = h.read_pixel(50, 32);
        for (channel, actual) in pixel.iter().take(3).enumerate() {
            assert!(
                actual.abs_diff(expected) <= 1,
                "{space:?} white edge channel {channel} was {actual} (expected {expected})",
            );
        }
    }
}

/// The documented per-draw formula in the frame's blend space, as a byte.
fn expected_mode(
    mode: BlendMode2d,
    source: [f32; 3],
    alpha: f32,
    backdrop: [f32; 3],
    space: BlendSpace2d,
) -> [u8; 3] {
    let s = source.map(|c| to_space(c, space));
    let b = backdrop.map(|c| to_space(c, space));
    let mut out = [0.0f32; 3];
    for c in 0..3 {
        // Source is premultiplied in the frame's space; backdrop is opaque.
        let cs = s[c] * alpha;
        let cb = b[c];
        out[c] = match mode {
            BlendMode2d::Normal => cs + cb * (1.0 - alpha),
            BlendMode2d::Add => (cs + cb).min(1.0),
            BlendMode2d::Multiply => cs * cb + cb * (1.0 - alpha),
            BlendMode2d::Screen => cs + cb * (1.0 - cs),
            _ => unreachable!("the enum is non-exhaustive but covered here"),
        };
        // Alpha is 1 (opaque backdrop), so the stored colour is the result.
        if !space.is_srgb() {
            out[c] = encode(out[c]);
        }
    }
    out.map(byte)
}

#[test]
fn every_per_draw_blend_mode_matches_its_formula_in_both_spaces() {
    let _guard = GPU_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let source = [0.9f32, 0.3, 0.6];
    let alpha = 0.5f32;
    let backdrop = [0.25f32, 0.5, 0.75];

    for space in [BlendSpace2d::Linear, BlendSpace2d::Srgb] {
        for mode in BlendMode2d::ALL {
            let mut h = harness().expect("a usable adapter");
            h.renderer_mut().set_blend_space_2d(space);
            h.set_clear_color(wgpu::Color::BLACK);
            h.draw_shape(ShapeInstance::rect(
                Vec2::ZERO,
                Vec2::splat(64.0),
                [backdrop[0], backdrop[1], backdrop[2], 1.0],
            ));
            h.set_blend_mode(mode);
            h.draw_shape(ShapeInstance::rect(
                Vec2::ZERO,
                Vec2::splat(32.0),
                [source[0], source[1], source[2], alpha],
            ));
            h.render_frame_blocking();
            let pixel = h.read_pixel(32, 32);
            let expected = expected_mode(mode, source, alpha, backdrop, space);
            for c in 0..3 {
                assert!(
                    pixel[c].abs_diff(expected[c]) <= 2,
                    "{space:?} {mode:?} channel {c} was {} (expected {})",
                    pixel[c],
                    expected[c]
                );
            }
        }
    }
}

/// The per-mode blend at opaque source and backdrop (the composite contract).
fn composite_blend(mode: CompositeMode2d, b: f32, s: f32) -> f32 {
    match mode {
        CompositeMode2d::Normal => s,
        CompositeMode2d::Add => (s + b).min(1.0),
        CompositeMode2d::Multiply => s * b,
        CompositeMode2d::Screen => s + b - s * b,
        CompositeMode2d::Overlay => {
            if s < 0.5 {
                2.0 * b * s
            } else {
                1.0 - 2.0 * (1.0 - b) * (1.0 - s)
            }
        }
        CompositeMode2d::Darken => b.min(s),
        CompositeMode2d::Lighten => b.max(s),
    }
}

#[test]
fn every_composite_mode_matches_its_formula_in_both_spaces() {
    let _guard = GPU_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    const BACKDROP: f32 = 0.25;
    const SOURCE: f32 = 0.75;

    for space in [BlendSpace2d::Linear, BlendSpace2d::Srgb] {
        let b = to_space(BACKDROP, space);
        let s = to_space(SOURCE, space);
        for mode in CompositeMode2d::ALL {
            let mut h = harness().expect("a usable adapter");
            h.renderer_mut().set_blend_space_2d(space);
            h.set_clear_color(wgpu::Color::TRANSPARENT);
            h.draw_shape(ShapeInstance::rect(
                Vec2::ZERO,
                Vec2::new(64.0, 64.0),
                [BACKDROP, BACKDROP, BACKDROP, 1.0],
            ));
            h.push_layer(Layer2d::new(1.0, mode, 1.0))
                .expect("layer push");
            h.draw_shape(ShapeInstance::rect(
                Vec2::ZERO,
                Vec2::new(64.0, 64.0),
                [SOURCE, SOURCE, SOURCE, 1.0],
            ));
            h.pop_layer().expect("layer pop");
            h.render_frame_blocking();
            let pixel = h.read_pixel(32, 32);
            let mut blended = composite_blend(mode, b, s);
            if !space.is_srgb() {
                blended = encode(blended);
            }
            let expected = byte(blended);
            for (c, actual) in pixel.iter().take(3).enumerate() {
                assert!(
                    actual.abs_diff(expected) <= 2,
                    "{space:?} {mode:?} channel {c} was {actual} (expected {expected})",
                );
            }
        }
    }
}

#[test]
fn a_dark_clear_round_trips_in_both_spaces() {
    let _guard = GPU_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    // #0E1116 as a linear clear, exactly what Motioner passes.
    let color = |v: u8| {
        let c = f64::from(v) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    for space in [BlendSpace2d::Linear, BlendSpace2d::Srgb] {
        let mut h = harness().expect("a usable adapter");
        h.renderer_mut().set_blend_space_2d(space);
        h.set_clear_color(wgpu::Color {
            r: color(14),
            g: color(17),
            b: color(22),
            a: 1.0,
        });
        h.begin_frame();
        h.render_frame_blocking();
        let pixel = h.read_pixel(32, 32);
        assert_eq!(
            &pixel[..3],
            &[14, 17, 22],
            "{space:?} darkened the clear: {pixel:?}"
        );
    }
}

#[test]
fn a_layered_frame_keeps_the_dark_clear_in_both_spaces() {
    let _guard = GPU_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let color = |v: u8| {
        let c = f64::from(v) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    for space in [BlendSpace2d::Linear, BlendSpace2d::Srgb] {
        let mut h = harness().expect("a usable adapter");
        h.renderer_mut().set_blend_space_2d(space);
        h.set_clear_color(wgpu::Color {
            r: color(14),
            g: color(17),
            b: color(22),
            a: 1.0,
        });
        h.begin_frame();
        // A layer forces the layered Pure2D path, whose own clear must use the
        // same space-encoded value as the direct path.
        h.push_layer(Layer2d::new(1.0, CompositeMode2d::Normal, 1.0))
            .expect("layer push");
        h.draw_shape(ShapeInstance::rect(
            Vec2::new(-20.0, 0.0),
            Vec2::splat(16.0),
            [1.0, 0.0, 0.0, 1.0],
        ));
        h.pop_layer().expect("layer pop");
        h.render_frame_blocking();
        let corner = h.read_pixel(2, 2);
        assert_eq!(
            &corner[..3],
            &[14, 17, 22],
            "{space:?} darkened the layered clear: {corner:?}"
        );
    }
}

#[test]
fn a_linear_frame_allocates_no_root() {
    let _guard = GPU_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let mut h = harness().expect("a usable adapter");
    h.renderer_mut().set_blend_space_2d(BlendSpace2d::Linear);
    h.set_clear_color(wgpu::Color {
        r: 1.0,
        g: 1.0,
        b: 1.0,
        a: 1.0,
    });
    h.begin_frame();
    h.draw_shape(half_covered_rect([0.0, 0.0, 0.0, 1.0]));
    h.render_frame_blocking();
    assert!(
        !h.renderer().pure2d_root_allocated(),
        "a linear frame must not allocate the sRGB root"
    );
    assert_eq!(h.read_pixel(50, 32)[0].abs_diff(188), 0);
}

#[test]
fn the_srgb_encoded_view_matches_the_root_fallback() {
    let _guard = GPU_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let scene = |encoded: bool| {
        let mut h = harness().expect("a usable adapter");
        h.renderer_mut().set_pure2d_encoded_view_supported(encoded);
        h.renderer_mut().set_blend_space_2d(BlendSpace2d::Srgb);
        h.set_clear_color(wgpu::Color {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 1.0,
        });
        h.begin_frame();
        h.draw_shape(half_covered_rect([0.0, 0.0, 0.0, 1.0]));
        h.draw_shape(ShapeInstance::rect(
            Vec2::new(-20.0, 10.0),
            Vec2::splat(24.0),
            [0.2, 0.5, 0.9, 0.5],
        ));
        h.render_frame_blocking();
        let pixels = h.read_pixels();
        (pixels, h.renderer().pure2d_root_allocated())
    };
    let (encoded, encoded_root) = scene(true);
    let (fallback, fallback_root) = scene(false);
    assert!(!encoded_root, "the encoded view must not allocate a root");
    assert!(fallback_root, "the fallback must allocate a root");
    assert_eq!(
        encoded, fallback,
        "encoded-view and root pixels must be identical"
    );
}

#[test]
fn the_root_is_retired_after_linear_frames() {
    let _guard = GPU_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let mut h = harness().expect("a usable adapter");
    // First sRGB frame with the fallback so a root exists.
    h.renderer_mut().set_pure2d_encoded_view_supported(false);
    h.renderer_mut().set_blend_space_2d(BlendSpace2d::Srgb);
    h.begin_frame();
    h.render_frame_blocking();
    assert!(h.renderer().pure2d_root_allocated());
    // Then linear frames; the root goes away after eight of them.
    h.renderer_mut().set_blend_space_2d(BlendSpace2d::Linear);
    for _ in 0..9 {
        h.begin_frame();
        h.render_frame_blocking();
    }
    assert!(
        !h.renderer().pure2d_root_allocated(),
        "the root must be released after the linear frames"
    );
}
