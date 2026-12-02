//! The Pure2D root and its one full-target present pass.
//!
//! The Pure2D path renders every frame into an `Rgba16Float` root so the
//! chosen [`BlendSpace2d`] applies to shapes, sprites, text, layers, effects,
//! masks and composites.  This module owns that root and the pass that writes
//! it to the real sRGB target (window swapchain or headless readback target).
//!
//! The present pass is not an effect: it runs once per frame, after the 2D
//! draw and before the GUI pass, and never blends.  See
//! [`crate::render::BlendSpace2d`] and `assets/shaders/present_2d.wgsl`.

use std::sync::Arc;

use crate::render::pipeline::Pipeline2dDesc;
use crate::render::pipeline::{build_2d_pipeline, create_shader};
use crate::render::BlendSpace2d;

/// The intermediate 2D target format.  `Rgba16Float` keeps the blend result
/// out of 8-bit quantisation; it is already the format of every Pure2D layer.
pub const ROOT_FORMAT_2D: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// Pipelines that write the root to the output target.
pub struct PresentPipeline {
    device: Arc<wgpu::Device>,
    linear: wgpu::RenderPipeline,
    srgb: wgpu::RenderPipeline,
    /// Bind group 0: source texture + sampler.
    pub texture_bind_group_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
}

impl PresentPipeline {
    /// Builds the present pipelines for `target_format` (the real output).
    pub fn new(device: Arc<wgpu::Device>, target_format: wgpu::TextureFormat) -> Self {
        // The present samples texel centres 1:1, so a non-filtering layout works
        // on every adapter that can render `Rgba16Float`, filterable or not.
        let texture_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Present 2D Bind Group Layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            multisampled: false,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::NonFiltering),
                        count: None,
                    },
                ],
            });
        let shader = create_shader(
            &device,
            "2D Present Shader",
            include_str!("../../../../assets/shaders/present_2d.wgsl").to_string(),
        );
        let make = |entry: &'static str| {
            let bgls = [&texture_bind_group_layout];
            build_2d_pipeline(
                &device,
                Pipeline2dDesc {
                    label: "2D Present WGPU Pipeline",
                    format: target_format,
                    depth_format: None,
                    sample_count: 1,
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    shader: &shader,
                    vertex_entry: "vs_main",
                    fragment_entry: entry,
                    vertex_buffers: &[],
                    bind_group_layouts: &bgls,
                    depth_write_enabled: false,
                    depth_compare: wgpu::CompareFunction::Always,
                    blend: None,
                },
                None,
            )
        };
        let linear = make("fs_linear");
        let srgb = make("fs_srgb");
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Present 2D Sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            mipmap_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        Self {
            device,
            linear,
            srgb,
            texture_bind_group_layout,
            sampler,
        }
    }

    /// Allocates a root target at `width` x `height` and its bind group.
    #[must_use]
    pub fn create_target(&self, width: u32, height: u32) -> PresentTarget {
        let (width, height) = (width.max(1), height.max(1));
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Pure2D Root Target"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: ROOT_FORMAT_2D,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Present 2D Bind Group"),
            layout: &self.texture_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        PresentTarget {
            texture,
            view,
            bind_group,
            width,
            height,
        }
    }

    /// Encodes the full-target present of `target` into `dest`.
    pub fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &PresentTarget,
        dest: &wgpu::TextureView,
        space: BlendSpace2d,
    ) {
        let pipeline = if space.is_srgb() {
            &self.srgb
        } else {
            &self.linear
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Pure2D Present Pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: dest,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &target.bind_group, &[]);
        pass.draw(0..3, 0..1);
    }
}

/// One `Rgba16Float` Pure2D root and the bind group that presents it.
pub struct PresentTarget {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    bind_group: wgpu::BindGroup,
    width: u32,
    height: u32,
}

impl PresentTarget {
    /// The attachment view the 2D pass renders into.
    #[must_use]
    pub fn view(&self) -> &wgpu::TextureView {
        &self.view
    }

    /// The texture behind [`Self::view`] (needed for backdrop composites).
    #[must_use]
    pub fn texture(&self) -> &wgpu::Texture {
        &self.texture
    }

    /// Size in pixels.
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Resident bytes (one 16-bit RGBA texel per pixel).
    #[must_use]
    pub fn bytes(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height) * 8
    }
}
