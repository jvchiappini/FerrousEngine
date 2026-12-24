use super::*;

impl BimRenderer {
    pub(super) fn encode_main(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target_view: &wgpu::TextureView,
        clear: wgpu::Color,
        stats: &mut BimFrameStats,
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("BIM main pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target_view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(clear),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(depth_attachment(&self.depth_view, true)),
            occlusion_query_set: None,
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.camera_bind_group, &[]);
        pass.set_bind_group(2, &self.shadow_bind_group, &[]);
        for (id, batch) in self.gpu_batches.iter().enumerate() {
            if let Some((mesh, bind_group)) = self.drawable(id, batch) {
                pass.set_bind_group(1, bind_group, &[]);
                pass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
                pass.set_index_buffer(mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..mesh.index_count, 0, 0..batch.count);
                stats.draw_calls += 1;
                stats.instances_drawn += batch.count;
                stats.triangles += (mesh.index_count / 3) as u64 * batch.count as u64;
            }
        }
    }

    pub(super) fn encode_id(
        &self,
        encoder: &mut wgpu::CommandEncoder,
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
            depth_stencil_attachment: Some(depth_attachment(&self.depth_view, false)),
            occlusion_query_set: None,
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.id_pipeline);
        pass.set_bind_group(0, &self.camera_bind_group, &[]);
        for (id, batch) in self.gpu_batches.iter().enumerate() {
            if let Some((mesh, bind_group)) = self.drawable(id, batch) {
                pass.set_bind_group(1, bind_group, &[]);
                pass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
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
        for (plane_index, _) in self.clip_planes.iter().enumerate() {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("BIM clip cap pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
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
            pass.set_pipeline(&self.cap_stencil_pipeline);
            pass.set_bind_group(0, &self.camera_bind_group, &[]);
            pass.set_bind_group(2, &self.shadow_bind_group, &[]);
            for (id, batch) in self.gpu_batches.iter().enumerate() {
                if let Some((mesh, bind_group)) = self.drawable(id, batch) {
                    pass.set_bind_group(1, bind_group, &[]);
                    pass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
                    pass.set_index_buffer(
                        mesh.index_buffer.slice(..),
                        wgpu::IndexFormat::Uint32,
                    );
                    pass.draw_indexed(0..mesh.index_count, 0, 0..batch.count);
                }
            }
            pass.set_pipeline(&self.cap_fill_pipeline);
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
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("BIM edge pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target_view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(depth_attachment(&self.depth_view, false)),
            occlusion_query_set: None,
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.edge_pipeline);
        pass.set_bind_group(0, &self.camera_bind_group, &[]);
        for (id, batch) in self.gpu_batches.iter().enumerate() {
            if batch.count == 0 {
                continue;
            }
            let Some(mesh) = self.gpu_meshes.get(id).and_then(|m| m.as_ref()) else {
                continue;
            };
            let Some(edge_bg) = mesh.edge_bind_group.as_ref() else {
                continue;
            };
            let Some(batch_bg) = batch.bind_group.as_ref() else {
                continue;
            };
            pass.set_bind_group(1, batch_bg.as_ref(), &[]);
            pass.set_bind_group(2, edge_bg.as_ref(), &[]);
            pass.draw(0..mesh.edge_count * 6, 0..batch.count);
            stats.edge_draw_calls += 1;
        }
    }

    pub(crate) fn drawable<'a>(
        &'a self,
        id: usize,
        batch: &'a GpuBatch,
    ) -> Option<(&'a GpuMesh, &'a wgpu::BindGroup)> {
        if batch.count == 0 {
            return None;
        }
        let mesh = self.gpu_meshes.get(id).and_then(|m| m.as_ref())?;
        let bind_group = batch.bind_group.as_ref()?;
        Some((mesh, bind_group.as_ref()))
    }
}
