//! Pure-math work camera for BIM navigation.
//!
//! The camera orbits a pivot (`target`), pans in the pivot plane, zooms toward
//! the world point under the cursor, frames an AABB and switches between
//! perspective and orthographic without a scale jump at the pivot. Standard
//! norm views (front/back/left/right/top/bottom + isometric) are exact.
//!
//! All functions are pure CPU math and are covered by unit tests; the renderer
//! consumes the result through `to_core_camera()`.

use ferrous_core::scene::camera::Projection;
use ferrous_core::scene::Camera;
use glam::{Mat4, Vec2, Vec3};

use crate::uniforms::OPENGL_TO_WGPU;

const MAX_PITCH: f32 = std::f32::consts::FRAC_PI_2 - 1e-3;
const MIN_DISTANCE: f32 = 1e-3;
const MAX_DISTANCE: f32 = 1e7;

/// Projection type used by the work camera.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectionMode {
    Perspective,
    Orthographic,
}

/// Named norm views.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StandardView {
    Front,
    Back,
    Left,
    Right,
    Top,
    Bottom,
    Iso,
}

/// Orbit work camera around a pivot point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BimCamera {
    target: Vec3,
    distance: f32,
    yaw: f32,
    pitch: f32,
    up: Vec3,
    fov_y: f32,
    near: f32,
    far: f32,
    aspect: f32,
    projection: ProjectionMode,
    ortho_height: f32,
}

impl BimCamera {
    /// Creates a perspective isometric-style camera framing a 20 m target.
    pub fn new(aspect: f32) -> Self {
        let fov_y = 45.0f32.to_radians();
        let distance = 20.0;
        let mut camera = Self {
            target: Vec3::ZERO,
            distance,
            yaw: 45.0f32.to_radians(),
            pitch: (1.0f32 / 3.0f32.sqrt()).asin(),
            up: Vec3::Y,
            fov_y,
            near: 0.1,
            far: 10_000.0,
            aspect: aspect.max(1e-4),
            projection: ProjectionMode::Perspective,
            ortho_height: 0.0,
        };
        camera.ortho_height = camera.matched_ortho_height();
        camera
    }

    pub fn target(&self) -> Vec3 {
        self.target
    }
    pub fn distance(&self) -> f32 {
        self.distance
    }
    pub fn yaw(&self) -> f32 {
        self.yaw
    }
    pub fn pitch(&self) -> f32 {
        self.pitch
    }
    pub fn fov_y(&self) -> f32 {
        self.fov_y
    }
    pub fn near(&self) -> f32 {
        self.near
    }
    pub fn far(&self) -> f32 {
        self.far
    }
    pub fn aspect(&self) -> f32 {
        self.aspect
    }
    pub fn projection(&self) -> ProjectionMode {
        self.projection
    }
    pub fn ortho_height(&self) -> f32 {
        self.ortho_height
    }

    pub fn set_target(&mut self, target: Vec3) {
        self.target = target;
    }
    pub fn set_distance(&mut self, distance: f32) {
        self.distance = distance.clamp(MIN_DISTANCE, MAX_DISTANCE);
    }
    pub fn set_aspect(&mut self, aspect: f32) {
        self.aspect = aspect.max(1e-4);
    }
    pub fn set_near_far(&mut self, near: f32, far: f32) {
        self.near = near.max(1e-4);
        self.far = far.max(self.near + 1e-4);
    }
    pub fn set_fov_degrees(&mut self, degrees: f32) {
        self.fov_y = degrees.clamp(5.0, 150.0).to_radians();
        self.ortho_height = self.matched_ortho_height();
    }

    fn offset(&self) -> Vec3 {
        let cp = self.pitch.cos();
        Vec3::new(
            self.yaw.sin() * cp,
            self.pitch.sin(),
            self.yaw.cos() * cp,
        ) * self.distance
    }

    /// World-space eye position derived from the pivot, yaw, pitch and distance.
    pub fn eye(&self) -> Vec3 {
        self.target + self.offset()
    }

    /// Unit vector pointing from the eye toward the pivot.
    pub fn forward(&self) -> Vec3 {
        (-self.offset()).normalize_or_zero()
    }

