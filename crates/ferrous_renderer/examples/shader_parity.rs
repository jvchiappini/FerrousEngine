//! Renders one fixed scene through `pbr.wgsl` and `instanced.wgsl` into raw
//! RGBA + PNG files so two source revisions can be compared pixel by pixel.

use std::fs::File;
use std::io::BufWriter;
use std::sync::Arc;

use bytemuck::bytes_of;
use ferrous_core::context::EngineContext;
use ferrous_core::scene::Camera;
use ferrous_renderer::geometry::Mesh;
use ferrous_renderer::headless::OffscreenTarget;
use ferrous_renderer::pipeline::{InstancingPipeline, PbrPipeline, PipelineLayouts};
use ferrous_renderer::resources::camera::CameraUniform;
use ferrous_renderer::resources::light::DirectionalLightUniform;
use ferrous_renderer::resources::material::MaterialUniformPbr;
use ferrous_renderer::resources::Environment;
use glam::{Mat4, Vec3};

const WIDTH: u32 = 320;
const HEIGHT: u32 = 240;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

fn write_outputs(dir: &str, name: &str, pixels: &[u8]) {
    let raw_path = format!("{dir}/{name}.rgba");
    std::fs::write(&raw_path, pixels).expect("write raw");
    let file = File::create(format!("{dir}/{name}.png")).expect("create png");
    let mut enc = png::Encoder::new(BufWriter::new(file), WIDTH, HEIGHT);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().expect("png header");
    writer.write_image_data(pixels).expect("png data");
}

fn main() {
    let dir = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "tmp/visor2/paridade".to_string());
    std::fs::create_dir_all(&dir).expect("mkdir");
    let context = pollster::block_on(EngineContext::new()).expect("headless GPU");
    let device = Arc::new(context.device.clone());
    let queue = Arc::new(context.queue.clone());
    let layouts = PipelineLayouts::new(&device);
    let target = OffscreenTarget::new(&device, WIDTH, HEIGHT, FORMAT);

    let mut camera = Camera::new();
    camera.eye = Vec3::new(2.6, 1.9, 3.1);
    camera.target = Vec3::new(0.0, 0.0, 0.0);
    camera.set_fov_degrees(45.0);
    camera.set_near_far(0.1, 50.0);
    if let ferrous_core::scene::camera::Projection::Perspective { aspect_ratio, .. } =
        &mut camera.projection
    {
        *aspect_ratio = WIDTH as f32 / HEIGHT as f32;
    }
    let mut cam_uniform = CameraUniform::new();
    cam_uniform.update_view_proj(&camera);
    let cam_buffer = Arc::new(device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("parity camera"),
        size: std::mem::size_of::<CameraUniform>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    }));
    queue.write_buffer(&cam_buffer, 0, bytes_of(&cam_uniform));
    let cam_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("parity camera bg"),
        layout: &layouts.camera,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: cam_buffer.as_entire_binding(),
        }],
    });

    let material = MaterialUniformPbr {
        base_color: [0.55, 0.35, 0.22, 1.0],
        metallic_roughness: [0.15, 0.55, 1.0, 1.0],
        ..Default::default()
    };
    let mat_buffer = Arc::new(device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("parity material"),
        size: std::mem::size_of::<MaterialUniformPbr>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    }));
    queue.write_buffer(&mat_buffer, 0, bytes_of(&material));
    let white_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("parity white"),
        size: wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::ImageCopyTexture {
            texture: &white_tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &[255u8, 255, 255, 255],
        wgpu::ImageDataLayout {
            offset: 0,
            bytes_per_row: Some(4),
            rows_per_image: Some(1),
        },
        wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
    );
    let white_view = white_tex.create_view(&wgpu::TextureViewDescriptor::default());
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("parity sampler"),
        ..Default::default()
    });
    let mat_entries: Vec<wgpu::BindGroupEntry> = (0..7)
        .map(|binding| wgpu::BindGroupEntry {
            binding,
            resource: match binding {
                0 => mat_buffer.as_entire_binding(),
                1 => wgpu::BindingResource::Sampler(&sampler),
                _ => wgpu::BindingResource::TextureView(&white_view),
            },
        })
        .collect();
    let mat_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("parity material bg"),
        layout: &layouts.material,
        entries: &mat_entries,
    });

    let env = Environment::new_dummy(&device, &queue, &layouts.lights);
    let light = DirectionalLightUniform {
        intensity: 0.9,
        ..Default::default()
    };
    queue.write_buffer(&env.light_buffer, 0, bytes_of(&light));

    let model = Mat4::from_rotation_y(0.45) * Mat4::from_scale(Vec3::splat(0.8));
    let mut model_data = [0.0f32; 32];
    model_data[..16].copy_from_slice(&model.to_cols_array());
    let model_buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("parity model"),
        size: 128,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&model_buffer, 0, bytemuck::cast_slice(&model_data));
    let model_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("parity model bg"),
        layout: &layouts.model,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer: &model_buffer,
                offset: 0,
                size: std::num::NonZeroU64::new(128),
            }),
        }],
    });
    let instance_buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("parity instance"),
        size: 64,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&instance_buffer, 0, bytes_of(&model));
    let instance_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("parity instance bg"),
        layout: &layouts.instance,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: instance_buffer.as_entire_binding(),
        }],
    });

    let pbr = PbrPipeline::new(
        &device,
        FORMAT,
        1,
        layouts.clone(),
        Some(wgpu::Face::Back),
        None,
        true,
    );
    let instanced = InstancingPipeline::new(
        &device,
        FORMAT,
        1,
        layouts.clone(),
        Some(wgpu::Face::Back),
        None,
        true,
    );
    let mesh = Mesh::cube(&device);
    let depth = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("parity depth"),
        size: wgpu::Extent3d {
            width: WIDTH,
            height: HEIGHT,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth32Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let depth_view = depth.create_view(&wgpu::TextureViewDescriptor::default());

    for (name, pipeline, group1, offsets) in [
        ("pbr", &pbr.inner, &model_bg, &[0u32][..]),
        ("instanced", &instanced.inner, &instance_bg, &[][..]),
    ] {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("parity encoder"),
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("parity pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target.view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.05,
                            g: 0.06,
                            b: 0.08,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &cam_bg, &[]);
            pass.set_bind_group(1, group1, offsets);
            pass.set_bind_group(2, &mat_bg, &[]);
            pass.set_bind_group(3, &*env.bind_group, &[]);
            pass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
            pass.set_index_buffer(mesh.index_buffer.slice(..), mesh.index_format);
            pass.draw_indexed(0..mesh.index_count, 0, 0..1);
        }
        queue.submit(Some(encoder.finish()));
        let mut pixels = Vec::new();
        target
            .read_rgba8_into(&device, &queue, &mut pixels)
            .expect("readback");
        let opaque = pixels.chunks_exact(4).filter(|p| p[0] > 30).count();
        println!("{name}: opaque_pixels={opaque}");
        write_outputs(&dir, name, &pixels);
    }
}
