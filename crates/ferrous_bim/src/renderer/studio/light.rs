//! Light directions and per-frame uniform of the realistic look.

use glam::{Mat4, Vec3};

use super::StudioLook;
use crate::uniforms::OPENGL_TO_WGPU;

pub(super) const SHADOW_SIZE: u32 = 2048;
/// Half angle of the sun disc (wider than the real one: a slightly hazy sky).
const SUN_SPREAD: f32 = 0.022;

/// Matches `Studio` in `bim_studio.wgsl`.
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct StudioUniform {
    pub sun_view_proj: [[f32; 4]; 4],
    pub sky_view_proj: [[f32; 4]; 4],
    pub sun_dir: [f32; 4],
    pub sun_color: [f32; 4],
    pub sky_dir: [f32; 4],
    pub zenith: [f32; 4],
    pub horizon: [f32; 4],
    pub ground: [f32; 4],
    pub floor_disc: [f32; 4],
    pub floor_color: [f32; 4],
    pub section: [f32; 4],
    pub section_stone: [f32; 4],
}

/// Radical inverse: an even, repeatable spread of samples.
pub(super) fn halton(mut index: u32, base: u32) -> f32 {
    let (mut value, mut fraction) = (0.0, 1.0);
    while index > 0 {
        fraction /= base as f32;
        value += fraction * (index % base) as f32;
        index /= base;
    }
    value
}

/// Orthographic view of the bounding sphere from `to_light`.
fn light_view_proj(center: Vec3, radius: f32, to_light: Vec3) -> Mat4 {
    let up = if to_light.y.abs() > 0.95 {
        Vec3::Z
    } else {
        Vec3::Y
    };
    let view = Mat4::look_at_rh(center + to_light * radius * 2.0, center, up);
    let proj = Mat4::orthographic_rh_gl(-radius, radius, -radius, radius, 0.0, radius * 4.0);
    OPENGL_TO_WGPU * proj * view
}

fn around(axis: Vec3, spread: f32, u: f32, v: f32) -> Vec3 {
    let (side, other) = axis.any_orthonormal_pair();
    let (radius, turn) = (spread * u.sqrt(), v * std::f32::consts::TAU);
    (axis + side * radius * turn.cos() + other * radius * turn.sin()).normalize()
}

/// Luminance reflected by a white, open floor: what counts as no shadow.
/// Mirrors `light_surface` in `bim_studio.wgsl`.
fn open_floor_light(look: &StudioLook, steady: bool) -> f32 {
    let lum = |c: [f32; 3]| c[0] * 0.2126 + c[1] * 0.7152 + c[2] * 0.0722;
    let (zenith, horizon) = (lum(look.zenith), lum(look.horizon));
    let sky = |y: f32| {
        let t = (y / 0.8).clamp(0.0, 1.0);
        horizon + (zenith - horizon) * t * t * (3.0 - 2.0 * t)
    };
    let sun = Vec3::from_array(look.to_sun)
        .normalize_or(Vec3::Y)
        .y
        .max(0.0);
    let direct = lum(look.sun_color) * sun * 0.96 / std::f32::consts::PI;
    if steady {
        return direct + sky(0.8) * 0.75 * 0.8 + zenith * 0.75 * 0.55;
    }
    // Mean of 4 · sky · cosine over the sphere.
    let steps = 32;
    let mean = (0..steps)
        .map(|i| (i as f32 + 0.5) / steps as f32)
        .map(|y| 2.0 * sky(y) * y)
        .sum::<f32>();
    direct + mean / steps as f32
}

/// What the lights need to know about the scene.
#[derive(Debug, Clone, Copy)]
pub(super) struct Subject {
    pub center: Vec3,
    pub radius: f32,
    /// Height of the floor, if one is drawn.
    pub floor: Option<f32>,
}

