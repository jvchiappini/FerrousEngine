//! Exact-value and behaviour tests for the finishing passes.
//!
//! Every test renders a known layer into the real offscreen Pure2D path and
//! reads pixels back.  Where the maths is exact (levels endpoints, exposure,
//! identity LUT, centre-exact lens passes) the expected byte is computed from
//! the documented formula; the rest assert the properties that matter
//! (monotonicity, determinism, sign of a change).
//!
//! The `.cube` parser is exercised through the real implementation with
//! `#[path]`, because `ferrous_assets` is an optional dependency of the
//! renderer and the finishing tests must run in the default feature set.

use ferrous_2d::render::{
    finishing_default, BlendSpace2d, Curve2d, Effect2d, FinishingKind2d, Layer2d, Lut3dData2d,
    ShapeInstance,
};
use ferrous_renderer::headless::{Pure2dHarness, DEFAULT_FORMAT};
use glam::Vec2;

mod common;

#[allow(dead_code)]
#[path = "../../ferrous_assets/src/lut.rs"]
mod lut_parser;

const SIZE: u32 = 64;

/// Linear component to the 8-bit sRGB code the target stores.
fn encode(linear: f32) -> u8 {
    let c = linear.clamp(0.0, 1.0);
    let srgb = if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let code = (srgb * 255.0).round().clamp(0.0, 255.0) as u8;
    code
}

fn harness(space: BlendSpace2d) -> Pure2dHarness {
    let mut harness = Pure2dHarness::new(SIZE, SIZE, DEFAULT_FORMAT).expect("no usable adapter");
    harness.renderer_mut().set_blend_space_2d(space);
    harness
}

fn within(actual: u8, expected: u8, tolerance: u8) -> bool {
    actual.abs_diff(expected) <= tolerance
}

fn full_rect(colour: [f32; 4]) -> ShapeInstance {
    ShapeInstance::rect(Vec2::ZERO, Vec2::splat(SIZE as f32), colour)
}

/// Renders a full-target flat colour through one effect and reads the centre.
fn render_flat(h: &mut Pure2dHarness, effect: &Effect2d, colour: [f32; 4]) -> [u8; 4] {
    h.set_clear_color(wgpu::Color::TRANSPARENT);
    h.push_layer_with_effects(Layer2d::default(), &[*effect])
        .expect("push");
    h.draw_shape(full_rect(colour));
    h.pop_layer().expect("pop");
    h.render_frame_blocking();
    h.read_pixel(SIZE / 2, SIZE / 2)
}

fn flat_pixel(effect: &Effect2d, colour: [f32; 4], space: BlendSpace2d) -> [u8; 4] {
    let mut h = harness(space);
    render_flat(&mut h, effect, colour)
}

/// A deliberately varied scene so an identity pass has something to change.
fn draw_scene(h: &mut Pure2dHarness) {
    h.set_clear_color(wgpu::Color::TRANSPARENT);
    h.draw_shape(ShapeInstance::rect(
        Vec2::new(-6.0, 4.0),
        Vec2::new(40.0, 28.0),
        [0.8, 0.2, 0.1, 1.0],
    ));
    h.draw_shape(ShapeInstance::circle(
        Vec2::new(8.0, -4.0),
        14.0,
        [0.1, 0.6, 0.9, 0.5],
    ));
}

fn scene_pixels(effects: &[Effect2d], space: BlendSpace2d) -> Vec<u8> {
    let mut h = harness(space);
    h.begin_frame();
    h.push_layer_with_effects(Layer2d::default(), effects)
        .expect("push");
    draw_scene(&mut h);
    h.pop_layer().expect("pop");
    h.render_frame_blocking();
    h.read_pixels()
}

#[test]
fn every_finishing_pass_is_the_identity_at_neutral_parameters() {
    let _gpu = common::lock();
    let baseline = scene_pixels(&[], BlendSpace2d::Linear);
    for kind in FinishingKind2d::ALL {
        if kind == FinishingKind2d::Displacement {
            // Displacement needs a live map layer; covered by its own test.
            continue;
        }
        let pixels = scene_pixels(&[finishing_default(kind)], BlendSpace2d::Linear);
        assert_eq!(pixels.len(), baseline.len(), "{kind:?} length");
        if let Some(index) = pixels
            .iter()
            .zip(&baseline)
            .position(|(actual, expected)| actual.abs_diff(*expected) > 2)
        {
            panic!(
                "{kind:?} neutral changed byte {index}: {} vs {}",
                pixels[index], baseline[index]
            );
        }
    }
}

