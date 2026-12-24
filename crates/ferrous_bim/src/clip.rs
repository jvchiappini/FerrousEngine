//! Clipping planes for BIM sections.
//!
//! A plane keeps the half-space `dot(normal, local_point) <= distance` and
//! discards everything on the positive side. Normals are normalized; the
//! renderer supports up to [`MAX_CLIP_PLANES`] simultaneous sections.

use glam::Vec3;

use crate::transform::LocalOrigin;

/// Maximum number of simultaneous clip planes (matches the WGSL uniform array).
pub const MAX_CLIP_PLANES: usize = 8;

/// One clipping plane in local render metres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClipPlane {
    pub normal: Vec3,
    pub distance: f32,
}

impl ClipPlane {
    /// Builds a plane through `point_on_plane` whose normal points toward the
    /// discarded side. A zero normal falls back to `+X`.
    pub fn new(normal: Vec3, point_on_plane: Vec3) -> Self {
        let n = if normal.length_squared() > 1e-12 {
            normal.normalize()
        } else {
            Vec3::X
        };
        Self {
            normal: n,
            distance: n.dot(point_on_plane),
        }
    }

    /// Builds a plane from a double-precision world point, converting it to
    /// the scene's local origin first.
    pub fn from_world(origin: LocalOrigin, normal: Vec3, world_point: [f64; 3]) -> Self {
        Self::new(normal, origin.to_local(world_point))
    }

    /// Positive on the discarded side, negative on the kept side.
    pub fn signed_distance(&self, local_point: Vec3) -> f32 {
        self.normal.dot(local_point) - self.distance
    }

    /// `true` when the point is kept by this plane.
    pub fn keeps(&self, local_point: Vec3) -> bool {
        self.signed_distance(local_point) <= 0.0
    }

    /// GPU uniform layout: `xyz = normal`, `w = distance`.
    pub fn uniform(&self) -> [f32; 4] {
        [
            self.normal.x,
            self.normal.y,
            self.normal.z,
            self.distance,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_negative_side_and_normalizes_normal() {
        let plane = ClipPlane::new(Vec3::new(2.0, 0.0, 0.0), Vec3::new(3.0, 0.0, 0.0));
        assert!((plane.normal - Vec3::X).length() < 1e-6);
        assert!((plane.distance - 3.0).abs() < 1e-6);
        assert!(plane.keeps(Vec3::new(2.0, 10.0, -5.0)));
        assert!(plane.keeps(Vec3::new(3.0, 0.0, 0.0)));
        assert!(!plane.keeps(Vec3::new(3.1, 0.0, 0.0)));
        assert!(plane.signed_distance(Vec3::new(4.0, 0.0, 0.0)) > 0.0);
    }

    #[test]
    fn multiple_planes_cut_a_corner() {
        let a = ClipPlane::new(Vec3::X, Vec3::new(2.0, 0.0, 0.0));
        let b = ClipPlane::new(Vec3::Z, Vec3::new(0.0, 0.0, 2.0));
        assert!(a.keeps(Vec3::new(1.0, 0.0, 1.0)) && b.keeps(Vec3::new(1.0, 0.0, 1.0)));
        assert!(!a.keeps(Vec3::new(3.0, 0.0, 0.0)));
        assert!(!b.keeps(Vec3::new(0.0, 0.0, 3.0)));
        assert!(a.keeps(Vec3::new(0.0, 0.0, 3.0)) && b.keeps(Vec3::new(3.0, 0.0, 0.0)));
    }

    #[test]
    fn world_plane_at_utm_distance_is_local() {
        let origin = LocalOrigin::new([500_000.0, 7_000_000.0, 0.0]);
        let plane = ClipPlane::from_world(
            origin,
            Vec3::new(0.0, 1.0, 0.0),
            [500_000.0, 7_000_010.0, 0.0],
        );
        assert!((plane.distance - 10.0).abs() < 1e-4, "d={}", plane.distance);
        assert!(plane.keeps(Vec3::new(0.0, 9.0, 0.0)));
        assert!(!plane.keeps(Vec3::new(0.0, 11.0, 0.0)));
    }
}
