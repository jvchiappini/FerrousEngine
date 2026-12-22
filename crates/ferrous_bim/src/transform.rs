//! Local-origin coordinates for large world positions (UTM, ~7 000 000 m).
//!
//! Geometry is stored relative to a double-precision `LocalOrigin`, so GPU
//! matrices only ever hold small local numbers. Two points a metre apart at
//! 7 000 000 m keep their distance in `f32` without jitter because the
//! subtraction happens in `f64` before the cast.

use glam::Vec3;

/// A double-precision world-space anchor. All render transforms are local to
/// this point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LocalOrigin {
    pub world: [f64; 3],
}

impl Default for LocalOrigin {
    fn default() -> Self {
        Self::new([0.0, 0.0, 0.0])
    }
}

impl LocalOrigin {
    /// Creates an origin at the given double-precision world position.
    pub const fn new(world: [f64; 3]) -> Self {
        Self { world }
    }

    /// Converts a world-space point to local `f32` metres.
    pub fn to_local(&self, world: [f64; 3]) -> Vec3 {
        Vec3::new(
            (world[0] - self.world[0]) as f32,
            (world[1] - self.world[1]) as f32,
            (world[2] - self.world[2]) as f32,
        )
    }

    /// Converts a local point back to double-precision world coordinates.
    pub fn to_world(&self, local: Vec3) -> [f64; 3] {
        [
            self.world[0] + local.x as f64,
            self.world[1] + local.y as f64,
            self.world[2] + local.z as f64,
        ]
    }

    /// Re-centres the origin on a new world point, returning the local shift
    /// that must be added to every existing local position. Computed in `f64`
    /// so repeated re-centring does not accumulate `f32` drift.
    pub fn recenter(&mut self, world: [f64; 3]) -> [f32; 3] {
        let delta = [
            (self.world[0] - world[0]) as f32,
            (self.world[1] - world[1]) as f32,
            (self.world[2] - world[2]) as f32,
        ];
        self.world = world;
        delta
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utm_seven_million_keeps_millimetre_relative_precision() {
        let origin = LocalOrigin::new([500_000.0, 7_000_000.0, 100.0]);
        let a = origin.to_local([500_000.0, 7_000_000.0, 100.0]);
        let b = origin.to_local([500_000.0, 7_000_001.0, 100.0]);
        assert_eq!(a, Vec3::ZERO);
        assert!((b - Vec3::new(0.0, 1.0, 0.0)).length() < 1e-4, "b={b:?}");
    }

    #[test]
    fn roundtrip_and_recenter_at_utm_distance() {
        let mut origin = LocalOrigin::new([300_000.0, 7_000_000.0, 0.0]);
        let world = [300_012.345, 7_000_004.567, 12.0];
        let local = origin.to_local(world);
        let back = origin.to_world(local);
        assert!((back[0] - world[0]).abs() < 1e-3);
        assert!((back[1] - world[1]).abs() < 1e-3);

        let shift = origin.recenter(world);
        let recentered = local + Vec3::from_array(shift);
        assert!(recentered.length() < 1e-3, "recentered={recentered:?}");
    }

    #[test]
    fn local_shift_stays_small_for_far_objects() {
        let origin = LocalOrigin::new([500_000.0, 7_000_000.0, 0.0]);
        let far = origin.to_local([500_100.0, 7_000_050.0, 20.0]);
        assert!(far.x.abs() < 200.0 && far.y.abs() < 200.0);
        assert!((far.z - 20.0).abs() < 1e-4);
    }
}
