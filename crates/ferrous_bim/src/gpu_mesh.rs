//! GPU mesh buffers and chunked instance-buffer state with partial uploads.

use std::sync::Arc;

use wgpu::util::DeviceExt;

use crate::batch::MeshBatchCpu;
use crate::geometry::{BimInstance, BimMesh, INSTANCE_SIZE};

/// Uploaded mesh: one large vertex buffer + one large index buffer.
pub struct GpuMesh {
    pub vertex_buffer: wgpu::Buffer,
    pub index_buffer: wgpu::Buffer,
    pub index_count: u32,
    pub revision: u64,
}

impl GpuMesh {
    pub fn upload(
        device: &wgpu::Device,
        mesh: &BimMesh,
        revision: u64,
        label: &str,
    ) -> Option<Self> {
        if mesh.vertices.is_empty() || mesh.indices.is_empty() {
            return None;
        }
        let vb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(&format!("{label} VB")),
            contents: bytemuck::cast_slice(&mesh.vertices),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        });
        let ib = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(&format!("{label} IB")),
            contents: bytemuck::cast_slice(&mesh.indices),
            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
        });
        Some(Self {
            vertex_buffer: vb,
            index_buffer: ib,
            index_count: mesh.indices.len() as u32,
            revision,
        })
    }

    pub fn gpu_bytes(&self) -> u64 {
        self.vertex_buffer.size() + self.index_buffer.size()
    }
}

/// One large instance storage buffer for a mesh batch.
pub struct GpuBatch {
    pub buffer: Option<wgpu::Buffer>,
    pub bind_group: Option<Arc<wgpu::BindGroup>>,
    pub capacity: u32,
    pub count: u32,
}

impl Default for GpuBatch {
    fn default() -> Self {
        Self {
            buffer: None,
            bind_group: None,
            capacity: 0,
            count: 0,
        }
    }
}

impl GpuBatch {
    pub fn gpu_bytes(&self) -> u64 {
        self.buffer.as_ref().map(|b| b.size()).unwrap_or(0)
    }

    /// Ensures capacity for `needed` instances, growing by powers of two.
    fn ensure_capacity(
        &mut self,
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        needed: u32,
    ) -> bool {
        if needed <= self.capacity && self.buffer.is_some() {
            return false;
        }
        let mut capacity = self.capacity.max(256);
        while capacity < needed {
            capacity = capacity.saturating_mul(2);
        }
        let size = capacity as u64 * INSTANCE_SIZE as u64;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("BIM instance batch"),
            size,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = Arc::new(device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("BIM instance batch bind group"),
            layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            }],
        }));
        self.buffer = Some(buffer);
        self.bind_group = Some(bind_group);
        self.capacity = capacity;
        true
    }

    /// Uploads only the batch's dirty ranges (or everything after a resize).
    pub fn sync(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        batch: &mut MeshBatchCpu,
        stats: &mut BatchUploadStats,
    ) {
        let count = batch.instances.len() as u32;
        self.count = count;
        if count == 0 {
            let _ = batch.take_dirty_ranges();
            return;
        }
        let reallocated = self.ensure_capacity(device, layout, count);
        if reallocated {
            // Fresh storage: upload the whole live range once and clear dirty.
            let _ = batch.take_dirty_ranges();
            let bytes = bytemuck::cast_slice(&batch.instances[..count as usize]);
            if let Some(buffer) = &self.buffer {
                queue.write_buffer(buffer, 0, bytes);
                stats.upload_bytes += bytes.len() as u64;
                stats.upload_ranges += 1;
            }
            return;
        }
        let ranges = batch.take_dirty_ranges();
        let Some(buffer) = &self.buffer else {
            return;
        };
        for (start, len) in ranges {
            let start = start.min(count) as usize;
            let end = (start + len as usize).min(count as usize);
            if start >= end {
                continue;
            }
            let slice: &[BimInstance] = &batch.instances[start..end];
            let bytes = bytemuck::cast_slice(slice);
            queue.write_buffer(buffer, (start * INSTANCE_SIZE) as u64, bytes);
            stats.upload_bytes += bytes.len() as u64;
            stats.upload_ranges += 1;
        }
    }
}

/// Bytes and ranges uploaded during one scene sync.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct BatchUploadStats {
    pub upload_bytes: u64,
    pub upload_ranges: u32,
}
