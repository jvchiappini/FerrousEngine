use super::*;
use crate::geometry::INSTANCE_SIZE;

impl BimRenderer {
    pub(super) fn encode_main(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target_view: &wgpu::TextureView,
        clear: wgpu::Color,
        stats: &mut BimFrameStats,
    ) {
        let color_view = self.targets.main_color_view(target_view);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("BIM main pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color_view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(clear),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(depth_attachment(&self.targets.depth_view, true)),
            occlusion_query_set: None,
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.pipelines.mesh);
        pass.set_bind_group(0, &self.camera_bind_group, &[]);
        pass.set_bind_group(1, &self.shadow_bind_group, &[]);
        for (id, batch) in self.gpu_batches.iter().enumerate() {
            if let Some((mesh, instance_buffer)) = self.drawable(id, batch) {
                pass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
                pass.set_vertex_buffer(1, instance_buffer.slice(..));
                pass.set_index_buffer(mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..mesh.index_count, 0, 0..batch.count);
                stats.draw_calls += 1;
                stats.instances_drawn += batch.count;
                stats.triangles += (mesh.index_count / 3) as u64 * batch.count as u64;
            }
        }
    }

    pub(super) fn encode_id(&self, encoder: &mut wgpu::CommandEncoder, stats: &mut BimFrameStats) {
        self.encode_id_with(
            encoder,
            self.targets.id_depth_view(),
            self.targets.id_depth_needs_clear(),
            stats,
        );
    }

    pub(super) fn encode_id_with(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        id_depth: &wgpu::TextureView,
        clear_depth: bool,
        stats: &mut BimFrameStats,
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("BIM id pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.id_view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(depth_attachment(id_depth, clear_depth)),
            occlusion_query_set: None,
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.pipelines.id);
        pass.set_bind_group(0, &self.camera_bind_group, &[]);
        for (id, batch) in self.gpu_batches.iter().enumerate() {
            if let Some((mesh, instance_buffer)) = self.drawable(id, batch) {
                pass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
                pass.set_vertex_buffer(1, instance_buffer.slice(..));
                pass.set_index_buffer(mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..mesh.index_count, 0, 0..batch.count);
                stats.id_draw_calls += 1;
            }
        }
    }

    pub(super) fn encode_caps(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target_view: &wgpu::TextureView,
        stats: &mut BimFrameStats,
    ) {
        let color_view = self.targets.main_color_view(target_view);
        for (plane_index, _) in self.clip_planes.iter().enumerate() {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("BIM clip cap pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: color_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.targets.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0),
                        store: wgpu::StoreOp::Store,
                    }),
                }),
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.pipelines.cap_stencil);
            pass.set_bind_group(0, &self.camera_bind_group, &[]);
            pass.set_bind_group(1, &self.shadow_bind_group, &[]);
            for (id, batch) in self.gpu_batches.iter().enumerate() {
                if let Some((mesh, instance_buffer)) = self.drawable(id, batch) {
                    pass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
                    pass.set_vertex_buffer(1, instance_buffer.slice(..));
                    pass.set_index_buffer(mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..mesh.index_count, 0, 0..batch.count);
                }
            }
            pass.set_pipeline(&self.pipelines.cap_fill);
            pass.set_bind_group(
                0,
                &self.cap_bind_group,
                &[(plane_index as u32) * CAP_PLANE_STRIDE as u32],
            );
            pass.draw(0..3, 0..1);
            stats.cap_passes += 1;
        }
    }

    pub(super) fn encode_edges(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target_view: &wgpu::TextureView,
        stats: &mut BimFrameStats,
    ) {
        let color_view = self.targets.main_color_view(target_view);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("BIM edge pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color_view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(depth_attachment(&self.targets.depth_view, false)),
            occlusion_query_set: None,
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.pipelines.edge);
        pass.set_bind_group(0, &self.camera_bind_group, &[]);
        for (id, batch) in self.gpu_batches.iter().enumerate() {
            if batch.count == 0 {
                continue;
            }
            let Some(mesh) = self.gpu_meshes.get(id).and_then(|m| m.as_ref()) else {
                continue;
            };
            let Some(edge_buffer) = mesh.edge_vertex_buffer.as_ref() else {
                continue;
            };
            let Some(instance_buffer) = batch.buffer.as_ref() else {
                continue;
            };
            pass.set_vertex_buffer(0, edge_buffer.slice(..));
            pass.set_vertex_buffer(1, instance_buffer.slice(..));
            pass.draw(0..mesh.edge_vertex_count, 0..batch.count);
            stats.edge_draw_calls += 1;
        }
    }

    pub(super) fn encode_transparent(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target_view: &wgpu::TextureView,
        items: &[TransparentInstance],
        stats: &mut BimFrameStats,
    ) {
        let needs_resolve = self.msaa_samples > 1;
        if items.is_empty() && !needs_resolve {
            return;
        }
        let color_view = self.targets.main_color_view(target_view);
        let resolve = self.targets.resolve_target(target_view);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("BIM transparent pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color_view,
                resolve_target: resolve,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(depth_attachment(&self.targets.depth_view, false)),
            occlusion_query_set: None,
            timestamp_writes: None,
        });
        if items.is_empty() {
            return;
        }
        pass.set_pipeline(&self.pipelines.blend);
        pass.set_bind_group(0, &self.camera_bind_group, &[]);
        pass.set_bind_group(1, &self.shadow_bind_group, &[]);
        self.draw_transparent(&mut pass, items, stats);
    }

    pub(super) fn draw_transparent(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        items: &[TransparentInstance],
        stats: &mut BimFrameStats,
    ) {
        for item in items {
            let Some(mesh) = self.gpu_meshes.get(item.batch).and_then(|m| m.as_ref()) else {
                continue;
            };
            let Some(batch) = self.gpu_batches.get(item.batch) else {
                continue;
            };
            let Some(instance_buffer) = batch.buffer.as_ref() else {
                continue;
            };
            let start = item.slot as u64 * INSTANCE_SIZE as u64;
            pass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
            pass.set_vertex_buffer(1, instance_buffer.slice(start..));
            pass.set_index_buffer(mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..mesh.index_count, 0, 0..1);
            stats.draw_calls += 1;
            stats.instances_drawn += 1;
            stats.triangles += (mesh.index_count / 3) as u64;
        }
    }

    pub(crate) fn drawable<'a>(
        &'a self,
        id: usize,
        batch: &'a GpuBatch,
    ) -> Option<(&'a GpuMesh, &'a wgpu::Buffer)> {
        if batch.count == 0 {
            return None;
        }
        let mesh = self.gpu_meshes.get(id).and_then(|m| m.as_ref())?;
        let buffer = batch.buffer.as_ref()?;
        Some((mesh, buffer))
    }
}
