use super::*;
use crate::geometry::{FLAG_BLEND, FLAG_VISIBLE};
use glam::Vec3;

impl BimRenderer {
    /// Transparent (blend) instances sorted far-to-near from the camera eye.
    pub(super) fn transparent_instances(
        &self,
        scene: &BimScene,
        camera: &Camera,
    ) -> Vec<TransparentInstance> {
        let mut list = Vec::new();
        for (batch_index, batch) in scene.batches().iter().enumerate() {
            for (slot, instance) in batch.instances.iter().enumerate() {
                let flags = instance.ids[2];
                if flags & (FLAG_VISIBLE | FLAG_BLEND) != (FLAG_VISIBLE | FLAG_BLEND) {
                    continue;
                }
                let center = Vec3::new(
                    instance.model[3][0],
                    instance.model[3][1],
                    instance.model[3][2],
                );
                list.push(TransparentInstance {
                    batch: batch_index,
                    slot: slot as u32,
                    distance_sq: (center - camera.eye).length_squared(),
                });
            }
        }
        list.sort_by(|a, b| {
            b.distance_sq
                .partial_cmp(&a.distance_sq)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.batch.cmp(&b.batch))
                .then_with(|| a.slot.cmp(&b.slot))
        });
        list
    }
    pub(super) fn update_dirty_from_inputs(
        &mut self,
        scene: &BimScene,
        camera: &Camera,
        clear: wgpu::Color,
    ) {
        if scene.revision() != self.last_scene_revision {
            self.last_scene_revision = scene.revision();
            self.shadow_dirty = true;
            self.color_dirty = true;
        }
        let vp = crate::uniforms::view_projection(camera).to_cols_array();
        if self.last_view_proj != Some(vp) {
            self.last_view_proj = Some(vp);
            self.color_dirty = true;
        }
        let clear_arr = [clear.r, clear.g, clear.b, clear.a];
        if self.last_clear_color != Some(clear_arr) {
            self.last_clear_color = Some(clear_arr);
            self.color_dirty = true;
        }
    }

    /// Encodes one frame unconditionally into `target_view` (cleared to
    /// `clear`). The shadow pass only runs when the scene/light/clip planes
    /// changed since the last shadow map.
    pub fn render(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        target_view: &wgpu::TextureView,
        scene: &mut BimScene,
        camera: &Camera,
        clear: wgpu::Color,
    ) -> BimFrameStats {
        self.update_dirty_from_inputs(scene, camera, clear);
        let upload = self.sync_scene(scene);
        let mut stats = BimFrameStats {
            upload_bytes: upload.upload_bytes,
            upload_ranges: upload.upload_ranges,
            ..Default::default()
        };
        if self.shadow_dirty {
            if self.shadows_enabled {
                self.encode_shadow(encoder, scene, &mut stats);
            } else {
                self.write_shadow_disabled();
            }
            self.shadow_dirty = false;
        }
        self.write_camera(camera);
        let transparent = self.transparent_instances(scene, camera);
        self.encode_main(encoder, target_view, clear, &mut stats);
        self.encode_id(encoder, &mut stats);
        self.encode_caps(encoder, target_view, &mut stats);
        self.encode_edges(encoder, target_view, &mut stats);
        self.encode_transparent(encoder, target_view, &transparent, &mut stats);
        self.color_dirty = false;
        stats.color_rendered = true;
        stats.gpu_bytes = self.gpu_bytes();
        stats
    }

    /// Encodes a frame only when something changed. Returns `None` (and
    /// leaves the encoder untouched, so the caller need not submit) when the
    /// camera, scene, selection, clip planes and renderer settings are all
    /// unchanged. Camera-only moves skip the shadow pass.
    pub fn render_if_dirty(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        target_view: &wgpu::TextureView,
        scene: &mut BimScene,
        camera: &Camera,
        clear: wgpu::Color,
    ) -> Option<BimFrameStats> {
        self.update_dirty_from_inputs(scene, camera, clear);
        if !self.shadow_dirty && !self.color_dirty {
            return None;
        }
        let upload = self.sync_scene(scene);
        let mut stats = BimFrameStats {
            upload_bytes: upload.upload_bytes,
            upload_ranges: upload.upload_ranges,
            ..Default::default()
        };
        if self.shadow_dirty {
            if self.shadows_enabled {
                self.encode_shadow(encoder, scene, &mut stats);
            } else {
                self.write_shadow_disabled();
            }
            self.shadow_dirty = false;
        }
        if self.color_dirty {
            self.write_camera(camera);
            let transparent = self.transparent_instances(scene, camera);
            self.encode_main(encoder, target_view, clear, &mut stats);
            self.encode_id(encoder, &mut stats);
            self.encode_caps(encoder, target_view, &mut stats);
            self.encode_edges(encoder, target_view, &mut stats);
            self.encode_transparent(encoder, target_view, &transparent, &mut stats);
            self.color_dirty = false;
            stats.color_rendered = true;
        }
        stats.gpu_bytes = self.gpu_bytes();
        Some(stats)
    }

    /// Syncs dirty meshes and instance ranges to the GPU, returning upload
    /// counters. Only changed element slots reach `queue.write_buffer`.
    pub fn sync_scene(&mut self, scene: &mut BimScene) -> BatchUploadStats {
        let mesh_count = scene.meshes().len();
        self.gpu_meshes.resize_with(mesh_count, || None);
        self.uploaded_revisions.resize(mesh_count, 0);
        for id in 0..mesh_count {
            let entry = &scene.meshes()[id];
            if self.uploaded_revisions[id] != entry.revision {
                self.gpu_meshes[id] = GpuMesh::upload(
                    &self.device,
                    &entry.mesh,
                    entry.revision,
                    &format!("BIM mesh {id}"),
                );
                self.uploaded_revisions[id] = entry.revision;
            }
        }
        self.gpu_batches.resize_with(mesh_count, GpuBatch::default);
        let mut stats = BatchUploadStats::default();
        let device = self.device.clone();
        let queue = self.queue.clone();
        for (id, batch) in scene.batches_mut().iter_mut().enumerate() {
            self.gpu_batches[id].sync(&device, &queue, batch, &mut stats);
        }
        stats
    }

    pub(super) fn write_camera(&self, camera: &Camera) {
        let mut uniform =
            BimCameraUniform::from_camera(camera, self.width, self.height, &self.lighting);
        uniform.params[2] = self.edge_width_px;
        uniform.params[3] = self.clip_planes.len() as f32;
        if let Some(id) = self.selected {
            uniform.selection[0] = id as u32;
            uniform.selection[1] = (id >> 32) as u32;
        }
        if let Some(id) = self.hovered {
            uniform.selection[2] = id as u32;
            uniform.selection[3] = (id >> 32) as u32;
        }
        for (index, plane) in self.clip_planes.iter().enumerate() {
            let packed = plane.uniform();
            uniform.clip_planes[index] = packed;
            self.queue.write_buffer(
                &self.plane_buffer,
                index as u64 * CAP_PLANE_STRIDE,
                bytemuck::bytes_of(&packed),
            );
        }
        self.queue
            .write_buffer(&self.camera_buffer, 0, bytemuck::bytes_of(&uniform));
    }
}
