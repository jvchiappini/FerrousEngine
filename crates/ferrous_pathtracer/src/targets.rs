//! Textures the picture is accumulated in, and small wgpu helpers.

pub(crate) const COLOR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Float;
/// Material colour, normals and depth need less precision; together with
/// `COLOR` they fill the 32 bytes per pixel every device guarantees.
pub(crate) const AUX: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

pub(crate) fn texture(device: &wgpu::Device, label: &str, (w, h): (u32, u32), format: wgpu::TextureFormat, usage: wgpu::TextureUsages) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}

fn target(device: &wgpu::Device, label: &str, size: (u32, u32), format: wgpu::TextureFormat) -> wgpu::TextureView {
    let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
    texture(device, label, size, format, usage).create_view(&Default::default())
}

/// Running average: light, material colour, and normal with depth.
pub(crate) struct Average {
    pub views: [wgpu::TextureView; 3],
}

impl Average {
    pub fn new(device: &wgpu::Device, size: (u32, u32)) -> Self {
        Self { views: [("color", COLOR), ("albedo", AUX), ("guide", AUX)].map(|(l, f)| target(device, l, size, f)) }
    }
}

pub(crate) struct Targets {
    pub size: (u32, u32),
    pub averages: [Average; 2],
    pub clean: [wgpu::TextureView; 2],
}

impl Targets {
    pub fn new(device: &wgpu::Device, size: (u32, u32)) -> Self {
        Self {
            size,
            averages: [Average::new(device, size), Average::new(device, size)],
            clean: [target(device, "clean a", size, AUX), target(device, "clean b", size, AUX)],
        }
    }
}

pub(crate) fn uniform_entry() -> wgpu::BindGroupLayoutEntry {
    let ty = wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None };
    wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::FRAGMENT, ty, count: None }
}

pub(crate) fn texture_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    let ty = wgpu::BindingType::Texture {
        sample_type: wgpu::TextureSampleType::Float { filterable: false },
        view_dimension: wgpu::TextureViewDimension::D2,
        multisampled: false,
    };
    wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::FRAGMENT, ty, count: None }
}

pub(crate) fn pipeline(device: &wgpu::Device, module: &wgpu::ShaderModule, entry: &str, layouts: &[&wgpu::BindGroupLayout], formats: &[wgpu::TextureFormat]) -> wgpu::RenderPipeline {
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some(entry), bind_group_layouts: layouts, push_constant_ranges: &[] });
    let targets: Vec<_> = formats.iter().map(|&f| Some(f.into())).collect();
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(entry),
        layout: Some(&layout),
        vertex: wgpu::VertexState { module, entry_point: Some("vs_full"), compilation_options: Default::default(), buffers: &[] },
        fragment: Some(wgpu::FragmentState { module, entry_point: Some(entry), compilation_options: Default::default(), targets: &targets }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview: None,
        cache: None,
    })
}

/// Full-screen triangle limited to `area` (x, y, width, height).
pub(crate) fn draw(encoder: &mut wgpu::CommandEncoder, pipeline: &wgpu::RenderPipeline, groups: &[&wgpu::BindGroup], views: &[&wgpu::TextureView], area: [u32; 4], load: wgpu::LoadOp<wgpu::Color>) {
    let ops = wgpu::Operations { load, store: wgpu::StoreOp::Store };
    let attachments: Vec<_> = views.iter().map(|view| Some(wgpu::RenderPassColorAttachment { view, resolve_target: None, ops })).collect();
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some("path tracer"), color_attachments: &attachments, ..Default::default() });
    pass.set_pipeline(pipeline);
    for (i, group) in groups.iter().enumerate() {
        pass.set_bind_group(i as u32, *group, &[]);
    }
    pass.set_scissor_rect(area[0], area[1], area[2], area[3]);
    pass.draw(0..3, 0..1);
}
