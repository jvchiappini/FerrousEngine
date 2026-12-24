//! Deterministic building-like test scene shared by the legacy baseline and
//! the BIM path so both measure exactly the same 5 000 / 20 000 boxes.
//!
//! Every box has a material index in `0..material_count` (repeated materials)
//! and a building-like footprint (slender columns/walls). Positions are laid
//! out on a regular grid with a deterministic LCG for height and material so
//! two runs are identical.

/// One procedural box in the benchmark scene. Coordinates are local metres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TestBox {
    pub center: [f32; 3],
    pub half_extents: [f32; 3],
    pub material: u32,
}

/// Small deterministic LCG (Numerical Recipes constants).
struct Lcg(u32);

impl Lcg {
    fn next_f32(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as f32 / ((1u32 << 24) as f32)
    }
}

/// Generates `count` boxes on a grid, repeated across `material_count`
/// materials. The grid spacing scales so the scene stays compact enough for a
/// single work-camera frame at both 5 000 and 20 000 boxes.
pub fn box_scene(count: usize, material_count: u32) -> Vec<TestBox> {
    let materials = material_count.max(1);
    let side = (count as f64).sqrt().ceil() as usize;
    let spacing = 2.0f32;
    let half_span = (side as f32) * spacing * 0.5;
    let mut rng = Lcg(0x5eed_1234);
    let mut boxes = Vec::with_capacity(count);
    for index in 0..count {
        let gx = (index % side) as f32;
        let gz = (index / side) as f32;
        let x = gx * spacing - half_span;
        let z = gz * spacing - half_span;
        let height = 1.0 + rng.next_f32() * 4.0;
        let width = 0.6 + rng.next_f32() * 0.7;
        let depth = 0.6 + rng.next_f32() * 0.7;
        let material = (index as u32) % materials;
        boxes.push(TestBox {
            center: [x, height * 0.5, z],
            half_extents: [width * 0.5, height * 0.5, depth * 0.5],
            material,
        });
    }
    boxes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scene_is_deterministic_and_uses_repeated_materials() {
        let a = box_scene(5_000, 4);
        let b = box_scene(5_000, 4);
        assert_eq!(a.len(), 5_000);
        assert_eq!(a, b);
        let mut seen = [false; 4];
        for b in &a {
            seen[b.material as usize] = true;
            assert!(b.half_extents[1] > 0.0);
        }
        assert!(seen.iter().all(|s| *s));
    }

    #[test]
    fn scene_20k_is_compact() {
        let boxes = box_scene(20_000, 4);
        assert_eq!(boxes.len(), 20_000);
        let side = (20_000f64).sqrt().ceil() as f32;
        let expected_half = side * 2.0 * 0.5;
        assert!(boxes
            .iter()
            .all(|b| b.center[0].abs() <= expected_half + 1.0));
    }
}
