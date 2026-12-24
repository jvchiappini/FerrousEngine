use super::*;
use crate::uniforms::OPENGL_TO_WGPU;
use glam::{Mat4, Vec3};

fn light_view_proj(scene: &BimScene, lighting: &BimLighting) -> Mat4 {
    let (min, max) = scene.local_bounds().unwrap_or((-Vec3::ONE, Vec3::ONE));
    let center = (min + max) * 0.5;
    let radius = ((max - min) * 0.5).length().max(1.0) * 1.05;
    let mut to_light = Vec3::from_array(lighting.to_light);
    if to_light.length_squared() < 1e-8 {
        to_light = Vec3::Y;
    }
    let to_light = to_light.normalize();
    let up = if to_light.abs().dot(Vec3::Y) > 0.95 {
        Vec3::Z
    } else {
        Vec3::Y
    };
    let eye = center + to_light * (radius * 2.0 + 1.0);
    let view = Mat4::look_at_rh(eye, center, up);
    let proj = Mat4::orthographic_rh(-radius, radius, -radius, radius, 0.01, radius * 4.0 + 4.0);
    OPENGL_TO_WGPU * proj * view
}

impl BimRenderer {
    /// Writes a disabled shadow uniform so meshes sample no shadow map.
    pub(super) fn write_shadow_disabled(&mut self) {
        let uniform = ShadowUniform {
            light_view_proj: Mat4::IDENTITY.to_cols_array_2d(),
            params: [0.0, 0.0015, 1.0 / SHADOW_SIZE as f32, 0.0],
        };
        self.queue
            .write_buffer(&self.shadow_uniform_buffer, 0, bytemuck::bytes_of(&uniform));
        self.shadow_enabled = false;
    }

    pub(super) fn encode_shadow(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        scene: &BimScene,
        stats: &mut BimFrameStats,
    ) {
        let light_vp = light_view_proj(scene, &self.lighting);
        let mut cam =
            BimCameraUniform::from_camera(&Camera::new(), self.width, self.height, &self.lighting);
        cam.view_proj = light_vp.to_cols_array_2d();
        cam.inv_view_proj = light_vp.inverse().to_cols_array_2d();
        cam.params[3] = self.clip_planes.len() as f32;
        for (index, plane) in self.clip_planes.iter().enumerate() {
            cam.clip_planes[index] = plane.uniform();
        }
        self.queue
            .write_buffer(&self.shadow_camera_buffer, 0, bytemuck::bytes_of(&cam));
        let uniform = ShadowUniform {
            light_view_proj: light_vp.to_cols_array_2d(),
            params: [1.0, 0.0015, 1.0 / SHADOW_SIZE as f32, 0.0],
        };
        self.queue
            .write_buffer(&self.shadow_uniform_buffer, 0, bytemuck::bytes_of(&uniform));
        self.shadow_enabled = true;
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("BIM shadow pass"),
            color_attachments: &[],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.shadow_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            occlusion_query_set: None,
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.pipelines.shadow);
        pass.set_bind_group(0, &self.shadow_camera_bind_group, &[]);
        for (id, batch) in self.gpu_batches.iter().enumerate() {
            if let Some((mesh, instance_buffer)) = self.drawable(id, batch) {
                pass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
                pass.set_vertex_buffer(1, instance_buffer.slice(..));
                pass.set_index_buffer(mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..mesh.index_count, 0, 0..batch.count);
                stats.shadow_draw_calls += 1;
            }
        }
        stats.shadow_rendered = true;
    }
}
