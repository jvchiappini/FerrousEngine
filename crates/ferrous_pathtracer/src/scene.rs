//! Shapes and materials, in metres with z up.

use glam::{vec3, Vec3};

use crate::bvh;

/// Lengthwise direction of a bar or of the grain of a board.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
}

/// Procedural materials. The numbers match `shaders/materials.wgsl`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Material {
    /// Softwood board; every `seed` (0..1) is a different plank.
    Wood { seed: f32, grain: Axis },
    Pan,
    Steel,
    Wire,
    Concrete,
    Mortar,
    Floor,
}

impl Material {
    fn code(self) -> f32 {
        match self {
            Self::Wood { .. } => 0.0,
            Self::Pan => 1.0,
            Self::Steel => 2.0,
            Self::Wire => 3.0,
            Self::Concrete => 4.0,
            Self::Mortar => 5.0,
            Self::Floor => 6.0,
        }
    }
}

/// One-way ribbed slab with the front broken away to show the bars.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RibbedSlab {
    pub length: f32,
    pub ribs: u32,
    pub rib_spacing: f32,
    pub rib_width: f32,
    pub rib_height: f32,
    pub total_height: f32,
    /// Where the ribs and the top slab break, from the front.
    pub rib_cut: f32,
    pub top_cut: f32,
}

impl RibbedSlab {
    pub fn width(&self) -> f32 {
        self.ribs.saturating_sub(1) as f32 * self.rib_spacing + self.rib_width
    }
}

/// How far the broken face may move from its cut, see `broken` in the shader.
const FRACTURE_REACH: f32 = 0.17;
/// The ribs of a deformed bar stand out of its nominal radius.
const BAR_REACH: f32 = 1.07;

#[derive(Debug, Clone, Copy)]
pub(crate) struct Prim {
    pub texels: [[f32; 4]; 3],
    pub lo: Vec3,
    pub hi: Vec3,
    layer: u8,
}

/// Which layers are drawn, one bit per layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Layers(pub u32);

impl Layers {
    pub const ALL: Self = Self(u32::MAX);
    pub const MAX: u8 = 32;

    pub fn with(self, layer: u8, visible: bool) -> Self {
        let bit = 1u32.checked_shl(layer.into()).unwrap_or(0);
        Self(if visible { self.0 | bit } else { self.0 & !bit })
    }

    pub fn has(self, layer: u8) -> bool {
        1u32.checked_shl(layer.into()).is_some_and(|bit| self.0 & bit != 0)
    }
}

#[derive(Debug, Clone, Default)]
pub struct PathScene {
    prims: Vec<Prim>,
    layer: u8,
}

impl PathScene {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.prims.len()
    }

    pub fn is_empty(&self) -> bool {
        self.prims.is_empty()
    }

    /// Layer of the shapes added from now on (below `Layers::MAX`).
    pub fn on_layer(&mut self, layer: u8) -> &mut Self {
        self.layer = layer.min(Layers::MAX - 1);
        self
    }

    fn push(&mut self, (a, kind): (Vec3, f32), (b, r): (Vec3, f32), extra: f32, material: Material, (lo, hi): (Vec3, Vec3)) {
        let (seed, grain) = match material {
            Material::Wood { seed, grain } => (seed, if grain == Axis::Y { 1.0 } else { 0.0 }),
            _ => (0.0, 0.0),
        };
        let texels = [a.extend(kind).to_array(), b.extend(r).to_array(), [extra, material.code(), seed, grain]];
        self.prims.push(Prim { texels, lo, hi, layer: self.layer });
    }

    /// Box between two corners with softened edges of `bevel` metres.
    pub fn block(&mut self, lo: Vec3, hi: Vec3, bevel: f32, material: Material) {
        let (lo, hi) = (lo.min(hi), lo.max(hi));
        self.push((lo, 0.0), (hi, bevel.max(1e-5)), 0.0, material, (lo, hi));
    }

    /// Straight deformed bar from `start`, `length` metres along `axis`.
    pub fn bar(&mut self, start: Vec3, axis: Axis, length: f32, diameter: f32) {
        let (kind, along) = match axis {
            Axis::X => (1.0, Vec3::X),
            Axis::Y => (2.0, Vec3::Y),
        };
        let r = diameter / 2.0;
        let reach = (Vec3::ONE - along) * r * BAR_REACH;
        let bounds = (start - reach, start + along * length + reach);
        self.push((start, kind), (Vec3::ZERO, r), length, Material::Steel, bounds);
    }

    /// Plain round wire or nail between two points.
    pub fn wire(&mut self, a: Vec3, b: Vec3, diameter: f32) {
        let r = diameter / 2.0;
        self.push((a, 3.0), (b, r), 0.0, Material::Wire, (a.min(b) - r, a.max(b) + r));
    }

    pub fn ribbed_slab(&mut self, s: &RibbedSlab) {
        let bounds = (
            vec3(s.rib_cut.min(s.top_cut) - FRACTURE_REACH, 0.0, 0.0),
            vec3(s.length, s.width(), s.total_height),
        );
        self.push(
            (vec3(s.rib_cut, s.top_cut, s.length), 4.0),
            (vec3(s.rib_spacing, s.rib_width, s.rib_height), s.total_height),
            s.ribs as f32,
            Material::Concrete,
            bounds,
        );
    }

    /// Endless white floor that receives the shadows.
    pub fn floor(&mut self, z: f32) {
        self.block(vec3(-60.0, -60.0, z - 1.0), vec3(60.0, 60.0, z), 1e-4, Material::Floor);
    }

    /// Texels for the GPU: the tree first and then the shapes. Hidden layers
    /// are left out, so they neither cast a shadow nor cost anything.
    pub(crate) fn pack(&self, visible: Layers) -> Packed {
        let prims: Vec<Prim> = self.prims.iter().filter(|p| visible.has(p.layer)).copied().collect();
        let nodes = bvh::build(&prims);
        let node_count = nodes.len() as u32 / 2;
        let mut texels = nodes;
        let first_prim = texels.len() as u32;
        texels.extend(prims.iter().flat_map(|p| p.texels));
        Packed { texels, node_count, first_prim }
    }
}

pub(crate) struct Packed {
    pub texels: Vec<[f32; 4]>,
    pub node_count: u32,
    pub first_prim: u32,
}
