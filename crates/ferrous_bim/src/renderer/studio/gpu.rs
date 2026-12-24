//! Targets, layouts and bind groups of the realistic look.

use super::light::{StudioUniform, SHADOW_SIZE};
use super::pipelines::{post_pipelines, scene_pipelines};
use crate::clip::MAX_CLIP_PLANES;
use crate::gpu_helpers::{create_depth, create_shadow_sampler, uniform_layout};
use crate::pipelines::build_shadow_pipeline;
use crate::renderer::CAP_PLANE_STRIDE;
use crate::uniforms::BimCameraUniform;

pub(super) const HDR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

pub(super) struct ShadowView {
    pub view: wgpu::TextureView,
    pub camera: wgpu::Buffer,
    pub camera_group: wgpu::BindGroup,
}

pub(super) struct Targets {
    pub depth: wgpu::TextureView,
    pub frame: wgpu::TextureView,
    pub average: wgpu::TextureView,
    pub post_group: wgpu::BindGroup,
}

pub(super) struct StudioGpu {
    pub uniform: wgpu::Buffer,
    pub group: wgpu::BindGroup,
    pub plane_group: wgpu::BindGroup,
    pub post: wgpu::Buffer,
    pub sun: ShadowView,
    pub sky: ShadowView,
    pub targets: Targets,
    pub shadow: wgpu::RenderPipeline,
    pub mesh: wgpu::RenderPipeline,
    pub blend: wgpu::RenderPipeline,
    pub floor: wgpu::RenderPipeline,
    pub cap_stencil: wgpu::RenderPipeline,
    pub cap: wgpu::RenderPipeline,
    pub add: wgpu::RenderPipeline,
    pub show: wgpu::RenderPipeline,
    post_layout: wgpu::BindGroupLayout,
}

fn buffer(device: &wgpu::Device, label: &str, size: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: size as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn texture(
    device: &wgpu::Device,
    label: &str,
    size: (u32, u32),
    format: wgpu::TextureFormat,
) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: size.0.max(1),
                height: size.1.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
        .create_view(&wgpu::TextureViewDescriptor::default())
}

fn entry(binding: u32, ty: wgpu::BindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
        ty,
        count: None,
    }
}

const UNIFORM: wgpu::BindingType = wgpu::BindingType::Buffer {
    ty: wgpu::BufferBindingType::Uniform,
    has_dynamic_offset: false,
    min_binding_size: None,
};

const fn sampled(sample_type: wgpu::TextureSampleType) -> wgpu::BindingType {
    wgpu::BindingType::Texture {
        sample_type,
        view_dimension: wgpu::TextureViewDimension::D2,
        multisampled: false,
    }
}

impl Targets {
    fn new(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        post: &wgpu::Buffer,
        size: (u32, u32),
    ) -> Self {
        let frame = texture(device, "BIM studio frame", size, HDR);
        let average = texture(device, "BIM studio average", size, HDR);
        // The adding pass writes `average`, so it must not be bound there: it
        // only reads `frame`, and binds it in both slots.
        let post_group = post_group(device, layout, post, &frame, &average);
        Self {
            depth: create_depth(device, size.0, size.1, 1).1,
            frame,
            average,
            post_group,
        }
    }
}

fn post_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    post: &wgpu::Buffer,
    frame: &wgpu::TextureView,
    average: &wgpu::TextureView,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("BIM studio post group"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: post.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(frame),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(average),
            },
        ],
    })
}

fn shadow_view(device: &wgpu::Device, camera_layout: &wgpu::BindGroupLayout) -> ShadowView {
    let view = texture(
        device,
        "BIM studio shadow",
        (SHADOW_SIZE, SHADOW_SIZE),
        wgpu::TextureFormat::Depth32Float,
    );
    let camera = buffer(
        device,
        "BIM studio shadow camera",
        std::mem::size_of::<BimCameraUniform>(),
    );
    let camera_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("BIM studio shadow camera group"),
        layout: camera_layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: camera.as_entire_binding(),
        }],
    });
    ShadowView {
        view,
        camera,
        camera_group,
    }
}

pub(super) struct Layouts {
    pub studio: wgpu::BindGroupLayout,
    pub plane: wgpu::BindGroupLayout,
    pub post: wgpu::BindGroupLayout,
}

impl Layouts {
    fn new(device: &wgpu::Device) -> Self {
        let map = sampled(wgpu::TextureSampleType::Depth);
        let image = sampled(wgpu::TextureSampleType::Float { filterable: false });
        let layout = |label: &str, entries: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries,
            })
        };
        Self {
            studio: layout(
                "BIM studio layout",
                &[
                    entry(0, UNIFORM),
                    entry(
                        1,
                        wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    ),
                    entry(2, map),
                    entry(3, map),
                ],
            ),
            plane: uniform_layout(device, "BIM studio cut plane layout", true),
            post: layout(
                "BIM studio post layout",
                &[entry(0, UNIFORM), entry(1, image), entry(2, image)],
            ),
        }
    }
}

impl StudioGpu {
    pub fn new(
        device: &wgpu::Device,
        camera_layout: &wgpu::BindGroupLayout,
        planes: &wgpu::Buffer,
        output: wgpu::TextureFormat,
        size: (u32, u32),
    ) -> Self {
        let layouts = Layouts::new(device);
        let uniform = buffer(
            device,
            "BIM studio uniform",
            std::mem::size_of::<StudioUniform>(),
        );
        let post = buffer(device, "BIM studio post uniform", 32);
        let (sun, sky) = (
            shadow_view(device, camera_layout),
            shadow_view(device, camera_layout),
        );
        let sampler = create_shadow_sampler(device);
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("BIM studio group"),
            layout: &layouts.studio,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&sun.view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&sky.view),
                },
            ],
        });
        debug_assert_eq!(planes.size(), CAP_PLANE_STRIDE * MAX_CLIP_PLANES as u64);
        let plane_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("BIM studio cut plane group"),
            layout: &layouts.plane,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: planes,
                    offset: 0,
                    size: wgpu::BufferSize::new(16),
                }),
            }],
        });
        let targets = Targets::new(device, &layouts.post, &post, size);
        let [mesh, blend, floor, cap_stencil, cap] =
            scene_pipelines(device, camera_layout, &layouts);
        // A cut solid is open: its far walls must cast shadow too.
        let shadow = build_shadow_pipeline(device, camera_layout, None);
        let [add, show] = post_pipelines(device, &layouts.post, output);
        Self {
            uniform,
            group,
            plane_group,
            post,
            sun,
            sky,
            targets,
            shadow,
            mesh,
            blend,
            floor,
            cap_stencil,
            cap,
            add,
            show,
            post_layout: layouts.post,
        }
    }

    pub fn resize(&mut self, device: &wgpu::Device, size: (u32, u32)) {
        self.targets = Targets::new(device, &self.post_layout, &self.post, size);
    }

    /// Group for the adding pass: `average` is its target, so it is not bound.
    pub fn add_group(&self, device: &wgpu::Device) -> wgpu::BindGroup {
        post_group(
            device,
            &self.post_layout,
            &self.post,
            &self.targets.frame,
            &self.targets.frame,
        )
    }
}