#[test]
fn levels_maps_its_endpoints_exactly() {
    let _gpu = common::lock();
    let effect = Effect2d::Levels {
        input_black: [0.25; 3],
        input_white: [0.75; 3],
        gamma: [1.0; 3],
        output_black: [0.0; 3],
        output_white: [1.0; 3],
    };
    let black = flat_pixel(&effect, [0.25, 0.25, 0.25, 1.0], BlendSpace2d::Linear);
    let white = flat_pixel(&effect, [0.75, 0.75, 0.75, 1.0], BlendSpace2d::Linear);
    assert!(
        black[..3].iter().all(|&c| c == 0),
        "input black -> output black: {black:?}"
    );
    assert!(
        white[..3].iter().all(|&c| c == 255),
        "input white -> output white: {white:?}"
    );
}

#[test]
fn a_registered_master_curve_changes_a_known_input() {
    let _gpu = common::lock();
    let mut h = harness(BlendSpace2d::Linear);
    let identity = Curve2d::identity();
    let master = Curve2d::from_points(&[(0.0, 0.0), (0.5, 0.75), (1.0, 1.0)]).expect("curve");
    let curves = h
        .renderer_mut()
        .register_curve_lut_2d(&master, &identity, &identity, &identity);
    let effect = Effect2d::Curves { curves };
    let pixel = render_flat(&mut h, &effect, [0.5, 0.5, 0.5, 1.0]);
    let expected = encode(0.75);
    assert!(
        within(pixel[0], expected, 2),
        "master curve at 0.5 should read 0.75: {pixel:?} vs {expected}"
    );
}

#[test]
fn saturation_zero_produces_the_luma_grey() {
    let _gpu = common::lock();
    let effect = Effect2d::HueSaturation {
        hue_degrees: 0.0,
        saturation: 0.0,
        lightness: 0.0,
    };
    let pixel = flat_pixel(&effect, [0.8, 0.2, 0.1, 1.0], BlendSpace2d::Linear);
    assert!(
        within(pixel[0], pixel[1], 2) && within(pixel[1], pixel[2], 2),
        "saturation 0 must be grey: {pixel:?}"
    );
    let luma = 0.2126 * 0.8 + 0.7152 * 0.2 + 0.0722 * 0.1;
    assert!(
        within(pixel[1], encode(luma), 2),
        "grey should be the luma: {pixel:?} vs {}",
        encode(luma)
    );
}

#[test]
fn a_hue_rotation_turns_red_toward_green() {
    let _gpu = common::lock();
    let effect = Effect2d::HueSaturation {
        hue_degrees: 120.0,
        saturation: 1.0,
        lightness: 0.0,
    };
    let pixel = flat_pixel(&effect, [0.8, 0.05, 0.05, 1.0], BlendSpace2d::Linear);
    assert!(
        pixel[1] > pixel[0] && pixel[1] > pixel[2],
        "a +120 degree rotation must move red toward green, not blue: {pixel:?}"
    );
}

#[test]
fn exposure_applies_two_to_the_ev_in_linear_light() {
    let _gpu = common::lock();
    let pixel = flat_pixel(
        &Effect2d::Exposure { ev: 1.0 },
        [0.25, 0.25, 0.25, 1.0],
        BlendSpace2d::Linear,
    );
    assert!(
        within(pixel[0], encode(0.5), 1),
        "0.25 at EV+1 should be 0.5: {pixel:?}"
    );
}

#[test]
fn white_balance_warms_at_a_higher_temperature() {
    let _gpu = common::lock();
    let baseline = flat_pixel(
        &ferrous_2d::render::finishing_default(FinishingKind2d::Exposure),
        [0.5, 0.5, 0.5, 1.0],
        BlendSpace2d::Linear,
    );
    let warm = flat_pixel(
        &Effect2d::WhiteBalance {
            temperature: 9000.0,
            tint: 0.0,
        },
        [0.5, 0.5, 0.5, 1.0],
        BlendSpace2d::Linear,
    );
    assert!(
        warm[0] > baseline[0] + 3,
        "red should rise: {warm:?} vs {baseline:?}"
    );
    assert!(
        warm[2] < baseline[2] - 3,
        "blue should fall: {warm:?} vs {baseline:?}"
    );
}