    /// Unit screen-right vector in world space.
    pub fn right(&self) -> Vec3 {
        self.forward().cross(self.up).normalize_or_zero()
    }

    /// Unit screen-up vector perpendicular to forward and right.
    pub fn up_vec(&self) -> Vec3 {
        self.right().cross(self.forward()).normalize_or_zero()
    }

    pub fn view_matrix(&self) -> Mat4 {
        Mat4::look_at_rh(self.eye(), self.target, self.up)
    }

    /// Perspective/orthographic projection corrected for WebGPU `[0, 1]` depth.
    pub fn projection_matrix(&self) -> Mat4 {
        let proj = match self.projection {
            ProjectionMode::Perspective => {
                Mat4::perspective_rh(self.fov_y, self.aspect, self.near, self.far)
            }
            ProjectionMode::Orthographic => {
                let hh = self.ortho_height * 0.5;
                let hw = hh * self.aspect;
                Mat4::orthographic_rh(-hw, hw, -hh, hh, self.near, self.far)
            }
        };
        OPENGL_TO_WGPU * proj
    }

    /// View-projection matrix ready for the BIM shader.
    pub fn view_proj(&self) -> Mat4 {
        self.projection_matrix() * self.view_matrix()
    }

    /// Orbit around the pivot: `delta_yaw`/`delta_pitch` are radians.
    pub fn orbit(&mut self, delta_yaw: f32, delta_pitch: f32) {
        self.yaw += delta_yaw;
        self.pitch = (self.pitch + delta_pitch).clamp(-MAX_PITCH, MAX_PITCH);
        self.up = Vec3::Y;
    }

    /// Pans the pivot (and eye) by a mouse delta in pixels. Dragging right
    /// moves the scene right, dragging down moves the scene down.
    pub fn pan_pixels(&mut self, dx: f32, dy: f32, viewport: Vec2) {
        if viewport.y <= 0.0 {
            return;
        }
        let visible_height = match self.projection {
            ProjectionMode::Perspective => 2.0 * self.distance * (self.fov_y * 0.5).tan(),
            ProjectionMode::Orthographic => self.ortho_height,
        };
        let world_per_pixel = visible_height / viewport.y;
        self.target += self.right() * (-dx * world_per_pixel)
            + self.up_vec() * (dy * world_per_pixel);
    }

    /// Zooms by `factor` (< 1 zooms in) around the world point under the
    /// cursor, keeping that point fixed on screen.
    pub fn zoom_at_pixel(&mut self, cursor: Vec2, viewport: Vec2, factor: f32) {
        if !factor.is_finite() || factor <= 0.0 || viewport.x <= 0.0 || viewport.y <= 0.0 {
            return;
        }
        let pivot = self.point_on_pivot_plane(cursor, viewport);
        self.target = pivot + (self.target - pivot) * factor;
        self.distance = (self.distance * factor).clamp(MIN_DISTANCE, MAX_DISTANCE);
        self.ortho_height = (self.ortho_height * factor).clamp(MIN_DISTANCE, MAX_DISTANCE * 2.0);
    }

    /// World point on the plane through `target` perpendicular to `forward`
    /// under the given screen pixel.
    pub fn point_on_pivot_plane(&self, cursor: Vec2, viewport: Vec2) -> Vec3 {
        let (origin, dir) = self.screen_ray(cursor, viewport);
        let denom = dir.dot(self.forward());
        if denom.abs() < 1e-6 {
            return self.target;
        }
        let t = (self.target - origin).dot(self.forward()) / denom;
        origin + dir * t
    }

    /// Screen-pixel ray `(origin, unit_direction)`.
    pub fn screen_ray(&self, cursor: Vec2, viewport: Vec2) -> (Vec3, Vec3) {
        let ndc = Vec2::new(
            cursor.x / viewport.x * 2.0 - 1.0,
            1.0 - cursor.y / viewport.y * 2.0,
        );
        let f = self.forward();
        let r = self.right();
        let u = self.up_vec();
        match self.projection {
            ProjectionMode::Perspective => {
                let tan_half = (self.fov_y * 0.5).tan();
                let dir = (f + r * ndc.x * self.aspect * tan_half + u * ndc.y * tan_half)
                    .normalize_or_zero();
                (self.eye(), dir)
            }
            ProjectionMode::Orthographic => {
                let half_h = self.ortho_height * 0.5;
                let origin =
                    self.eye() + r * (ndc.x * half_h * self.aspect) + u * (ndc.y * half_h);
                (origin, f)
            }
        }
    }

