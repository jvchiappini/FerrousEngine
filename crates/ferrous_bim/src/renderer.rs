//! BIM renderer: instanced PBR-lite meshes, constant-pixel edges, clipping
//! planes with filled stencil caps and partial per-element uploads.

use std::sync::Arc;

use ferrous_core::scene::Camera;

use crate::clip::{ClipPlane, MAX_CLIP_PLANES};
use crate::gpu_helpers::{
    create_depth, create_id_texture, depth_attachment, storage_layout, uniform_layout,
};
use crate::id_readback::{IdReadback, PickError, DEFAULT_PICK_SLOTS};
use crate::gpu_mesh::{BatchUploadStats, GpuBatch, GpuMesh};
use crate::pipelines::{
    build_cap_fill_pipeline, build_cap_stencil_pipeline, build_edge_pipeline, build_id_pipeline,
    build_mesh_pipeline,
};
use crate::scene::BimScene;
use crate::uniforms::{BimLighting, CameraUniform};

pub(super) const CAP_PLANE_STRIDE: u64 = 256;

mod passes;

/// Hardware-independent counters for one BIM frame.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct BimFrameStats {
    pub draw_calls: u32,
    pub instances_drawn: u32,
    pub triangles: u64,
    /// Instance bytes written to the GPU while syncing this frame.
    pub upload_bytes: u64,
    pub upload_ranges: u32,
    /// Draw calls issued by the edge pass (one per mesh batch).
    pub edge_draw_calls: u32,
    /// Clip-plane cap passes encoded this frame.
    pub cap_passes: u32,
    /// ID-buffer draw calls encoded this frame (one per mesh batch).
    pub id_draw_calls: u32,
    /// Resident GPU bytes owned by the renderer (buffers + targets).
    pub gpu_bytes: u64,
}

/// Additive BIM renderer; does not touch the engine 2D/GUIMaker pipelines.
pub struct BimRenderer {
    device: Arc<wgpu::Device>,
    queue: Arc<wgpu::Queue>,
    format: wgpu::TextureFormat,
    width: u32,
    height: u32,
    camera_buffer: wgpu::Buffer,
    camera_bind_group: wgpu::BindGroup,
    cap_bind_group: wgpu::BindGroup,
    plane_buffer: wgpu::Buffer,
    instance_layout: wgpu::BindGroupLayout,
    edge_layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
    edge_pipeline: wgpu::RenderPipeline,
    cap_stencil_pipeline: wgpu::RenderPipeline,
    cap_fill_pipeline: wgpu::RenderPipeline,
    id_pipeline: wgpu::RenderPipeline,
    depth_texture: wgpu::Texture,
    depth_view: wgpu::TextureView,
    id_texture: wgpu::Texture,
    id_view: wgpu::TextureView,
    id_readback: IdReadback,
    selected: Option<u64>,
    hovered: Option<u64>,
    lighting: BimLighting,
    edge_width_px: f32,
    clip_planes: Vec<ClipPlane>,
    gpu_meshes: Vec<Option<GpuMesh>>,
    uploaded_revisions: Vec<u64>,
    gpu_batches: Vec<GpuBatch>,
}