#[test]
fn a_registered_lut_remaps_a_primary() {
    let _gpu = common::lock();
    let mut h = harness(BlendSpace2d::Linear);
    // Output = (b, g, r): swaps red and blue.
    let mut data = Vec::with_capacity(8);
    for b in 0..2i32 {
        for g in 0..2i32 {
            for r in 0..2i32 {
                data.push([b as f32, g as f32, r as f32]);
            }
        }
    }
    let lut = Lut3dData2d::new(2, data, [0.0; 3], [1.0; 3]).expect("valid LUT");
    let id = h.renderer_mut().register_lut_3d_2d(&lut);
    let pixel = render_flat(
        &mut h,
        &Effect2d::Lut {
            lut: id,
            amount: 1.0,
        },
        [1.0, 0.0, 0.0, 1.0],
    );
    assert!(pixel[0] < 8, "red input must leave red: {pixel:?}");
    assert!(pixel[2] > 247, "red input must become blue: {pixel:?}");
}

#[test]
fn grain_is_deterministic_for_a_seed_and_changes_with_it() {
    let _gpu = common::lock();
    let effect = |seed: u32| Effect2d::Grain {
        seed,
        size: 1.0,
        amount: 1.0,
    };
    let render = |seed: u32| {
        let mut h = harness(BlendSpace2d::Linear);
        h.set_clear_color(wgpu::Color::TRANSPARENT);
        h.push_layer_with_effects(Layer2d::default(), &[effect(seed)])
            .expect("push");
        h.draw_shape(full_rect([0.5, 0.5, 0.5, 1.0]));
        h.pop_layer().expect("pop");
        h.render_frame_blocking();
        h.read_pixels()
    };
    let first = render(42);
    let second = render(42);
    let different = render(43);
    assert_eq!(first, second, "the same seed must be byte-identical");
    assert_ne!(first, different, "a different seed must differ");
}

#[test]
fn value_noise_perturbs_the_image_when_enabled() {
    let _gpu = common::lock();
    let effect = Effect2d::Noise {
        seed: 7,
        scale: 4.0,
        amount: 1.0,
        monochrome: true,
    };
    let mut h = harness(BlendSpace2d::Linear);
    h.set_clear_color(wgpu::Color::TRANSPARENT);
    h.push_layer_with_effects(Layer2d::default(), &[effect])
        .expect("push");
    h.draw_shape(full_rect([0.5, 0.5, 0.5, 1.0]));
    h.pop_layer().expect("pop");
    h.render_frame_blocking();
    let a = h.read_pixel(8, 8);
    let b = h.read_pixel(40, 32);
    assert!(
        a[0].abs_diff(b[0]) > 2,
        "value noise must vary across cells: {a:?} vs {b:?}"
    );
}

#[test]
fn vignette_keeps_the_centre_and_darkens_the_corner() {
    let _gpu = common::lock();
    let effect = Effect2d::Vignette {
        amount: 1.0,
        radius: 0.2,
        softness: 0.2,
        tint: None,
    };
    let mut h = harness(BlendSpace2d::Linear);
    h.set_clear_color(wgpu::Color::TRANSPARENT);
    h.push_layer_with_effects(Layer2d::default(), &[effect])
        .expect("push");
    h.draw_shape(full_rect([0.5, 0.5, 0.5, 1.0]));
    h.pop_layer().expect("pop");
    h.render_frame_blocking();
    let centre = h.read_pixel(SIZE / 2, SIZE / 2);
    let corner = h.read_pixel(1, 1);
    assert!(
        within(centre[0], encode(0.5), 1),
        "the centre must be exact: {centre:?}"
    );
    assert!(corner[0] < centre[0], "the corner must darken: {corner:?}");
}

#[test]
fn chromatic_aberration_splits_channels_away_from_the_centre() {
    let _gpu = common::lock();
    let effect = Effect2d::ChromaticAberration {
        offset_px: 16.0,
        amount: 1.0,
    };
    let mut h = harness(BlendSpace2d::Linear);
    h.set_clear_color(wgpu::Color::TRANSPARENT);
    h.push_layer_with_effects(Layer2d::default(), &[effect])
        .expect("push");
    // A white band with a hard left edge at world x = 12 (pixel column 44).
    h.draw_shape(ShapeInstance::rect(
        Vec2::new(22.0, 0.0),
        Vec2::new(20.0, 64.0),
        [1.0; 4],
    ));
    h.pop_layer().expect("pop");
    h.render_frame_blocking();
    let pixels = h.read_pixels();
    let max_split = pixels
        .chunks_exact(4)
        .map(|pixel| u8::abs_diff(pixel[0], pixel[2]))
        .max()
        .unwrap_or(0);
    assert!(
        max_split > 8,
        "the radial red/blue split must be visible: max split {max_split}"
    );
}

