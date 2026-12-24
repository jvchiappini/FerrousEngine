use crate::gpu_helpers::{create_color_target, create_depth};

/// Colour/depth render targets owned by the BIM renderer.
///
/// With MSAA enabled the main pass renders into a multisampled colour and
/// depth target and resolves to the caller's view; the id pass keeps its own
/// single-sample depth target so the id buffer stays without MSAA.
pub(super) struct RenderTargets {
    pub _depth_texture: wgpu::Texture,
    pub depth_view: wgpu::TextureView,
    msaa_color: Option<(wgpu::Texture, wgpu::TextureView)>,
    id_depth: Option<(wgpu::Texture, wgpu::TextureView)>,
    bytes: u64,
}

impl RenderTargets {
    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        width: u32,
        height: u32,
        samples: u32,
    ) -> Self {
        let (depth_texture, depth_view) = create_depth(device, width, height, samples);
        let msaa_color = if samples > 1 {
            Some(create_color_target(device, format, width, height, samples))
        } else {
            None
        };
        let id_depth = if samples > 1 {
            Some(create_depth(device, width, height, 1))
        } else {
            None
        };
        let base = width.max(1) as u64 * height.max(1) as u64 * 4;
        let bytes = if samples > 1 {
            base * (samples as u64 * 2 + 1)
        } else {
            base
        };
        Self {
            _depth_texture: depth_texture,
            depth_view,
            msaa_color,
            id_depth,
            bytes,
        }
    }

    pub fn main_color_view<'a>(&'a self, target: &'a wgpu::TextureView) -> &'a wgpu::TextureView {
        self.msaa_color
            .as_ref()
            .map(|(_, view)| view)
            .unwrap_or(target)
    }

    pub fn resolve_target<'a>(
        &'a self,
        target: &'a wgpu::TextureView,
    ) -> Option<&'a wgpu::TextureView> {
        self.msaa_color.as_ref().map(|_| target)
    }

    pub fn id_depth_view(&self) -> &wgpu::TextureView {
        self.id_depth
            .as_ref()
            .map(|(_, view)| view)
            .unwrap_or(&self.depth_view)
    }

    pub fn id_depth_needs_clear(&self) -> bool {
        self.id_depth.is_some()
    }

    pub fn gpu_bytes(&self) -> u64 {
        self.bytes
    }
}