/// Uniform of frame `sample`: 0 is the steady frame shown while the camera
/// moves; the next ones each look from a different sky direction.
pub(super) fn uniform(
    look: &StudioLook,
    subject: &Subject,
    sample: u32,
    page: f32,
) -> StudioUniform {
    let sun = Vec3::from_array(look.to_sun).normalize_or(Vec3::Y);
    let (sun_dir, sky_dir, sky_weight, fill) = if sample == 0 {
        // From the side opposite to the sun, high: reads the shaded faces.
        let steady = Vec3::new(-sun.x * 0.6, 0.9, -sun.z * 0.6 + 0.3).normalize();
        (sun, steady, 0.75, 0.75)
    } else {
        let (u, v) = (halton(sample, 11), halton(sample, 13));
        let y = 1.0 - 2.0 * halton(sample, 5);
        let (flat, turn) = (
            (1.0 - y * y).max(0.0).sqrt(),
            halton(sample, 7) * std::f32::consts::TAU,
        );
        let sky = Vec3::new(flat * turn.cos(), y, flat * turn.sin());
        // Uniform over the sphere: 4π / π.
        (around(sun, SUN_SPREAD, u, v), sky, 4.0, 0.0)
    };
    let radius = subject.radius;
    let vec4 = |c: [f32; 3], w: f32| [c[0], c[1], c[2], w];
    let texel_m = 2.0 * radius / SHADOW_SIZE as f32;
    StudioUniform {
        sun_view_proj: light_view_proj(subject.center, radius, sun_dir).to_cols_array_2d(),
        sky_view_proj: light_view_proj(subject.center, radius, sky_dir).to_cols_array_2d(),
        sun_dir: vec4(sun_dir.to_array(), texel_m * 1.2),
        sun_color: vec4(look.sun_color, 0.0),
        sky_dir: vec4(sky_dir.to_array(), sky_weight),
        zenith: vec4(look.zenith, fill),
        horizon: vec4(look.horizon, open_floor_light(look, sample == 0)),
        ground: vec4(look.ground, 0.0),
        floor_disc: [
            subject.center.x,
            subject.floor.unwrap_or(0.0),
            subject.center.z,
            radius * super::FLOOR_REACH,
        ],
        // On a dark page a shadow would not show: the floor is lit instead.
        floor_color: vec4(look.floor_color, f32::from(page > 0.25)),
        section: vec4(look.section_color, look.section_stone_m),
        section_stone: vec4(look.section_stone_color, 1.0 / SHADOW_SIZE as f32),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sky_directions_cover_the_whole_sphere_evenly() {
        let look = StudioLook::default();
        let subject = Subject {
            center: Vec3::ZERO,
            radius: 2.0,
            floor: None,
        };
        let mut mean = Vec3::ZERO;
        for sample in 1..=StudioLook::default().samples {
            let u = uniform(&look, &subject, sample, 1.0);
            mean += Vec3::new(u.sky_dir[0], u.sky_dir[1], u.sky_dir[2]);
            assert!(
                Vec3::new(u.sun_dir[0], u.sun_dir[1], u.sun_dir[2])
                    .dot(Vec3::from_array(look.to_sun).normalize())
                    > 0.999
            );
        }
        assert!((mean / look.samples as f32).length() < 0.08, "{mean}");
    }

    #[test]
    fn the_subject_fits_the_light_view_from_any_direction() {
        let center = Vec3::new(4.0, 1.0, -2.0);
        for dir in [
            Vec3::Y,
            Vec3::NEG_Y,
            Vec3::X,
            Vec3::new(1.0, 2.0, 3.0).normalize(),
        ] {
            let m = light_view_proj(center, 3.0, dir);
            for axis in [Vec3::X, Vec3::Y, Vec3::Z, dir] {
                let p = m.project_point3(center + axis * 2.99);
                assert!(
                    p.x.abs() <= 1.0 && p.y.abs() <= 1.0 && (0.0..=1.0).contains(&p.z),
                    "{p}"
                );
            }
        }
    }
}
