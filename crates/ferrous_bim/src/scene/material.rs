//! What a surface looks like.

use ferrous_core::scene::AlphaMode;

/// Procedural finish evaluated in world space, only by the realistic look.
/// Generic on purpose: the application decides what it stands for.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Finish {
    /// Size of the largest stain or grain, in metres (0 = plain surface).
    pub grain_m: f32,
    /// How much the colour drifts between stains (0..=1).
    pub mottling: f32,
    /// Depth of the surface relief (0..=1).
    pub relief: f32,
    /// Spacing of raised ribs along swept shapes, in metres (0 = none).
    pub rib_pitch_m: f32,
}

/// Surface material used by BIM elements.
#[derive(Debug, Clone, PartialEq)]
pub struct BimMaterial {
    pub base_color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
    pub emissive: f32,
    pub alpha_mode: AlphaMode,
    pub finish: Finish,
}

impl Default for BimMaterial {
    fn default() -> Self {
        Self {
            base_color: [0.72, 0.72, 0.70, 1.0],
            metallic: 0.0,
            roughness: 0.7,
            emissive: 0.0,
            alpha_mode: AlphaMode::Opaque,
            finish: Finish::default(),
        }
    }
}
