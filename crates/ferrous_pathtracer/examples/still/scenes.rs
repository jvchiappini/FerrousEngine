//! The demo pieces: a ribbed slab before and after pouring.

use ferrous_pathtracer::{Axis, Material, PathScene, RibbedSlab};
use glam::{vec3, Vec3};

const SPACING: f32 = 0.50;
const RIB: f32 = 0.12;
const RIB_H: f32 = 0.24;
const TOTAL_H: f32 = 0.32;
const RIBS: u32 = 4;
const IN_RIB: [f32; 2] = [0.033, 0.087];
const MAIN: f32 = 0.016;
const CROSS: f32 = 0.008;
const Z_LOW: f32 = 0.033;
const Z_TOP: f32 = 0.279;
const Z_CROSS: f32 = 0.291;
const PLANK: f32 = 0.025;

/// Layers of the demo pieces, in the order the page lists them.
pub const CONCRETE: u8 = 0;
pub const BOARDS: u8 = 1;
pub const PANS: u8 = 2;
pub const LOW_BARS: u8 = 3;
pub const TOP_BARS: u8 = 4;
pub const CROSS_BARS: u8 = 5;
pub const TIES: u8 = 6;

struct Rng(u32);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as f32 / 16_777_216.0
    }
}

fn rib_bars() -> impl Iterator<Item = f32> {
    (0..RIBS).flat_map(|i| IN_RIB.map(|p| i as f32 * SPACING + p))
}

/// Tie wire around a crossing: two diagonals and the twisted tail.
fn tie(s: &mut PathScene, x: f32, y: f32) {
    let (a, b, w) = (CROSS / 2.0 + 0.004, MAIN / 2.0 + 0.004, 0.0016);
    let z = Z_CROSS - CROSS / 2.0;
    let low = Z_CROSS - CROSS / 2.0 - MAIN / 2.0;
    for side in [1.0, -1.0] {
        let (p, q) = (vec3(x - a, y - b * side, z), vec3(x + a, y + b * side, z));
        let c = vec3(x, y, Z_CROSS + CROSS / 2.0 + 0.0008 + 0.0006 * (side + 1.0));
        s.wire(p, c, w);
        s.wire(c, q, w);
        s.wire(p, vec3(p.x, p.y, low), w);
    }
    let end = vec3(x + a, y + b, z);
    s.wire(end, end + vec3(0.007, 0.010, 0.012), w);
    s.wire(end + vec3(0.001, 0.002, 0.0), end + vec3(0.012, 0.006, 0.013), w);
}

pub fn formwork() -> PathScene {
    let mut s = PathScene::new();
    let mut rng = Rng(7);
    let width = (RIBS - 1) as f32 * SPACING + RIB;
    let (length, board) = (2.55, 0.145);
    s.on_layer(BOARDS);
    let mut x = -0.27;
    while x < length + 0.1 {
        let wood = Material::Wood { seed: rng.next(), grain: Axis::Y };
        let dz = -0.0012 * rng.next();
        let (from, to) = (-0.16 - 0.018 * rng.next(), width + 0.15 + 0.018 * rng.next());
        s.block(vec3(x, from, dz - PLANK), vec3(x + board - 0.0022, to, dz), 0.0022, wood);
        for (y, q) in [(-0.09, 0.03), (-0.09, 0.11), (width + 0.09, 0.03), (width + 0.09, 0.11)] {
            let p = vec3(x + q + 0.008 * (rng.next() - 0.5), y + 0.01 * (rng.next() - 0.5), dz - 0.0022);
            s.wire(p, p + Vec3::X * 1e-4, 0.0072);
        }
        x += board;
    }
    for (y, from) in [(-PLANK, -0.02), (width, 0.95)] {
        for (z, h) in [(0.0, 0.158), (0.1595, TOTAL_H - 0.1595)] {
            let wood = Material::Wood { seed: rng.next(), grain: Axis::X };
            s.block(vec3(from - 0.05 * rng.next(), y, z), vec3(length, y + PLANK, z + h), 0.002, wood);
        }
    }
    for i in 0..RIBS - 1 {
        let y = i as f32 * SPACING + RIB;
        s.on_layer(PANS);
        for k in 0..4 {
            let x = 0.10 + k as f32 * 0.60;
            s.block(vec3(x, y + 0.0008, 0.0), vec3(x + 0.596, y + SPACING - RIB - 0.0008, RIB_H), 0.007, Material::Pan);
        }
    }
    for y in rib_bars() {
        s.on_layer(LOW_BARS).bar(vec3(-0.12 + 0.02 * rng.next(), y, Z_LOW), Axis::X, length + 0.1, MAIN);
        s.on_layer(TOP_BARS).bar(vec3(0.80, y, Z_TOP), Axis::X, length - 0.80, MAIN);
        s.on_layer(TIES);
        for k in 0..5 {
            let x = 0.02 + 0.05 * (y * 20.0).fract() + k as f32 * 0.62;
            s.block(vec3(x, y - 0.013, 0.0), vec3(x + 0.028, y + 0.013, Z_LOW - MAIN * 0.485), 0.003, Material::Mortar);
        }
    }
    for k in 0..6 {
        let x = 1.0 + k as f32 * 0.30;
        s.on_layer(CROSS_BARS).bar(vec3(x, 0.025, Z_CROSS), Axis::Y, width - 0.05, CROSS);
        s.on_layer(TIES);
        rib_bars().for_each(|y| tie(&mut s, x, y));
        for i in 0..RIBS - 1 {
            let y = i as f32 * SPACING + (SPACING + RIB) / 2.0;
            s.block(vec3(x - 0.012, y - 0.02, RIB_H), vec3(x + 0.012, y + 0.02, Z_CROSS - CROSS / 2.0), 0.003, Material::Mortar);
        }
    }
    s
}

pub fn slab() -> PathScene {
    let mut s = PathScene::new();
    let piece = RibbedSlab { length: 2.5, ribs: RIBS, rib_spacing: SPACING, rib_width: RIB, rib_height: RIB_H, total_height: TOTAL_H, rib_cut: 0.62, top_cut: 1.12 };
    s.on_layer(CONCRETE).ribbed_slab(&piece);
    for y in rib_bars() {
        s.on_layer(LOW_BARS).bar(vec3(0.16, y, Z_LOW), Axis::X, 2.2, MAIN);
        s.on_layer(TOP_BARS).bar(vec3(0.0, y, Z_TOP), Axis::X, 2.3, MAIN);
    }
    for k in 0..8 {
        let x = 0.13 + k as f32 * 0.30;
        s.on_layer(CROSS_BARS).bar(vec3(x, 0.025, Z_CROSS), Axis::Y, piece.width() - 0.05, CROSS);
        if x < piece.top_cut {
            s.on_layer(TIES);
            rib_bars().for_each(|y| tie(&mut s, x, y));
        }
    }
    s
}
