//! Progressive GPU path tracer for still, photo-like views.
//!
//! The scene is a list of exact shapes (boards, deformed bars, wires, broken
//! concrete) with procedural materials, so detail is limited by the screen and
//! not by a mesh or an image. Work is split into tiles: the host decides how
//! many tiles fit in a frame, the picture improves while the camera is still
//! and costs nothing once it is finished.
//!
//! Only textures and one uniform buffer are bound, so it runs on WebGPU and on
//! WebGL2 with `EXT_color_buffer_float`.

mod bvh;
mod renderer;
mod scene;
mod targets;

pub use renderer::{shader_sources, Look, PathTracer, Progress, Quality};
pub use scene::{Axis, Layers, Material, PathScene, RibbedSlab};

/// Pinhole camera. The angle is horizontal so wide
/// and tall sheets frame the same width of the piece.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    pub eye: glam::Vec3,
    pub target: glam::Vec3,
    pub fov_x_degrees: f32,
    /// Metres; 0 keeps everything sharp. The target is always in focus.
    pub lens_radius: f32,
}

impl View {
    /// Unit forward, right and up vectors (z is up in the scene).
    pub fn axes(&self) -> [glam::Vec3; 3] {
        let forward = (self.target - self.eye).normalize_or(glam::Vec3::X);
        let right = forward.cross(glam::Vec3::Z).normalize_or(glam::Vec3::Y);
        [forward, right, right.cross(forward)]
    }

    /// Where a point lands in the picture, 0..1 from the top left. Labels and
    /// dimensions are drawn over the picture with it.
    pub fn project(&self, point: glam::Vec3, aspect: f32) -> Option<glam::Vec2> {
        let [forward, right, up] = self.axes();
        let q = point - self.eye;
        let depth = q.dot(forward);
        (depth > 1e-4).then(|| {
            let k = 2.0 * depth * (self.fov_x_degrees.to_radians() / 2.0).tan();
            glam::vec2(0.5 + q.dot(right) / k, 0.5 - q.dot(up) / k / aspect)
        })
    }
}
