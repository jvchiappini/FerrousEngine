//! Renders one fixed scene through `pbr.wgsl` and `instanced.wgsl` into raw
//! RGBA + PNG files so two source revisions can be compared pixel by pixel.

use std::fs::File;
use std::io::BufWriter;
use std::sync::Arc;

use bytemuck::bytes_of;
use ferrous_core::context::EngineContext;
use ferrous_core::scene::Camera;
use ferrous_renderer::geometry::{Mesh, Vertex};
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

struct Scene {
    device: Arc<wgpu::Device>,
    queue: Arc<wgpu::Queue>,
    target: OffscreenTarget,
    depth_view: wgpu::TextureView,
    camera: wgpu::BindGroup,
    material: wgpu::BindGroup,
    environment: Environment,
    model: wgpu::BindGroup,
    instance: wgpu::BindGroup,
    mesh: Mesh,
}

fn camera_group(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
) -> wgpu::BindGroup {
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
    let mut uniform = CameraUniform::new();
    uniform.update_view_proj(&camera);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("parity camera"),
        size: std::mem::size_of::<CameraUniform>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&buffer, 0, bytes_of(&uniform));
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("parity camera bg"),
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: buffer.as_entire_binding(),
        }],
    })
}

fn white_view(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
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
            texture: &texture,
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
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

fn material_group(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
) -> wgpu::BindGroup {
    let material = MaterialUniformPbr {
        base_color: [0.55, 0.35, 0.22, 1.0],
        metallic_roughness: [0.15, 0.55, 1.0, 1.0],
        ..Default::default()
    };
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("parity material"),
        size: std::mem::size_of::<MaterialUniformPbr>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&buffer, 0, bytes_of(&material));
    let view = white_view(device, queue);
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("parity sampler"),
        ..Default::default()
    });
    let entries: Vec<wgpu::BindGroupEntry> = (0..7)
        .map(|binding| wgpu::BindGroupEntry {
            binding,
            resource: match binding {
                0 => buffer.as_entire_binding(),
                1 => wgpu::BindingResource::Sampler(&sampler),
                _ => wgpu::BindingResource::TextureView(&view),
            },
        })
        .collect();
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("parity material bg"),
        layout,
        entries: &entries,
    })
}

fn model_and_instance_groups(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layouts: &PipelineLayouts,
) -> (wgpu::BindGroup, wgpu::BindGroup) {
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
    (model_bg, instance_bg)
}

fn depth_texture(device: &wgpu::Device) -> wgpu::TextureView {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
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
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

fn build_scene() -> Scene {
    let context = pollster::block_on(EngineContext::new()).expect("headless GPU");
    let device = context.device.clone();
    let queue = context.queue.clone();
    let layouts = PipelineLayouts::new(&device);
    let environment = Environment::new_dummy(&device, &queue, &layouts.lights);
    let light = DirectionalLightUniform {
        intensity: 0.9,
        ..Default::default()
    };
    queue.write_buffer(&environment.light_buffer, 0, bytes_of(&light));
    let (model, instance) = model_and_instance_groups(&device, &queue, &layouts);
    Scene {
        camera: camera_group(&device, &queue, &layouts.camera),
        material: material_group(&device, &queue, &layouts.material),
        target: OffscreenTarget::new(&device, WIDTH, HEIGHT, FORMAT),
        depth_view: depth_texture(&device),
        mesh: Mesh::cube(&device),
        environment,
        device,
        queue,
        model,
        instance,
    }
}

fn draw_one(
    scene: &Scene,
    pipeline: &wgpu::RenderPipeline,
    group1: &wgpu::BindGroup,
    offsets: &[u32],
) -> Vec<u8> {
    let mut encoder = scene
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("parity encoder"),
        });
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("parity pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &scene.target.view,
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
                view: &scene.depth_view,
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
        pass.set_bind_group(0, &scene.camera, &[]);
        pass.set_bind_group(1, group1, offsets);
        pass.set_bind_group(2, &scene.material, &[]);
        pass.set_bind_group(3, &*scene.environment.bind_group, &[]);
        pass.set_vertex_buffer(0, scene.mesh.vertex_buffer.slice(..));
        pass.set_index_buffer(scene.mesh.index_buffer.slice(..), scene.mesh.index_format);
        pass.draw_indexed(0..scene.mesh.index_count, 0, 0..1);
    }
    scene.queue.submit(Some(encoder.finish()));
    let mut pixels = Vec::new();
    scene
        .target
        .read_rgba8_into(&scene.device, &scene.queue, &mut pixels)
        .expect("readback");
    pixels
}

fn write_outputs(dir: &str, name: &str, pixels: &[u8]) {
    std::fs::write(format!("{dir}/{name}.rgba"), pixels).expect("write raw");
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
    let scene = build_scene();
    let layouts = PipelineLayouts::new(&scene.device);
    let pbr = PbrPipeline::new(
        &scene.device,
        FORMAT,
        1,
        layouts.clone(),
        Some(wgpu::Face::Back),
        None,
        true,
    );
    let instanced = InstancingPipeline::new(
        &scene.device,
        FORMAT,
        1,
        layouts,
        Some(wgpu::Face::Back),
        None,
        true,
    );
    let pbr_pixels = draw_one(&scene, &pbr.inner, &scene.model, &[0]);
    write_outputs(&dir, "pbr", &pbr_pixels);
    let instanced_pixels = draw_one(&scene, &instanced.inner, &scene.instance, &[]);
    write_outputs(&dir, "instanced", &instanced_pixels);
    let _ = std::marker::PhantomData::<Vertex>;
    println!(
        "pbr hash-ready bytes={} instanced bytes={}",
        pbr_pixels.len(),
        instanced_pixels.len()
    );
}
