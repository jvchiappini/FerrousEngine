//! BIM renderer: instanced PBR-lite meshes, constant-pixel edges, clipping
//! planes with filled stencil caps and partial per-element uploads.

use std::sync::Arc;

use ferrous_core::scene::Camera;

use crate::clip::{ClipPlane, MAX_CLIP_PLANES};
use crate::gpu_helpers::{create_id_texture, depth_attachment, SHADOW_SIZE};
use crate::gpu_mesh::{BatchUploadStats, GpuBatch, GpuMesh};
use crate::id_readback::{IdReadback, PickError, DEFAULT_PICK_SLOTS};
use crate::pipelines::BimPipelines;
use crate::scene::BimScene;
use crate::uniforms::{BimCameraUniform, BimLighting, ShadowUniform};

pub(super) const CAP_PLANE_STRIDE: u64 = 256;

mod frame;
mod passes;
mod setup;
mod shadow;
mod studio;
mod targets;

pub use studio::StudioLook;
use targets::RenderTargets;

/// Default MSAA sample count (off); enable 4x explicitly with
/// `set_msaa_samples(4)` or `new_with_msaa(..., 4)` on capable devices.
pub const DEFAULT_MSAA_SAMPLES: u32 = 1;

fn normalize_msaa(samples: u32) -> u32 {
    if samples <= 1 {
        1
    } else {
        4
    }
}

/// One transparent instance sorted back-to-front for the blend pass.
#[derive(Debug, Clone, Copy)]
pub(super) struct TransparentInstance {
    pub batch: usize,
    pub slot: u32,
    pub distance_sq: f32,
}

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
    camera_layout: wgpu::BindGroupLayout,
    shadow_layout: wgpu::BindGroupLayout,
    cap_layout: wgpu::BindGroupLayout,
    msaa_samples: u32,
    pipelines: BimPipelines,
    _shadow_texture: wgpu::Texture,
    shadow_view: wgpu::TextureView,
    shadow_bind_group: wgpu::BindGroup,
    shadow_uniform_buffer: wgpu::Buffer,
    shadow_camera_buffer: wgpu::Buffer,
    shadow_camera_bind_group: wgpu::BindGroup,
    targets: RenderTargets,
    id_texture: wgpu::Texture,
    id_view: wgpu::TextureView,
    id_readback: IdReadback,
    selected: Option<u64>,
    hovered: Option<u64>,
    shadow_dirty: bool,
    color_dirty: bool,
    shadow_enabled: bool,
    shadows_enabled: bool,
    last_scene_revision: u64,
    last_view_proj: Option<[f32; 16]>,
    last_clear_color: Option<[f64; 4]>,
    lighting: BimLighting,
    edge_width_px: f32,
    clip_planes: Vec<ClipPlane>,
    gpu_meshes: Vec<Option<GpuMesh>>,
    uploaded_revisions: Vec<u64>,
    gpu_batches: Vec<GpuBatch>,
    studio: Option<studio::Studio>,
}

impl BimRenderer {
    /// Builds the renderer with the default MSAA setting (off).
    pub fn new(
        device: Arc<wgpu::Device>,
        queue: Arc<wgpu::Queue>,
        format: wgpu::TextureFormat,
        width: u32,
        height: u32,
    ) -> Self {
        Self::new_with_msaa(device, queue, format, width, height, DEFAULT_MSAA_SAMPLES)
    }

