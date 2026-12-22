//! BIM renderer: one instanced PBR-lite pipeline drawing all boxes of a scene
//! from large storage buffers, with partial per-element uploads.

use std::sync::Arc;

use ferrous_core::scene::Camera;

use crate::gpu_mesh::{BatchUploadStats, GpuBatch, GpuMesh};
use crate::scene::BimScene;
use crate::uniforms::{BimLighting, CameraUniform};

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
    instance_layout: wgpu::BindGroupLayout,
    edge_layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
    edge_pipeline: wgpu::RenderPipeline,
    edge_width_px: f32,
    depth_texture: wgpu::Texture,
    depth_view: wgpu::TextureView,
    lighting: BimLighting,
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
        let camera_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("BIM camera layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let instance_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("BIM instance layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let edge_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("BIM edge layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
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
        let pipeline = build_pipeline(&device, &camera_layout, &instance_layout, format);
        let edge_pipeline = build_edge_pipeline(
            &device,
            &camera_layout,
            &instance_layout,
            &edge_layout,
            format,
        );
        let (depth_texture, depth_view) = create_depth(&device, width, height);
        Self {
            device,
            queue,
            format,
            width,
            height,
            camera_buffer,
            camera_bind_group,
            instance_layout,
            edge_layout,
            pipeline,
            edge_pipeline,
            edge_width_px: 1.5,
            depth_texture,
            depth_view,
            lighting: BimLighting::default(),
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
        self.lighting = lighting;
    }

    pub fn lighting(&self) -> BimLighting {
        self.lighting
    }

    /// Sets the edge thickness in pixels (constant on screen at every depth).
    pub fn set_edge_width_px(&mut self, width_px: f32) {
        self.edge_width_px = width_px.max(0.5);
    }

    pub fn edge_width_px(&self) -> f32 {
        self.edge_width_px
    }

    /// Resizes the depth target to match a new viewport.
    pub fn resize(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        if self.width == width && self.height == height {
            return;
        }
        self.width = width;
        self.height = height;
        let (texture, view) = create_depth(device, width, height);
        self.depth_texture = texture;
        self.depth_view = view;
    }

    /// Resident GPU bytes: camera uniform, depth target, meshes and batches.
    pub fn gpu_bytes(&self) -> u64 {
        let camera = self.camera_buffer.size();
        let depth = (self.width as u64) * (self.height as u64) * 4;
        let meshes: u64 = self.gpu_meshes.iter().flatten().map(|m| m.gpu_bytes()).sum();
        let batches: u64 = self.gpu_batches.iter().map(|b| b.gpu_bytes()).sum();
        camera + depth + meshes + batches
    }

    /// Syncs dirty meshes and instance ranges to the GPU, returning upload
    /// counters. Only changed element slots reach `queue.write_buffer`.
    pub fn sync_scene(&mut self, scene: &mut BimScene) -> BatchUploadStats {
        let mesh_count = scene.meshes().len();
        self.gpu_meshes.resize_with(mesh_count, || None);
        self.uploaded_revisions.resize(mesh_count, 0);
        for id in 0..mesh_count {
            let entry = &scene.meshes()[id];
            if self.uploaded_revisions[id] != entry.revision {
                self.gpu_meshes[id] = GpuMesh::upload(
                    &self.device,
                    &entry.mesh,
                    entry.revision,
                    &format!("BIM mesh {id}"),
                    &self.edge_layout,
                );
                self.uploaded_revisions[id] = entry.revision;
            }
        }
        self.gpu_batches
            .resize_with(mesh_count, GpuBatch::default);
        let mut stats = BatchUploadStats::default();
        let device = self.device.clone();
        let queue = self.queue.clone();
        let layout = &self.instance_layout;
        for (id, batch) in scene.batches_mut().iter_mut().enumerate() {
            self.gpu_batches[id].sync(&device, &queue, layout, batch, &mut stats);
        }
        stats
    }

    fn write_camera(&self, camera: &Camera) {
        let mut uniform =
            CameraUniform::from_camera(camera, self.width, self.height, &self.lighting);
        uniform.params[2] = self.edge_width_px;
        self.queue
            .write_buffer(&self.camera_buffer, 0, bytemuck::bytes_of(&uniform));
    }

    /// Encodes one frame into `target_view` (cleared to `clear`).
    pub fn render(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        target_view: &wgpu::TextureView,
        scene: &mut BimScene,
        camera: &Camera,
        clear: wgpu::Color,
    ) -> BimFrameStats {
        let upload = self.sync_scene(scene);
        self.write_camera(camera);
        let mut stats = BimFrameStats {
            upload_bytes: upload.upload_bytes,
            upload_ranges: upload.upload_ranges,
            ..Default::default()
        };
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("BIM main pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.camera_bind_group, &[]);
            for (id, batch) in self.gpu_batches.iter().enumerate() {
                if batch.count == 0 {
                    continue;
                }
                let Some(mesh) = self.gpu_meshes.get(id).and_then(|m| m.as_ref()) else {
                    continue;
                };
                let Some(bind_group) = batch.bind_group.as_ref() else {
                    continue;
                };
                pass.set_bind_group(1, bind_group.as_ref(), &[]);
                pass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
                pass.set_index_buffer(mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..mesh.index_count, 0, 0..batch.count);
                stats.draw_calls += 1;
                stats.instances_drawn += batch.count;
                stats.triangles += (mesh.index_count / 3) as u64 * batch.count as u64;
            }
            // Crisp constant-pixel-width edges over the lit meshes.
            pass.set_pipeline(&self.edge_pipeline);
            pass.set_bind_group(0, &self.camera_bind_group, &[]);
            for (id, batch) in self.gpu_batches.iter().enumerate() {
                if batch.count == 0 {
                    continue;
                }
                let Some(mesh) = self.gpu_meshes.get(id).and_then(|m| m.as_ref()) else {
                    continue;
                };
                let Some(edge_bg) = mesh.edge_bind_group.as_ref() else {
                    continue;
                };
                let Some(batch_bg) = batch.bind_group.as_ref() else {
                    continue;
                };
                pass.set_bind_group(1, batch_bg.as_ref(), &[]);
                pass.set_bind_group(2, edge_bg.as_ref(), &[]);
                pass.draw(0..mesh.edge_count * 6, 0..batch.count);
                stats.edge_draw_calls += 1;
            }
        }
        stats.gpu_bytes = self.gpu_bytes();
        stats
    }
}

fn build_edge_pipeline(
    device: &wgpu::Device,
    camera_layout: &wgpu::BindGroupLayout,
    instance_layout: &wgpu::BindGroupLayout,
    edge_layout: &wgpu::BindGroupLayout,
    format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("BIM edge shader"),
        source: wgpu::ShaderSource::Wgsl(include_str!("shaders/bim_edges.wgsl").into()),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("BIM edge pipeline layout"),
        bind_group_layouts: &[camera_layout, instance_layout, edge_layout],
        push_constant_ranges: &[],
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("BIM edge pipeline"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            buffers: &[],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: false,
            depth_compare: wgpu::CompareFunction::LessEqual,
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
        cache: None,
    })
}

fn create_depth(
    device: &wgpu::Device,
    width: u32,
    height: u32,
) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("BIM depth"),
        size: wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth32Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    (texture, view)
}

fn build_pipeline(
    device: &wgpu::Device,
    camera_layout: &wgpu::BindGroupLayout,
    instance_layout: &wgpu::BindGroupLayout,
    format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("BIM mesh shader"),
        source: wgpu::ShaderSource::Wgsl(include_str!("shaders/bim_mesh.wgsl").into()),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("BIM mesh pipeline layout"),
        bind_group_layouts: &[camera_layout, instance_layout],
        push_constant_ranges: &[],
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("BIM mesh pipeline"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            buffers: &[crate::geometry::BimVertex::layout()],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: Some(wgpu::Face::Back),
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: true,
            depth_compare: wgpu::CompareFunction::Less,
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
        cache: None,
    })
}