#[test]
fn chromatic_aberration_zero_offset_is_the_identity() {
    let _gpu = common::lock();
    let baseline = scene_pixels(&[], BlendSpace2d::Linear);
    let pixels = scene_pixels(
        &[Effect2d::ChromaticAberration {
            offset_px: 0.0,
            amount: 1.0,
        }],
        BlendSpace2d::Linear,
    );
    for (actual, expected) in pixels.iter().zip(&baseline) {
        assert!(actual.abs_diff(*expected) <= 2);
    }
}

#[test]
fn directional_blur_softens_a_hard_edge() {
    let _gpu = common::lock();
    let effect = Effect2d::DirectionalBlur {
        angle_degrees: 0.0,
        distance_px: 8.0,
    };
    let mut h = harness(BlendSpace2d::Linear);
    h.set_clear_color(wgpu::Color::TRANSPARENT);
    h.push_layer_with_effects(Layer2d::default(), &[effect])
        .expect("push");
    h.draw_shape(ShapeInstance::rect(
        Vec2::new(-16.0, 0.0),
        Vec2::new(32.0, 64.0),
        [1.0; 4],
    ));
    h.pop_layer().expect("pop");
    h.render_frame_blocking();
    let inside = h.read_pixel(8, SIZE / 2)[3];
    let edge = h.read_pixel(SIZE / 2 + 2, SIZE / 2)[3];
    assert_eq!(inside, 255, "the interior must stay opaque: {inside}");
    assert!(
        (1..255).contains(&edge),
        "the edge must be soft outside: {edge}"
    );
}

#[test]
fn radial_blur_fades_toward_its_centre() {
    let _gpu = common::lock();
    let effect = Effect2d::RadialBlur {
        center: [0.5, 0.5],
        strength: 1.0,
    };
    let mut h = harness(BlendSpace2d::Linear);
    h.set_clear_color(wgpu::Color::TRANSPARENT);
    h.push_layer_with_effects(Layer2d::default(), &[effect])
        .expect("push");
    h.draw_shape(ShapeInstance::rect(
        Vec2::new(-16.0, 0.0),
        Vec2::new(32.0, 64.0),
        [1.0; 4],
    ));
    h.pop_layer().expect("pop");
    h.render_frame_blocking();
    let deep_inside = h.read_pixel(8, SIZE / 2)[3];
    let near_edge = h.read_pixel(SIZE / 2 - 2, SIZE / 2)[3];
    assert!(
        deep_inside > 200,
        "deep inside must stay mostly opaque: {deep_inside}"
    );
    assert!(
        near_edge < deep_inside,
        "zoom blur must fade toward the centre edge: {near_edge} vs {deep_inside}"
    );
}

#[test]
fn displacement_shifts_content_from_a_map_layer() {
    let _gpu = common::lock();
    let map_colour = [1.0, 0.5, 0.0, 1.0];
    let mut h = harness(BlendSpace2d::Linear);
    h.set_clear_color(wgpu::Color::TRANSPARENT);
    // Layer 0: an invisible (opacity 0) red map.
    h.push_layer_with_effects(
        Layer2d {
            opacity: 0.0,
            ..Layer2d::default()
        },
        &[],
    )
    .expect("map push");
    h.draw_shape(full_rect(map_colour));
    h.pop_layer().expect("map pop");
    // Layer 1: a small white square displaced by the map.
    h.push_layer_with_effects(
        Layer2d::default(),
        &[Effect2d::Displacement {
            map_layer: 0,
            amount: 12.0,
            scale: [1.0, 1.0],
        }],
    )
    .expect("content push");
    h.draw_shape(ShapeInstance::rect(
        Vec2::ZERO,
        Vec2::new(8.0, 8.0),
        [1.0; 4],
    ));
    h.pop_layer().expect("content pop");
    h.render_frame_blocking();
    let centre = h.read_pixel(SIZE / 2, SIZE / 2);
    let shifted = h.read_pixel(SIZE / 2 - 12, SIZE / 2);
    assert_eq!(centre[3], 0, "the centre moved away: {centre:?}");
    assert_eq!(
        shifted[3], 255,
        "content appears at the offset: {shifted:?}"
    );
}