    /// Builds the pipelines and GPU state for `width × height` with a chosen
    /// MSAA sample count (1 = off, 4 = 4x; other values snap to 1 or 4).
    pub fn new_with_msaa(
        device: Arc<wgpu::Device>,
        queue: Arc<wgpu::Queue>,
        format: wgpu::TextureFormat,
        width: u32,
        height: u32,
        samples: u32,
    ) -> Self {
        let samples = normalize_msaa(samples);
        let resources = setup::create_resources(&device, &queue, width, height);
        let pipelines = BimPipelines::new(
            &device,
            &resources.camera_layout,
            &resources.shadow_layout,
            &resources.cap_layout,
            format,
            samples,
        );
        let targets = RenderTargets::new(&device, format, width, height, samples);
        let (id_texture, id_view) = create_id_texture(&device, width, height);
        let id_readback = IdReadback::new(&device, DEFAULT_PICK_SLOTS);
        Self {
            device,
            queue,
            format,
            width,
            height,
            camera_buffer: resources.camera_buffer,
            camera_bind_group: resources.camera_bind_group,
            cap_bind_group: resources.cap_bind_group,
            plane_buffer: resources.plane_buffer,
            camera_layout: resources.camera_layout,
            shadow_layout: resources.shadow_layout,
            cap_layout: resources.cap_layout,
            msaa_samples: samples,
            pipelines,
            _shadow_texture: resources.shadow_texture,
            shadow_view: resources.shadow_view,
            shadow_bind_group: resources.shadow_bind_group,
            shadow_uniform_buffer: resources.shadow_uniform_buffer,
            shadow_camera_buffer: resources.shadow_camera_buffer,
            shadow_camera_bind_group: resources.shadow_camera_bind_group,
            targets,
            id_texture,
            id_view,
            id_readback,
            selected: None,
            hovered: None,
            shadow_dirty: true,
            color_dirty: true,
            shadow_enabled: false,
            shadows_enabled: true,
            last_scene_revision: u64::MAX,
            last_view_proj: None,
            last_clear_color: None,
            lighting: BimLighting::default(),
            edge_width_px: 1.5,
            clip_planes: Vec::new(),
            gpu_meshes: Vec::new(),
            uploaded_revisions: Vec::new(),
            gpu_batches: Vec::new(),
            studio: None,
        }
    }

    pub fn format(&self) -> wgpu::TextureFormat {
        self.format
    }

    /// Current MSAA sample count (1 or 4).
    pub fn msaa_samples(&self) -> u32 {
        self.msaa_samples
    }

    /// Enables (4) or disables (1) MSAA. Pipelines and targets are rebuilt.
    pub fn set_msaa_samples(&mut self, samples: u32) {
        let samples = normalize_msaa(samples);
        if samples == self.msaa_samples {
            return;
        }
        self.msaa_samples = samples;
        self.pipelines = BimPipelines::new(
            &self.device,
            &self.camera_layout,
            &self.shadow_layout,
            &self.cap_layout,
            self.format,
            samples,
        );
        self.targets =
            RenderTargets::new(&self.device, self.format, self.width, self.height, samples);
        self.mark_dirty();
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

    /// Enables or disables shadow-map rendering and sampling. Disabling drops
    /// the shadow pass from the next frame; re-enabling rebuilds the map once.
    pub fn set_shadows_enabled(&mut self, enabled: bool) {
        if self.shadows_enabled != enabled {
            self.shadows_enabled = enabled;
            self.shadow_dirty = true;
            self.color_dirty = true;
        }
    }

    pub fn shadows_enabled(&self) -> bool {
        self.shadows_enabled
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
    pub fn poll_pick(&mut self, scene: &BimScene) -> Option<Result<Option<u64>, PickError>> {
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
        self.targets = RenderTargets::new(device, self.format, width, height, self.msaa_samples);
        let (id_texture, id_view) = create_id_texture(device, width, height);
        self.id_texture = id_texture;
        self.id_view = id_view;
        self.resize_studio();
        self.mark_dirty();
    }

    /// Resident GPU bytes: uniforms, depth target, meshes and batches.
    pub fn gpu_bytes(&self) -> u64 {
        let camera = self.camera_buffer.size()
            + self.plane_buffer.size()
            + self.shadow_uniform_buffer.size()
            + self.shadow_camera_buffer.size();
        let render_targets = self.targets.gpu_bytes();
        let id_buffer = (self.width as u64) * (self.height as u64) * 4;
        let shadow = (SHADOW_SIZE as u64) * (SHADOW_SIZE as u64) * 4;
        let meshes: u64 = self
            .gpu_meshes
            .iter()
            .flatten()
            .map(|m| m.gpu_bytes())
            .sum();
        let batches: u64 = self.gpu_batches.iter().map(|b| b.gpu_bytes()).sum();
        camera + render_targets + id_buffer + shadow + meshes + batches
    }
}
