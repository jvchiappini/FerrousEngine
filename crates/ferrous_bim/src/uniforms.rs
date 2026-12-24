//! GPU uniform layout for the BIM passes (matches `bim_mesh.wgsl`).

use ferrous_core::scene::camera::Projection;
use ferrous_core::scene::Camera;
use glam::Mat4;

use crate::clip::MAX_CLIP_PLANES;

/// Convert OpenGL `[-1, 1]` depth to WebGPU `[0, 1]`.
#[rustfmt::skip]
pub const OPENGL_TO_WGPU: Mat4 = Mat4::from_cols(
    glam::Vec4::new(1.0, 0.0, 0.0, 0.0),
    glam::Vec4::new(0.0, 1.0, 0.0, 0.0),
    glam::Vec4::new(0.0, 0.0, 0.5, 0.0),
    glam::Vec4::new(0.0, 0.0, 0.5, 1.0),
);

/// Directional light + ambient settings owned by the renderer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BimLighting {
    /// Unit vector pointing from the surface **toward** the light.
    pub to_light: [f32; 3],
    pub color: [f32; 3],
    pub intensity: f32,
    pub ambient_color: [f32; 3],
    pub ambient_intensity: f32,
}

impl Default for BimLighting {
    fn default() -> Self {
        let l = glam::Vec3::new(0.45, 0.80, 0.35).normalize();
        Self {
            to_light: l.to_array(),
            color: [1.0, 0.97, 0.92],
            intensity: 3.4,
            ambient_color: [0.62, 0.70, 0.82],
            ambient_intensity: 0.42,
        }
    }
}

/// BIM view uniform bound at group 0 of the BIM pipelines.
///
/// Distinct from `ferrous_renderer::resources::camera::CameraUniform`: this
/// one also carries lighting, selection, clip planes and the inverse
/// view-projection needed by cut caps, while the renderer layout stays a
/// 512-byte general PBR camera (exposure/fog/tonemap). Merging them would
/// grow/couple both paths and break the renderer's fixed shader layout.
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct BimCameraUniform {
    pub view_proj: [[f32; 4]; 4],
    pub inv_view_proj: [[f32; 4]; 4],
    pub eye: [f32; 4],
    pub light_dir: [f32; 4],
    pub light_color: [f32; 4],
    pub ambient: [f32; 4],
    pub params: [f32; 4],
    pub selection: [u32; 4],
    pub clip_planes: [[f32; 4]; MAX_CLIP_PLANES],
}

impl BimCameraUniform {
    /// Builds the uniform from the engine camera and lighting settings.
    pub fn from_camera(camera: &Camera, width: u32, height: u32, lighting: &BimLighting) -> Self {
        let view = Mat4::look_at_rh(camera.eye, camera.target, camera.up);
        let proj = match camera.projection {
            Projection::Perspective {
                fov_y_radians,
                aspect_ratio,
                z_near,
                z_far,
            } => Mat4::perspective_rh(fov_y_radians, aspect_ratio, z_near, z_far),
            Projection::Orthographic {
                left,
                right,
                bottom,
                top,
                z_near,
                z_far,
            } => Mat4::orthographic_rh(left, right, bottom, top, z_near, z_far),
        };
        let corrected = OPENGL_TO_WGPU * proj;
        let view_proj = corrected * view;
        let to_light = glam::Vec3::from_array(lighting.to_light).normalize_or_zero();
        Self {
            view_proj: view_proj.to_cols_array_2d(),
            inv_view_proj: view_proj.inverse().to_cols_array_2d(),
            eye: [camera.eye.x, camera.eye.y, camera.eye.z, 1.0],
            light_dir: [to_light.x, to_light.y, to_light.z, 0.0],
            light_color: [
                lighting.color[0] * lighting.intensity,
                lighting.color[1] * lighting.intensity,
                lighting.color[2] * lighting.intensity,
                0.0,
            ],
            ambient: [
                lighting.ambient_color[0],
                lighting.ambient_color[1],
                lighting.ambient_color[2],
                lighting.ambient_intensity,
            ],
            params: [width as f32, height as f32, 0.0, 0.0],
            selection: [0; 4],
            clip_planes: [[0.0; 4]; MAX_CLIP_PLANES],
        }
    }
}

/// Column-major view-projection from a `Camera` (shared by camera tests).
pub fn view_projection(camera: &Camera) -> Mat4 {
    let view = Mat4::look_at_rh(camera.eye, camera.target, camera.up);
    let proj = match camera.projection {
        Projection::Perspective {
            fov_y_radians,
            aspect_ratio,
            z_near,
            z_far,
        } => Mat4::perspective_rh(fov_y_radians, aspect_ratio, z_near, z_far),
        Projection::Orthographic {
            left,
            right,
            bottom,
            top,
            z_near,
            z_far,
        } => Mat4::orthographic_rh(left, right, bottom, top, z_near, z_far),
    };
    OPENGL_TO_WGPU * proj * view
}

/// Directional shadow sampling uniform (group 2, binding 0 of the mesh pass).
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct ShadowUniform {
    pub light_view_proj: [[f32; 4]; 4],
    /// x = enabled, y = depth bias, z = 1/shadow_size, w = reserved.
    pub params: [f32; 4],
}