    fn matched_ortho_height(&self) -> f32 {
        2.0 * self.distance * (self.fov_y * 0.5).tan()
    }

    /// Switches projection preserving the apparent scale at the pivot.
    pub fn set_projection(&mut self, mode: ProjectionMode) {
        if mode == self.projection {
            return;
        }
        match (self.projection, mode) {
            (ProjectionMode::Perspective, ProjectionMode::Orthographic) => {
                self.ortho_height = self.matched_ortho_height();
            }
            (ProjectionMode::Orthographic, ProjectionMode::Perspective) => {
                let tan_half = (self.fov_y * 0.5).tan().max(1e-6);
                self.distance =
                    (self.ortho_height / (2.0 * tan_half)).clamp(MIN_DISTANCE, MAX_DISTANCE);
            }
            _ => {}
        }
        self.projection = mode;
    }

    /// Toggles perspective ↔ orthographic.
    pub fn toggle_projection(&mut self) {
        let next = match self.projection {
            ProjectionMode::Perspective => ProjectionMode::Orthographic,
            ProjectionMode::Orthographic => ProjectionMode::Perspective,
        };
        self.set_projection(next);
    }

    /// Frames an AABB (`min`/`max` in local metres) keeping the current
    /// orientation and updating near/far planes around it.
    pub fn frame_box(&mut self, min: Vec3, max: Vec3) {
        let center = (min + max) * 0.5;
        let half = ((max - min) * 0.5).abs();
        let radius = half.length().max(1e-4);
        self.target = center;
        let margin = 1.08;
        let half_fov_y = self.fov_y * 0.5;
        let half_fov_x = (half_fov_y.tan() * self.aspect).atan();
        let half_fov = half_fov_y.min(half_fov_x).max(1e-3);
        let perspective_distance =
            (radius * margin / half_fov.sin()).clamp(MIN_DISTANCE, MAX_DISTANCE);
        match self.projection {
            ProjectionMode::Perspective => {
                self.distance = perspective_distance;
                self.ortho_height = self.matched_ortho_height();
            }
            ProjectionMode::Orthographic => {
                self.distance = perspective_distance;
                self.ortho_height = 2.0 * radius * margin / self.aspect.min(1.0);
            }
        }
        let near = (self.distance - radius * 1.5).max(self.distance * 0.01).max(1e-3);
        let far = self.distance + radius * 3.0 + 10.0;
        self.set_near_far(near, far);
    }

    /// Sets one of the six axis norm views or the isometric view.
    pub fn set_standard_view(&mut self, view: StandardView) {
        let (yaw, pitch, up) = match view {
            StandardView::Front => (0.0, 0.0, Vec3::Y),
            StandardView::Back => (std::f32::consts::PI, 0.0, Vec3::Y),
            StandardView::Right => (std::f32::consts::FRAC_PI_2, 0.0, Vec3::Y),
            StandardView::Left => (-std::f32::consts::FRAC_PI_2, 0.0, Vec3::Y),
            StandardView::Top => (0.0, std::f32::consts::FRAC_PI_2, Vec3::NEG_Z),
            StandardView::Bottom => (0.0, -std::f32::consts::FRAC_PI_2, Vec3::Z),
            StandardView::Iso => (
                std::f32::consts::FRAC_PI_4,
                (1.0f32 / 3.0f32.sqrt()).asin(),
                Vec3::Y,
            ),
        };
        self.yaw = yaw;
        self.pitch = pitch;
        self.up = up;
    }

    /// Projects a local point to normalized device coordinates.
    pub fn project_ndc(&self, point: Vec3) -> Option<Vec3> {
        let clip = self.view_proj() * point.extend(1.0);
        if clip.w.abs() < 1e-7 {
            return None;
        }
        Some(Vec3::new(clip.x / clip.w, clip.y / clip.w, clip.z / clip.w))
    }

