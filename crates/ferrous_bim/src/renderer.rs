//! BIM renderer: instanced PBR-lite meshes, constant-pixel edges, clipping
//! planes with filled stencil caps and partial per-element uploads.

use std::sync::Arc;

use ferrous_core::scene::Camera;

use crate::clip::{ClipPlane, MAX_CLIP_PLANES};
use crate::gpu_helpers::{
    create_depth, create_id_texture, create_shadow_map, create_shadow_sampler, depth_attachment,
    shadow_layout, storage_layout, uniform_layout, SHADOW_SIZE,
};
use crate::id_readback::{IdReadback, PickError, DEFAULT_PICK_SLOTS};
use crate::gpu_mesh::{BatchUploadStats, GpuBatch, GpuMesh};
use crate::pipelines::{
    build_cap_fill_pipeline, build_cap_stencil_pipeline, build_edge_pipeline, build_id_pipeline,
    build_mesh_pipeline, build_shadow_pipeline,
};
use crate::scene::BimScene;
use crate::uniforms::{BimLighting, CameraUniform, ShadowUniform};

pub(super) const CAP_PLANE_STRIDE: u64 = 256;

mod frame;
mod passes;
mod shadow;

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
    /// Shadow-map draw calls encoded this frame (zero when skipped).
    pub shadow_draw_calls: u32,
    /// Whether the shadow pass ran this frame.
    pub shadow_rendered: bool,
    /// Whether the colour/id/cap/edge passes ran this frame.
    pub color_rendered: bool,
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
    shadow_pipeline: wgpu::RenderPipeline,
    _shadow_texture: wgpu::Texture,
    shadow_view: wgpu::TextureView,
    shadow_bind_group: wgpu::BindGroup,
    shadow_uniform_buffer: wgpu::Buffer,
    shadow_camera_buffer: wgpu::Buffer,
    shadow_camera_bind_group: wgpu::BindGroup,
    depth_texture: wgpu::Texture,
    depth_view: wgpu::TextureView,
    id_texture: wgpu::Texture,
    id_view: wgpu::TextureView,
    id_readback: IdReadback,
    selected: Option<u64>,
    hovered: Option<u64>,
    shadow_dirty: bool,
    color_dirty: bool,
    shadow_enabled: bool,
    last_scene_revision: u64,
    last_view_proj: Option<[f32; 16]>,
    last_clear_color: Option<[f64; 4]>,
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
        let shadow_layout = shadow_layout(&device);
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
        let pipeline = build_mesh_pipeline(
            &device,
            &camera_layout,
            &instance_layout,
            &shadow_layout,
            format,
        );
        let edge_pipeline = build_edge_pipeline(
            &device,
            &camera_layout,
            &instance_layout,
            &edge_layout,
            format,
        );
        let cap_stencil_pipeline = build_cap_stencil_pipeline(
            &device,
            &camera_layout,
            &instance_layout,
            &shadow_layout,
            format,
        );
        let cap_fill_pipeline = build_cap_fill_pipeline(&device, &cap_layout, format);
        let id_pipeline = build_id_pipeline(&device, &camera_layout, &instance_layout);
        let shadow_pipeline = build_shadow_pipeline(&device, &camera_layout, &instance_layout);
        let (shadow_texture, shadow_view) = create_shadow_map(&device);
        let shadow_sampler = create_shadow_sampler(&device);
        let shadow_uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("BIM shadow uniform"),
            size: std::mem::size_of::<ShadowUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let initial_shadow = ShadowUniform {
            light_view_proj: glam::Mat4::IDENTITY.to_cols_array_2d(),
            params: [0.0; 4],
        };
        queue.write_buffer(
            &shadow_uniform_buffer,
            0,
            bytemuck::bytes_of(&initial_shadow),
        );
        let shadow_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("BIM shadow bind group"),
            layout: &shadow_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: shadow_uniform_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&shadow_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&shadow_view),
                },
            ],
        });
        let shadow_camera_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("BIM shadow camera uniform"),
            size: std::mem::size_of::<CameraUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let shadow_camera_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("BIM shadow camera bind group"),
            layout: &camera_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: shadow_camera_buffer.as_entire_binding(),
            }],
        });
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
            shadow_pipeline,
            _shadow_texture: shadow_texture,
            shadow_view,
            shadow_bind_group,
            shadow_uniform_buffer,
            shadow_camera_buffer,
            shadow_camera_bind_group,
            depth_texture,
            depth_view,
            id_texture,
            id_view,
            id_readback,
            selected: None,
            hovered: None,
            shadow_dirty: true,
            color_dirty: true,
            shadow_enabled: false,
            last_scene_revision: u64::MAX,
            last_view_proj: None,
            last_clear_color: None,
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
        if self.lighting != lighting {
            self.lighting = lighting;
            self.mark_dirty();
        }
    }

    pub fn lighting(&self) -> BimLighting {
        self.lighting
    }

    /// Sets the edge thickness in pixels (constant on screen at every depth).
    pub fn set_edge_width_px(&mut self, width_px: f32) {
        let next = width_px.max(0.5);
        if (next - self.edge_width_px).abs() > 1e-6 {
            self.edge_width_px = next;
            self.color_dirty = true;
        }
    }

    pub fn edge_width_px(&self) -> f32 {
        self.edge_width_px
    }

    /// Replaces the active clip planes (extra planes past the limit are ignored).
    pub fn set_clip_planes(&mut self, planes: &[ClipPlane]) {
        let next = &planes[..planes.len().min(MAX_CLIP_PLANES)];
        if self.clip_planes.as_slice() == next {
            return;
        }
        self.clip_planes.clear();
        self.clip_planes.extend_from_slice(next);
        self.mark_dirty();
    }

    pub fn clip_planes(&self) -> &[ClipPlane] {
        &self.clip_planes
    }

    pub fn clear_clip_planes(&mut self) {
        if !self.clip_planes.is_empty() {
            self.clip_planes.clear();
            self.mark_dirty();
        }
    }

    /// Marks both the colour and shadow passes dirty (next render redraws).
    pub fn mark_dirty(&mut self) {
        self.shadow_dirty = true;
        self.color_dirty = true;
    }

    pub fn needs_redraw(&self) -> bool {
        self.shadow_dirty || self.color_dirty
    }

    pub fn shadow_enabled(&self) -> bool {
        self.shadow_enabled
    }

    /// Sets the selected element id (highlighted in blue in the next frame).
    pub fn set_selected(&mut self, id: Option<u64>) {
        if self.selected != id {
            self.selected = id;
            self.color_dirty = true;
        }
    }

    /// Sets the hovered element id (highlighted in orange).
    pub fn set_hovered(&mut self, id: Option<u64>) {
        if self.hovered != id {
            self.hovered = id;
            self.color_dirty = true;
        }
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
            [x, y],
            [self.width, self.height],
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
        self.mark_dirty();
    }

    /// Resident GPU bytes: uniforms, depth target, meshes and batches.
    pub fn gpu_bytes(&self) -> u64 {
        let camera = self.camera_buffer.size()
            + self.plane_buffer.size()
            + self.shadow_uniform_buffer.size()
            + self.shadow_camera_buffer.size();
        let depth = (self.width as u64) * (self.height as u64) * 4;
        let id_buffer = (self.width as u64) * (self.height as u64) * 4;
        let shadow = (SHADOW_SIZE as u64) * (SHADOW_SIZE as u64) * 4;
        let meshes: u64 = self.gpu_meshes.iter().flatten().map(|m| m.gpu_bytes()).sum();
        let batches: u64 = self.gpu_batches.iter().map(|b| b.gpu_bytes()).sum();
        camera + depth + id_buffer + shadow + meshes + batches
    }


}
