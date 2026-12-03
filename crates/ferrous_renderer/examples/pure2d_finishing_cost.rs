//! 1920x1080 cost harness for the Pure2D finishing passes.
//!
//! Renders one full-target layer per pass for 30 frames, waits for the GPU
//! (`render_frame_blocking`) and prints the median milliseconds.  The existing
//! Gaussian blur chain is measured once as a reference.  Run from the engine
//! repository root:
//!
//! ```text
//! cargo run -p ferrous_renderer --example pure2d_finishing_cost --release
//! ```
//!
//! There is no golden output; the numbers are comparative only.

use std::time::Instant;

use ferrous_2d::render::{
    finishing_default, BlendSpace2d, Curve2d, Effect2d, FinishingKind2d, Layer2d, Lut3dData2d,
    ShapeInstance,
};
use ferrous_renderer::headless::{Pure2dHarness, DEFAULT_FORMAT};
use glam::Vec2;

const WIDTH: u32 = 1920;
const HEIGHT: u32 = 1080;
const FRAMES: usize = 30;
const WARMUP: usize = 2;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut harness = Pure2dHarness::new(WIDTH, HEIGHT, DEFAULT_FORMAT)?;
    harness
        .renderer_mut()
        .set_blend_space_2d(BlendSpace2d::Linear);
    harness.set_clear_color(wgpu::Color {
        r: 0.05,
        g: 0.06,
        b: 0.08,
        a: 1.0,
    });

    let identity = Curve2d::identity();
    let curves = harness
        .renderer_mut()
        .register_curve_lut_2d(&identity, &identity, &identity, &identity);
    let lut = harness
        .renderer_mut()
        .register_lut_3d_2d(&Lut3dData2d::identity());

    let mut rows: Vec<(&str, Effect2d)> = FinishingKind2d::ALL
        .iter()
        .map(|&kind| (kind.label(), effect_for(kind, curves, lut)))
        .collect();
    // Reorder so displacement, which needs a map layer, stays last.
    rows.sort_by_key(|(label, _)| *label == "displacement");
    rows.push(("blur (reference)", Effect2d::Blur { radius: 16.0 }));

    let mut total = 0.0_f64;
    let mut finishing_total = 0.0_f64;
    let mut reference = 0.0_f64;
    println!("{:<22} {:>10}", "pass", "median ms");
    for (label, effect) in rows {
        let median = measure(&mut harness, effect);
        println!("{label:<22} {median:>10.3}");
        if label == "blur (reference)" {
            reference = median;
        } else {
            finishing_total += median;
        }
        total += median;
    }
    println!("{:<22} {:>10.3}", "finishing total", finishing_total);
    println!("{:<22} {:>10.3}", "blur reference", reference);
    println!("{:<22} {:>10.3}", "grand total", total);
    Ok(())
}

fn effect_for(
    kind: FinishingKind2d,
    curves: ferrous_2d::render::CurveLutId2d,
    lut: ferrous_2d::render::LutId2d,
) -> Effect2d {
    match kind {
        // Give the colour passes a non-neutral but cheap setting.
        FinishingKind2d::Curves => Effect2d::Curves { curves },
        FinishingKind2d::Lut => Effect2d::Lut { lut, amount: 1.0 },
        FinishingKind2d::Exposure => Effect2d::Exposure { ev: 0.5 },
        FinishingKind2d::Grain => Effect2d::Grain {
            seed: 7,
            size: 2.0,
            amount: 0.5,
        },
        FinishingKind2d::Noise => Effect2d::Noise {
            seed: 7,
            scale: 8.0,
            amount: 0.5,
            monochrome: true,
        },
        FinishingKind2d::Vignette => Effect2d::Vignette {
            amount: 0.8,
            radius: 0.35,
            softness: 0.3,
            tint: None,
        },
        FinishingKind2d::ChromaticAberration => Effect2d::ChromaticAberration {
            offset_px: 6.0,
            amount: 1.0,
        },
        FinishingKind2d::DirectionalBlur => Effect2d::DirectionalBlur {
            angle_degrees: 30.0,
            distance_px: 12.0,
        },
        FinishingKind2d::RadialBlur => Effect2d::RadialBlur {
            center: [0.5, 0.5],
            strength: 0.25,
        },
        FinishingKind2d::Displacement => Effect2d::Displacement {
            map_layer: 0,
            amount: 8.0,
            scale: [1.0, 1.0],
        },
        other => finishing_default(other),
    }
}

fn measure(harness: &mut Pure2dHarness, effect: Effect2d) -> f64 {
    for _ in 0..WARMUP {
        render_once(harness, effect);
    }
    let mut samples = Vec::with_capacity(FRAMES);
    for _ in 0..FRAMES {
        let start = Instant::now();
        render_once(harness, effect);
        samples.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    samples.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    samples[samples.len() / 2]
}

fn render_once(harness: &mut Pure2dHarness, effect: Effect2d) {
    harness.begin_frame();
    if matches!(effect, Effect2d::Displacement { .. }) {
        // Layer 0: invisible displacement map.
        harness
            .push_layer_with_effects(
                Layer2d {
                    opacity: 0.0,
                    ..Layer2d::default()
                },
                &[],
            )
            .expect("map layer");
        harness.draw_shape(ShapeInstance::rect(
            Vec2::ZERO,
            Vec2::splat(WIDTH as f32),
            [1.0, 0.0, 0.0, 1.0],
        ));
        harness.pop_layer().expect("map pop");
        harness
            .push_layer_with_effects(Layer2d::default(), &[effect])
            .expect("content layer");
    } else {
        harness
            .push_layer_with_effects(Layer2d::default(), &[effect])
            .expect("layer");
    }
    draw_content(harness);
    harness.pop_layer().expect("pop");
    harness.render_frame_blocking();
}

fn draw_content(harness: &mut Pure2dHarness) {
    let half = Vec2::new(WIDTH as f32 * 0.5, HEIGHT as f32 * 0.5);
    harness.draw_shape(ShapeInstance::rect(
        Vec2::ZERO,
        Vec2::new(WIDTH as f32, HEIGHT as f32),
        [0.15, 0.18, 0.24, 1.0],
    ));
    harness.draw_shape(ShapeInstance::rounded_rect(
        Vec2::new(-half.x * 0.3, 0.0),
        Vec2::new(640.0, 360.0),
        24.0,
        [0.88, 0.91, 0.96, 1.0],
    ));
    harness.draw_shape(ShapeInstance::circle(
        Vec2::new(half.x * 0.3, 0.0),
        200.0,
        [0.95, 0.45, 0.2, 1.0],
    ));
}
