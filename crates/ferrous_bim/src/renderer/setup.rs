use super::CAP_PLANE_STRIDE;
use crate::clip::MAX_CLIP_PLANES;
use crate::gpu_helpers::{create_shadow_map, create_shadow_sampler, shadow_layout, uniform_layout};
use crate::uniforms::{BimCameraUniform, BimLighting, ShadowUniform};
use ferrous_core::scene::Camera;

pub(super) struct RenderResources {
    pub camera_buffer: wgpu::Buffer,
    pub camera_bind_group: wgpu::BindGroup,
    pub cap_bind_group: wgpu::BindGroup,
    pub plane_buffer: wgpu::Buffer,
    pub camera_layout: wgpu::BindGroupLayout,
    pub shadow_layout: wgpu::BindGroupLayout,
    pub cap_layout: wgpu::BindGroupLayout,
    pub shadow_texture: wgpu::Texture,
    pub shadow_view: wgpu::TextureView,
    pub shadow_bind_group: wgpu::BindGroup,
    pub shadow_uniform_buffer: wgpu::Buffer,
    pub shadow_camera_buffer: wgpu::Buffer,
    pub shadow_camera_bind_group: wgpu::BindGroup,
}

fn create_cap_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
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
    })
}

fn create_camera_group(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    camera_layout: &wgpu::BindGroupLayout,
    cap_layout: &wgpu::BindGroupLayout,
    width: u32,
    height: u32,
) -> (wgpu::Buffer, wgpu::BindGroup, wgpu::Buffer, wgpu::BindGroup) {
    let initial =
        BimCameraUniform::from_camera(&Camera::new(), width, height, &BimLighting::default());
    let camera_buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("BIM camera uniform"),
        size: std::mem::size_of::<BimCameraUniform>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&camera_buffer, 0, bytemuck::bytes_of(&initial));
    let camera_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("BIM camera bind group"),
        layout: camera_layout,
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
        layout: cap_layout,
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
    (
        camera_buffer,
        camera_bind_group,
        plane_buffer,
        cap_bind_group,
    )
}

struct ShadowResources {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    bind_group: wgpu::BindGroup,
    uniform_buffer: wgpu::Buffer,
    camera_buffer: wgpu::Buffer,
    camera_bind_group: wgpu::BindGroup,
}

fn create_shadow_resources(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    shadow_layout: &wgpu::BindGroupLayout,
    camera_layout: &wgpu::BindGroupLayout,
) -> ShadowResources {
    let (texture, view) = create_shadow_map(device);
    let sampler = create_shadow_sampler(device);
    let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("BIM shadow uniform"),
        size: std::mem::size_of::<ShadowUniform>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let initial = ShadowUniform {
        light_view_proj: glam::Mat4::IDENTITY.to_cols_array_2d(),
        params: [0.0; 4],
    };
    queue.write_buffer(&uniform_buffer, 0, bytemuck::bytes_of(&initial));
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("BIM shadow bind group"),
        layout: shadow_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(&sampler),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(&view),
            },
        ],
    });
    let camera_buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("BIM shadow camera uniform"),
        size: std::mem::size_of::<BimCameraUniform>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let camera_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("BIM shadow camera bind group"),
        layout: camera_layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: camera_buffer.as_entire_binding(),
        }],
    });
    ShadowResources {
        texture,
        view,
        bind_group,
        uniform_buffer,
        camera_buffer,
        camera_bind_group,
    }
}

pub(super) fn create_resources(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    width: u32,
    height: u32,
) -> RenderResources {
    let camera_layout = uniform_layout(device, "BIM camera layout", false);
    let shadow_layout = shadow_layout(device);
    let cap_layout = create_cap_layout(device);
    let (camera_buffer, camera_bind_group, plane_buffer, cap_bind_group) =
        create_camera_group(device, queue, &camera_layout, &cap_layout, width, height);
    let shadow = create_shadow_resources(device, queue, &shadow_layout, &camera_layout);
    RenderResources {
        camera_buffer,
        camera_bind_group,
        cap_bind_group,
        plane_buffer,
        camera_layout,
        shadow_layout,
        cap_layout,
        shadow_texture: shadow.texture,
        shadow_view: shadow.view,
        shadow_bind_group: shadow.bind_group,
        shadow_uniform_buffer: shadow.uniform_buffer,
        shadow_camera_buffer: shadow.camera_buffer,
        shadow_camera_bind_group: shadow.camera_bind_group,
    }
}