#[test]
fn a_colour_pass_and_a_lens_pass_work_in_both_blend_spaces() {
    let _gpu = common::lock();
    let exposure = Effect2d::Exposure { ev: 1.0 };
    let vignette = Effect2d::Vignette {
        amount: 1.0,
        radius: 0.2,
        softness: 0.2,
        tint: None,
    };
    for space in [BlendSpace2d::Linear, BlendSpace2d::Srgb] {
        let exposed = flat_pixel(&exposure, [0.25, 0.25, 0.25, 1.0], space);
        assert!(
            within(exposed[0], encode(0.5), 2),
            "{space:?}: exposure should double linear light: {exposed:?}"
        );

        let mut h = harness(space);
        h.set_clear_color(wgpu::Color::TRANSPARENT);
        h.push_layer_with_effects(Layer2d::default(), &[vignette])
            .expect("push");
        h.draw_shape(full_rect([0.5, 0.5, 0.5, 1.0]));
        h.pop_layer().expect("pop");
        h.render_frame_blocking();
        let centre = h.read_pixel(SIZE / 2, SIZE / 2);
        let corner = h.read_pixel(1, 1);
        assert!(
            within(centre[0], encode(0.5), 2),
            "{space:?}: vignette centre exact: {centre:?}"
        );
        assert!(corner[0] < centre[0], "{space:?}: corner darkens");
    }
}

#[test]
fn unknown_side_table_ids_are_typed_errors() {
    let _gpu = common::lock();
    let mut h = harness(BlendSpace2d::Linear);
    let err = h
        .push_layer_with_effects(
            Layer2d::default(),
            &[Effect2d::Curves {
                curves: ferrous_2d::render::CurveLutId2d(999),
            }],
        )
        .expect_err("unknown curve id");
    assert_eq!(
        err,
        ferrous_2d::render::LayerError::InvalidEffect {
            index: 0,
            reason: "curve LUT id is not registered",
        }
    );
    let err = h
        .push_layer_with_effects(
            Layer2d::default(),
            &[Effect2d::Lut {
                lut: ferrous_2d::render::LutId2d(999),
                amount: 1.0,
            }],
        )
        .expect_err("unknown LUT id");
    assert_eq!(
        err,
        ferrous_2d::render::LayerError::InvalidEffect {
            index: 0,
            reason: "3-D LUT id is not registered",
        }
    );
}

#[test]
fn displacement_to_a_missing_layer_is_a_typed_error() {
    let _gpu = common::lock();
    let mut h = harness(BlendSpace2d::Linear);
    let err = h
        .push_layer_with_effects(
            Layer2d::default(),
            &[Effect2d::Displacement {
                map_layer: 0,
                amount: 1.0,
                scale: [1.0, 1.0],
            }],
        )
        .expect_err("no map layer yet");
    assert_eq!(
        err,
        ferrous_2d::render::LayerError::InvalidEffect {
            index: 0,
            reason: "displacement map layer is not a live layer",
        }
    );
}

#[test]
fn cube_parser_accepts_a_tiny_inline_table_and_rejects_bad_ones() {
    let _gpu = common::lock();
    let tiny = "LUT_3D_SIZE 2\n\
                0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1\n";
    let lut = lut_parser::Lut3d::parse_cube(tiny).expect("tiny cube");
    assert_eq!(lut.size(), 2);
    assert_eq!(lut.data().len(), 8);
    assert_eq!(lut.data()[7], [1.0, 1.0, 1.0]);
    assert_eq!(
        lut_parser::Lut3d::parse_cube("LUT_3D_SIZE 1\n0 0 0\n"),
        Err(lut_parser::LutError::InvalidSize { size: 1 })
    );
    assert!(matches!(
        lut_parser::Lut3d::parse_cube("LUT_3D_SIZE 2\n0 0 0\n"),
        Err(lut_parser::LutError::DataCount {
            expected: 8,
            found: 1
        })
    ));
}

#[test]
fn curve_lut_samples_are_monotone() {
    let _gpu = common::lock();
    let curve = Curve2d::from_points(&[(0.0, 0.1), (0.5, 0.6), (1.0, 0.95)]).expect("curve");
    let samples = curve.sample_256();
    for pair in samples.windows(2) {
        assert!(pair[1] >= pair[0], "curve samples must be monotone");
    }
}