impl BimRenderer {
    /// Builds the pipelines and GPU state for `width × height`.
    pub fn new(
        device: Arc<wgpu::Device>,
        queue: Arc<wgpu::Queue>,
        format: wgpu::TextureFormat,
        width: u32,
        height: u32,
    ) -> Self {
        let camera_layout = uniform_layout(&device, "BIM camera layout", false);
        let instance_layout = storage_layout(&device, "BIM instance layout");
        let edge_layout = storage_layout(&device, "BIM edge layout");
        let cap_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("BIM cap layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(16),
                    },
                    count: None,
                },
            ],
        });
        let initial = CameraUniform::from_camera(
            &Camera::new(),
            width,
            height,
            &BimLighting::default(),
        );
        let camera_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("BIM camera uniform"),
            size: std::mem::size_of::<CameraUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&camera_buffer, 0, bytemuck::bytes_of(&initial));
        let camera_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("BIM camera bind group"),
            layout: &camera_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera_buffer.as_entire_binding(),
            }],
        });
        let plane_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("BIM clip plane uniforms"),
            size: CAP_PLANE_STRIDE * MAX_CLIP_PLANES as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let cap_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("BIM cap bind group"),
            layout: &cap_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: camera_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &plane_buffer,
                        offset: 0,
                        size: wgpu::BufferSize::new(16),
                    }),
                },
            ],
        });
        let pipeline = build_mesh_pipeline(&device, &camera_layout, &instance_layout, format);
        let edge_pipeline = build_edge_pipeline(
            &device,
            &camera_layout,
            &instance_layout,
            &edge_layout,
            format,
        );
        let cap_stencil_pipeline =
            build_cap_stencil_pipeline(&device, &camera_layout, &instance_layout, format);
        let cap_fill_pipeline = build_cap_fill_pipeline(&device, &cap_layout, format);
        let id_pipeline = build_id_pipeline(&device, &camera_layout, &instance_layout);
        let (depth_texture, depth_view) = create_depth(&device, width, height);
        let (id_texture, id_view) = create_id_texture(&device, width, height);
        let id_readback = IdReadback::new(&device, DEFAULT_PICK_SLOTS);
        Self {
            device,
            queue,
            format,
            width,
            height,
            camera_buffer,
            camera_bind_group,
            cap_bind_group,
            plane_buffer,
            instance_layout,
            edge_layout,
            pipeline,
            edge_pipeline,
            cap_stencil_pipeline,
            cap_fill_pipeline,
            id_pipeline,
            depth_texture,
            depth_view,
            id_texture,
            id_view,
            id_readback,
            selected: None,
            hovered: None,
            lighting: BimLighting::default(),
            edge_width_px: 1.5,
            clip_planes: Vec::new(),
            gpu_meshes: Vec::new(),
            uploaded_revisions: Vec::new(),
            gpu_batches: Vec::new(),
        }
    }

    pub fn format(&self) -> wgpu::TextureFormat {
        self.format
    }
    pub fn width(&self) -> u32 {
        self.width
    }
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Replaces the directional light / ambient settings.
    pub fn set_lighting(&mut self, lighting: BimLighting) {
        self.lighting = lighting;
    }

    pub fn lighting(&self) -> BimLighting {
        self.lighting
    }

    /// Sets the edge thickness in pixels (constant on screen at every depth).
    pub fn set_edge_width_px(&mut self, width_px: f32) {
        self.edge_width_px = width_px.max(0.5);
    }

    pub fn edge_width_px(&self) -> f32 {
        self.edge_width_px
    }

    /// Replaces the active clip planes (extra planes past the limit are ignored).
    pub fn set_clip_planes(&mut self, planes: &[ClipPlane]) {
        self.clip_planes.clear();
        self.clip_planes
            .extend_from_slice(&planes[..planes.len().min(MAX_CLIP_PLANES)]);
    }

    pub fn clip_planes(&self) -> &[ClipPlane] {
        &self.clip_planes
    }

    pub fn clear_clip_planes(&mut self) {
        self.clip_planes.clear();
    }

    /// Sets the selected element id (highlighted in blue in the next frame).
    pub fn set_selected(&mut self, id: Option<u64>) {
        self.selected = id;
    }

    /// Sets the hovered element id (highlighted in orange).
    pub fn set_hovered(&mut self, id: Option<u64>) {
        self.hovered = id;
    }

    pub fn selected(&self) -> Option<u64> {
        self.selected
    }

    pub fn hovered(&self) -> Option<u64> {
        self.hovered
    }

    /// Queues a non-blocking pick at pixel `(x, y)` from the last id buffer.
    pub fn request_pick(&mut self, x: u32, y: u32) -> Result<(), PickError> {
        let device = self.device.clone();
        let queue = self.queue.clone();
        self.id_readback.request(
            &device,
            &queue,
            &self.id_texture,
            x,
            y,
            self.width,
            self.height,
        )
    }

    /// Polls the oldest pending pick without blocking. `None` means still in
    /// flight; `Some(Ok(None))` means background; `Some(Ok(Some(id)))` maps the
    /// pick index back to the element id through `scene`.
    pub fn poll_pick(
        &mut self,
        scene: &BimScene,
    ) -> Option<Result<Option<u64>, PickError>> {
        let device = self.device.clone();
        let result = self.id_readback.poll(&device)?;
        Some(match result {
            Ok(pick) => Ok(scene.element_id_by_pick(pick)),
            Err(err) => Err(err),
        })
    }

    /// Resizes the depth/stencil target to match a new viewport.
    pub fn resize(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        if self.width == width && self.height == height {
            return;
        }
        self.width = width;
        self.height = height;
        let (texture, view) = create_depth(device, width, height);
        self.depth_texture = texture;
        self.depth_view = view;
        let (id_texture, id_view) = create_id_texture(device, width, height);
        self.id_texture = id_texture;
        self.id_view = id_view;
    }

    /// Resident GPU bytes: uniforms, depth target, meshes and batches.
    pub fn gpu_bytes(&self) -> u64 {
        let camera = self.camera_buffer.size() + self.plane_buffer.size();
        let depth = (self.width as u64) * (self.height as u64) * 4;
        let id_buffer = (self.width as u64) * (self.height as u64) * 4;
        let meshes: u64 = self.gpu_meshes.iter().flatten().map(|m| m.gpu_bytes()).sum();
        let batches: u64 = self.gpu_batches.iter().map(|b| b.gpu_bytes()).sum();
        camera + depth + id_buffer + meshes + batches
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
                    &self.edge_layout,
                );
                self.uploaded_revisions[id] = entry.revision;
            }
        }
        self.gpu_batches.resize_with(mesh_count, GpuBatch::default);
        let mut stats = BatchUploadStats::default();
        let device = self.device.clone();
        let queue = self.queue.clone();
        let layout = &self.instance_layout;
        for (id, batch) in scene.batches_mut().iter_mut().enumerate() {
            self.gpu_batches[id].sync(&device, &queue, layout, batch, &mut stats);
        }
        stats
    }

    fn write_camera(&self, camera: &Camera) {
        let mut uniform =
            CameraUniform::from_camera(camera, self.width, self.height, &self.lighting);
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

    /// Encodes one frame into `target_view` (cleared to `clear`).
    pub fn render(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        target_view: &wgpu::TextureView,
        scene: &mut BimScene,
        camera: &Camera,
        clear: wgpu::Color,
    ) -> BimFrameStats {
        let upload = self.sync_scene(scene);
        self.write_camera(camera);
        let mut stats = BimFrameStats {
            upload_bytes: upload.upload_bytes,
            upload_ranges: upload.upload_ranges,
            ..Default::default()
        };
        self.encode_main(encoder, target_view, clear, &mut stats);
        self.encode_id(encoder, &mut stats);
        self.encode_caps(encoder, target_view, &mut stats);
        self.encode_edges(encoder, target_view, &mut stats);
        stats.gpu_bytes = self.gpu_bytes();
        stats
    }


}
