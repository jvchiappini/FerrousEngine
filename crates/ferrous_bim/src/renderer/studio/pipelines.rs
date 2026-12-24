//! Render pipelines of the realistic look.

use super::gpu::{Layouts, HDR};
use crate::geometry::{BimInstance, BimVertex};
use crate::shaders;

/// What changes from one studio pipeline to the next.
struct Recipe<'a> {
    label: &'a str,
    shader: &'a wgpu::ShaderModule,
    layout: &'a wgpu::PipelineLayout,
    entries: [&'a str; 2],
    /// Reads mesh and instance vertex buffers.
    meshes: bool,
    target: wgpu::ColorTargetState,
    depth: Option<wgpu::DepthStencilState>,
    cull: Option<wgpu::Face>,
}

fn pipeline(device: &wgpu::Device, r: Recipe<'_>) -> wgpu::RenderPipeline {
    let buffers = [BimVertex::layout(), BimInstance::layout()];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(r.label),
        layout: Some(r.layout),
        vertex: wgpu::VertexState {
            module: r.shader,
            entry_point: Some(r.entries[0]),
            buffers: if r.meshes { &buffers } else { &[] },
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: r.shader,
            entry_point: Some(r.entries[1]),
            targets: &[Some(r.target)],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: if r.label.contains("floor") {
                wgpu::PrimitiveTopology::TriangleStrip
            } else {
                wgpu::PrimitiveTopology::TriangleList
            },
            cull_mode: r.cull,
            ..Default::default()
        },
        depth_stencil: r.depth,
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
        cache: None,
    })
}

fn color(
    format: wgpu::TextureFormat,
    blend: Option<wgpu::BlendState>,
    write: bool,
) -> wgpu::ColorTargetState {
    wgpu::ColorTargetState {
        format,
        blend,
        write_mask: if write {
            wgpu::ColorWrites::ALL
        } else {
            wgpu::ColorWrites::empty()
        },
    }
}

fn depth(
    write: bool,
    compare: wgpu::CompareFunction,
    stencil: [wgpu::StencilFaceState; 2],
) -> wgpu::DepthStencilState {
    wgpu::DepthStencilState {
        format: wgpu::TextureFormat::Depth24PlusStencil8,
        depth_write_enabled: write,
        depth_compare: compare,
        stencil: wgpu::StencilState {
            front: stencil[0],
            back: stencil[1],
            read_mask: 0xFF,
            write_mask: 0xFF,
        },
        bias: wgpu::DepthBiasState::default(),
    }
}

fn face(compare: wgpu::CompareFunction, pass_op: wgpu::StencilOperation) -> wgpu::StencilFaceState {
    wgpu::StencilFaceState {
        compare,
        fail_op: wgpu::StencilOperation::Keep,
        depth_fail_op: wgpu::StencilOperation::Keep,
        pass_op,
    }
}

pub(super) fn scene_pipelines(
    device: &wgpu::Device,
    camera: &wgpu::BindGroupLayout,
    layouts: &Layouts,
) -> [wgpu::RenderPipeline; 5] {
    use wgpu::{CompareFunction as Compare, StencilOperation as Op};
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("BIM studio shader"),
        source: wgpu::ShaderSource::Wgsl(shaders::BIM_STUDIO.into()),
    });
    let layout = |groups: &[&wgpu::BindGroupLayout]| {
        device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("BIM studio pipeline layout"),
            bind_group_layouts: groups,
            push_constant_ranges: &[],
        })
    };
    let scene = layout(&[camera, &layouts.studio]);
    let cut = layout(&[camera, &layouts.studio, &layouts.plane]);
    let keep = [face(Compare::Always, Op::Keep); 2];
    let make = |label, layout, entries, meshes, target, depth, cull| {
        pipeline(
            device,
            Recipe {
                label,
                shader: &shader,
                layout,
                entries,
                meshes,
                target,
                depth: Some(depth),
                cull,
            },
        )
    };
    let back = Some(wgpu::Face::Back);
    let solid = || color(HDR, None, true);
    [
        make(
            "BIM studio mesh",
            &scene,
            ["vs_main", "fs_main"],
            true,
            solid(),
            depth(true, Compare::Less, keep),
            back,
        ),
        make(
            "BIM studio blend",
            &scene,
            ["vs_main", "fs_blend"],
            true,
            color(HDR, Some(wgpu::BlendState::ALPHA_BLENDING), true),
            depth(false, Compare::LessEqual, keep),
            back,
        ),
        make(
            "BIM studio floor",
            &scene,
            ["vs_floor", "fs_floor"],
            false,
            solid(),
            depth(true, Compare::Less, keep),
            None,
        ),
        make(
            "BIM studio cut mask",
            &scene,
            ["vs_main", "fs_main"],
            true,
            color(HDR, None, false),
            depth(
                false,
                Compare::Always,
                [
                    face(Compare::Always, Op::DecrementWrap),
                    face(Compare::Always, Op::IncrementWrap),
                ],
            ),
            None,
        ),
        make(
            "BIM studio cut face",
            &cut,
            ["vs_cap", "fs_cap"],
            false,
            solid(),
            depth(
                true,
                Compare::LessEqual,
                [face(Compare::NotEqual, Op::Keep); 2],
            ),
            None,
        ),
    ]
}

pub(super) fn post_pipelines(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    output: wgpu::TextureFormat,
) -> [wgpu::RenderPipeline; 2] {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("BIM studio post shader"),
        source: wgpu::ShaderSource::Wgsl(shaders::BIM_STUDIO_POST.into()),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("BIM studio post pipeline layout"),
        bind_group_layouts: &[layout],
        push_constant_ranges: &[],
    });
    let share = wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::Constant,
        dst_factor: wgpu::BlendFactor::OneMinusConstant,
        operation: wgpu::BlendOperation::Add,
    };
    let running = wgpu::BlendState {
        color: share,
        alpha: share,
    };
    let make = |label, entry, target| {
        pipeline(
            device,
            Recipe {
                label,
                shader: &shader,
                layout: &layout,
                entries: ["vs_main", entry],
                meshes: false,
                target,
                depth: None,
                cull: None,
            },
        )
    };
    [
        make("BIM studio add", "fs_add", color(HDR, Some(running), true)),
        make("BIM studio show", "fs_show", color(output, None, true)),
    ]
}