    /// Projects a local point to a screen pixel (origin top-left).
    pub fn project_pixel(&self, point: Vec3, viewport: Vec2) -> Option<Vec2> {
        let ndc = self.project_ndc(point)?;
        Some(Vec2::new(
            (ndc.x * 0.5 + 0.5) * viewport.x,
            (1.0 - (ndc.y * 0.5 + 0.5)) * viewport.y,
        ))
    }

    /// Builds the engine camera consumed by `BimRenderer`.
    pub fn to_core_camera(&self) -> Camera {
        let mut camera = Camera::new();
        self.apply_to_core(&mut camera);
        camera
    }

    /// Writes this camera's state into an existing engine camera.
    pub fn apply_to_core(&self, camera: &mut Camera) {
        camera.eye = self.eye();
        camera.target = self.target;
        camera.up = self.up;
        camera.projection = match self.projection {
            ProjectionMode::Perspective => Projection::Perspective {
                fov_y_radians: self.fov_y,
                aspect_ratio: self.aspect,
                z_near: self.near,
                z_far: self.far,
            },
            ProjectionMode::Orthographic => {
                let hh = self.ortho_height * 0.5;
                let hw = hh * self.aspect;
                Projection::Orthographic {
                    left: -hw,
                    right: hw,
                    bottom: -hh,
                    top: hh,
                    z_near: self.near,
                    z_far: self.far,
                }
            }
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec2;

    fn approx(a: f32, b: f32, eps: f32) -> bool {
        (a - b).abs() <= eps
    }

    #[test]
    fn orbit_keeps_pivot_and_distance_and_clamps_pitch() {
        let mut cam = BimCamera::new(16.0 / 9.0);
        let pivot = Vec3::new(3.0, 4.0, 5.0);
        cam.set_target(pivot);
        let distance = cam.distance();
        cam.orbit(0.4, 0.2);
        assert_eq!(cam.target(), pivot);
        assert!(approx(cam.distance(), distance, 1e-6));
        assert!(approx(cam.eye().distance(pivot), distance, 1e-4));
        cam.orbit(0.0, 100.0);
        assert!(cam.pitch() <= MAX_PITCH + 1e-5);
        cam.orbit(0.0, -200.0);
        assert!(cam.pitch() >= -MAX_PITCH - 1e-5);
    }

    #[test]
    fn pan_moves_in_screen_plane_by_world_pixels() {
        let mut cam = BimCamera::new(16.0 / 9.0);
        cam.set_target(Vec3::ZERO);
        cam.set_standard_view(StandardView::Front);
        let viewport = Vec2::new(1000.0, 500.0);
        let before = cam.target();
        let eye_before = cam.eye();
        cam.pan_pixels(100.0, 0.0, viewport);
        let moved = cam.target() - before;
        assert!(moved.x < 0.0, "drag right moves scene right, camera left: {moved:?}");
        assert!(approx(moved.y, 0.0, 1e-4));
        assert!(approx(moved.z, 0.0, 1e-4));
        assert!(approx((cam.eye() - eye_before - moved).length(), 0.0, 1e-4));
        let expected = 100.0 * cam.ortho_height() / viewport.y;
        assert!(approx(moved.length(), expected, 1e-2));
    }

    #[test]
    fn zoom_toward_cursor_keeps_world_point_under_cursor() {
        for mode in [ProjectionMode::Perspective, ProjectionMode::Orthographic] {
            let mut cam = BimCamera::new(16.0 / 9.0);
            cam.set_target(Vec3::new(0.0, 0.0, 0.0));
            cam.set_projection(mode);
            let viewport = Vec2::new(800.0, 600.0);
            let cursor = Vec2::new(610.0, 180.0);
            let fixed = cam.point_on_pivot_plane(cursor, viewport);
            let before = cam.project_pixel(fixed, viewport).unwrap();
            let distance_before = cam.distance();
            cam.zoom_at_pixel(cursor, viewport, 0.5);
            let after = cam.project_pixel(fixed, viewport).unwrap();
            assert!((after - before).length() < 1e-2, "mode={mode:?} before={before:?} after={after:?}");
            assert!(approx(cam.distance(), distance_before * 0.5, 1e-3));
        }
    }

    fn box_corners(min: Vec3, max: Vec3) -> Vec<Vec3> {
        let mut out = Vec::new();
        for &x in &[min.x, max.x] {
            for &y in &[min.y, max.y] {
                for &z in &[min.z, max.z] {
                    out.push(Vec3::new(x, y, z));
                }
            }
        }
        out
    }

    #[test]
    fn frame_box_fits_all_corners_in_perspective_and_ortho() {
        let min = Vec3::new(-10.0, 0.0, -4.0);
        let max = Vec3::new(12.0, 18.0, 6.0);
        for aspect in [16.0 / 9.0, 9.0 / 16.0] {
            for mode in [ProjectionMode::Perspective, ProjectionMode::Orthographic] {
                let mut cam = BimCamera::new(aspect);
                cam.set_projection(mode);
                cam.frame_box(min, max);
                assert_eq!(cam.target(), (min + max) * 0.5);
                for corner in box_corners(min, max) {
                    let ndc = cam.project_ndc(corner).expect("in front");
                    assert!(
                        ndc.x.abs() <= 1.0 && ndc.y.abs() <= 1.0 && ndc.z >= 0.0 && ndc.z <= 1.0,
                        "aspect={aspect} mode={mode:?} corner={corner:?} ndc={ndc:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn projection_switch_has_no_scale_jump_at_pivot() {
        let mut cam = BimCamera::new(16.0 / 9.0);
        cam.set_target(Vec3::new(1.0, 2.0, 3.0));
        cam.orbit(0.3, -0.2);
        let right = cam.right();
        let up = cam.up_vec();
        let samples = [
            cam.target() + right * 2.0 + up * 1.0,
            cam.target() - right * 1.5 + up * 0.5,
            cam.target() + right * 0.7 - up * 2.2,
        ];
        let before: Vec<_> = samples
            .iter()
            .map(|p| cam.project_ndc(*p).unwrap())
            .collect();
        cam.set_projection(ProjectionMode::Orthographic);
        let after: Vec<_> = samples
            .iter()
            .map(|p| cam.project_ndc(*p).unwrap())
            .collect();
        for (a, b) in before.iter().zip(&after) {
            assert!(approx(a.x, b.x, 1e-4) && approx(a.y, b.y, 1e-4), "{a:?} vs {b:?}");
        }
        cam.set_projection(ProjectionMode::Perspective);
        let back: Vec<_> = samples
            .iter()
            .map(|p| cam.project_ndc(*p).unwrap())
            .collect();
        for (a, b) in before.iter().zip(&back) {
            assert!(approx(a.x, b.x, 1e-4) && approx(a.y, b.y, 1e-4), "{a:?} vs {b:?}");
        }
    }

    #[test]
    fn standard_views_place_eye_on_norm_axes() {
        let expected = [
            (StandardView::Front, Vec3::Z),
            (StandardView::Back, Vec3::NEG_Z),
            (StandardView::Right, Vec3::X),
            (StandardView::Left, Vec3::NEG_X),
            (StandardView::Top, Vec3::Y),
            (StandardView::Bottom, Vec3::NEG_Y),
            (StandardView::Iso, Vec3::ONE.normalize()),
        ];
        for (view, dir) in expected {
            let mut cam = BimCamera::new(1.0);
            cam.set_target(Vec3::new(2.0, 3.0, 4.0));
            cam.set_standard_view(view);
            let actual = (cam.eye() - cam.target()).normalize();
            assert!((actual - dir).length() < 1e-4, "view={view:?} actual={actual:?}");
            assert!(cam.up_vec().length() > 0.99, "view={view:?} up={:?}", cam.up_vec());
        }
    }

    #[test]
    fn to_core_camera_matches_view_proj() {
        let mut cam = BimCamera::new(4.0 / 3.0);
        cam.set_target(Vec3::new(5.0, -2.0, 1.0));
        cam.orbit(0.5, 0.3);
        let core = cam.to_core_camera();
        let core_vp = crate::uniforms::view_projection(&core);
        let diff = (core_vp - cam.view_proj()).to_cols_array();
        assert!(diff.iter().all(|v| v.abs() < 1e-4));
    }
}
