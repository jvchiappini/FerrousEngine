//! Realistic look: textured surfaces, cut faces, a floor and a sun plus sky
//! light whose average over many frames gives soft shadows and occlusion.
//!
//! Frame 0 is steady (no noise) and is what moves with the camera. With the
//! camera still, later frames are averaged and fade in over it.

mod gpu;
mod light;
mod pipelines;

use glam::{Mat4, Vec3};

use super::*;
use gpu::{StudioGpu, HDR};
use light::{halton, Subject};

/// Frames after which the average fully replaces the moving frame.
const FADE: u32 = 12;

/// Light, floor and cut-face colours (linear RGB). Lengths in metres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StudioLook {
    pub to_sun: [f32; 3],
    pub sun_color: [f32; 3],
    pub zenith: [f32; 3],
    pub horizon: [f32; 3],
    pub ground: [f32; 3],
    pub floor_color: [f32; 3],
    pub section_color: [f32; 3],
    pub section_stone_color: [f32; 3],
    /// Largest stone seen in a cut face; 0 leaves it plain.
    pub section_stone_m: f32,
    pub exposure: f32,
    /// Frames averaged before the image is final.
    pub samples: u32,
}

impl Default for StudioLook {
    fn default() -> Self {
        Self {
            to_sun: [-0.42, 0.72, 0.68],
            sun_color: [5.2, 4.7, 4.0],
            zenith: [0.62, 0.65, 0.69],
            horizon: [1.18, 1.14, 1.07],
            ground: [0.42, 0.39, 0.35],
            floor_color: [0.10, 0.097, 0.093],
            section_color: [0.50, 0.48, 0.45],
            section_stone_color: [0.36, 0.33, 0.30],
            section_stone_m: 0.03,
            exposure: 0.55,
            samples: 192,
        }
    }
}

pub(super) struct Studio {
    look: StudioLook,
    gpu: StudioGpu,
    subject: Subject,
    /// Next frame to draw; `look.samples + 1` when the image is final.
    next: u32,
}

/// How far the floor reaches from the centre, in subject radii.
const FLOOR_REACH: f32 = 3.2;

impl BimRenderer {
    /// Bounds the camera must keep in depth: the scene plus its floor.
    pub fn studio_bounds(&self, bounds: (Vec3, Vec3)) -> (Vec3, Vec3) {
        if self.studio.is_none() {
            return bounds;
        }
        let half = (bounds.1 - bounds.0).length() * 0.5 * FLOOR_REACH * 1.05;
        let center = (bounds.0 + bounds.1) * 0.5;
        let reach = Vec3::new(half, 0.0, half);
        (
            bounds.0.min(center - reach).with_y(bounds.0.y),
            bounds.1.max(center + reach).with_y(bounds.1.y),
        )
    }

    /// Turns the realistic look on or off. Fails when the device cannot
    /// average half-float frames; the technical look keeps working.
    pub fn set_studio(
        &mut self,
        look: Option<StudioLook>,
        adapter: &wgpu::Adapter,
    ) -> Result<(), &'static str> {
        let Some(look) = look else {
            self.studio = None;
            self.mark_dirty();
            return Ok(());
        };
        let features = adapter.get_texture_format_features(HDR);
        if !features
            .allowed_usages
            .contains(wgpu::TextureUsages::RENDER_ATTACHMENT)
            || !features
                .flags
                .contains(wgpu::TextureFormatFeatureFlags::BLENDABLE)
        {
            return Err("half-float render targets are not available");
        }
        let gpu = StudioGpu::new(
            &self.device,
            &self.camera_layout,
            &self.plane_buffer,
            self.format,
            (self.width, self.height),
        );
        self.studio = Some(Studio {
            look,
            gpu,
            subject: Subject {
                center: Vec3::ZERO,
                radius: 1.0,
                floor: None,
            },
            next: 0,
        });
        self.mark_dirty();
        Ok(())
    }

    pub fn studio_enabled(&self) -> bool {
        self.studio.is_some()
    }

    pub(super) fn resize_studio(&mut self) {
        if let Some(studio) = &mut self.studio {
            studio.gpu.resize(&self.device, (self.width, self.height));
        }
    }

    /// Whether the realistic image still improves with more frames.
    pub fn studio_pending(&self) -> bool {
        self.studio
            .as_ref()
            .is_some_and(|s| s.next <= s.look.samples)
    }

    /// Draws one realistic frame and shows the image so far. Submit it before
    /// asking for the next one. Returns `false`, drawing nothing, when the
    /// image is already final.
    pub fn render_studio(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        scene: &mut BimScene,
        camera: &Camera,
        clear: wgpu::Color,
    ) -> bool {
        let Some(mut studio) = self.studio.take() else {
            return false;
        };
        self.update_dirty_from_inputs(scene, camera, clear);
        if self.needs_redraw() {
            self.sync_scene(scene);
            studio.subject = subject_of(scene);
            studio.next = 0;
        }
        let draws = studio.next <= studio.look.samples;
        if draws {
            self.encode_studio(encoder, target, scene, camera, clear, &studio);
            studio.next += 1;
            self.shadow_dirty = false;
            self.color_dirty = false;
        }
        self.studio = Some(studio);
        draws
    }

    fn encode_studio(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        scene: &BimScene,
        camera: &Camera,
        clear: wgpu::Color,
        studio: &Studio,
    ) {
        let (gpu, sample) = (&studio.gpu, studio.next);
        let page = [clear.r as f32, clear.g as f32, clear.b as f32, 1.0];
        let uniform = light::uniform(&studio.look, &studio.subject, sample, luminance(page));
        self.queue
            .write_buffer(&gpu.uniform, 0, bytemuck::bytes_of(&uniform));
        for (shadow, view_proj) in [
            (&gpu.sun, uniform.sun_view_proj),
            (&gpu.sky, uniform.sky_view_proj),
        ] {
            self.encode_studio_shadow(encoder, &gpu.shadow, shadow, view_proj);
        }
        self.write_camera(camera);
        if sample > 0 {
            self.jitter_camera(camera, sample);
        }
        self.encode_studio_scene(encoder, scene, camera, studio);
        if sample == 0 {
            self.encode_id_with(
                encoder,
                &gpu.targets.depth,
                true,
                &mut BimFrameStats::default(),
            );
        } else {
            let group = gpu.add_group(&self.device);
            let mut pass = screen_pass(encoder, &gpu.targets.average, sample == 1);
            pass.set_pipeline(&gpu.add);
            pass.set_bind_group(0, &group, &[]);
            pass.set_blend_constant(
                wgpu::Color {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 1.0,
                }
                .scaled(1.0 / f64::from(sample)),
            );
            pass.draw(0..3, 0..1);
        }
        let share = (sample as f32 / FADE as f32).min(1.0);
        let post = [page, [share * share, studio.look.exposure, 0.0, 0.0]];
        self.queue
            .write_buffer(&gpu.post, 0, bytemuck::cast_slice(&post));
        let mut pass = screen_pass(encoder, target, true);
        pass.set_pipeline(&gpu.show);
        pass.set_bind_group(0, &gpu.targets.post_group, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Moves the picture by a fraction of a pixel: the average gets smooth
    /// edges. Written after `write_camera`, before the frame is submitted.
    fn jitter_camera(&self, camera: &Camera, sample: u32) {
        let shift = |base, size: u32| (halton(sample, base) * 2.0 - 1.0) / size as f32;
        let moved =
            Mat4::from_translation(Vec3::new(shift(2, self.width), shift(3, self.height), 0.0));
        let view_proj = moved * crate::uniforms::view_projection(camera);
        let both = [
            view_proj.to_cols_array_2d(),
            view_proj.inverse().to_cols_array_2d(),
        ];
        self.queue
            .write_buffer(&self.camera_buffer, 0, bytemuck::cast_slice(&both));
    }

    fn draw_batches(&self, pass: &mut wgpu::RenderPass<'_>) {
        for (id, batch) in self.gpu_batches.iter().enumerate() {
            if let Some((mesh, instances)) = self.drawable(id, batch) {
                pass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
                pass.set_vertex_buffer(1, instances.slice(..));
                pass.set_index_buffer(mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..mesh.index_count, 0, 0..batch.count);
            }
        }
    }

    fn encode_studio_shadow(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        pipeline: &wgpu::RenderPipeline,
        shadow: &gpu::ShadowView,
        view_proj: [[f32; 4]; 4],
    ) {
        let mut cam = BimCameraUniform::from_camera(&Camera::new(), 1, 1, &self.lighting);
        cam.view_proj = view_proj;
        cam.params[3] = self.clip_planes.len() as f32;
        for (index, plane) in self.clip_planes.iter().enumerate() {
            cam.clip_planes[index] = plane.uniform();
        }
        self.queue
            .write_buffer(&shadow.camera, 0, bytemuck::bytes_of(&cam));
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("BIM studio shadow pass"),
            color_attachments: &[],
            depth_stencil_attachment: Some(depth_attachment(&shadow.view, true)),
            occlusion_query_set: None,
            timestamp_writes: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &shadow.camera_group, &[]);
        self.draw_batches(&mut pass);
    }

    fn encode_studio_scene(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        scene: &BimScene,
        camera: &Camera,
        studio: &Studio,
    ) {
        let gpu = &studio.gpu;
        let mut pass = scene_pass(encoder, gpu, true);
        pass.set_bind_group(0, &self.camera_bind_group, &[]);
        pass.set_bind_group(1, &gpu.group, &[]);
        if studio.subject.floor.is_some() {
            pass.set_pipeline(&gpu.floor);
            pass.draw(0..4, 0..1);
        }
        pass.set_pipeline(&gpu.mesh);
        self.draw_batches(&mut pass);
        drop(pass);
        for index in 0..self.clip_planes.len() as u32 {
            let mut pass = scene_pass(encoder, gpu, false);
            pass.set_bind_group(0, &self.camera_bind_group, &[]);
            pass.set_bind_group(1, &gpu.group, &[]);
            pass.set_pipeline(&gpu.cap_stencil);
            self.draw_batches(&mut pass);
            pass.set_pipeline(&gpu.cap);
            pass.set_bind_group(2, &gpu.plane_group, &[index * CAP_PLANE_STRIDE as u32]);
            pass.draw(0..3, 0..1);
        }
        let items = self.transparent_instances(scene, camera);
        if items.is_empty() {
            return;
        }
        let mut pass = scene_pass(encoder, gpu, false);
        pass.set_bind_group(0, &self.camera_bind_group, &[]);
        pass.set_bind_group(1, &gpu.group, &[]);
        pass.set_pipeline(&gpu.blend);
        self.draw_transparent(&mut pass, &items, &mut BimFrameStats::default());
    }
}

fn luminance(c: [f32; 4]) -> f32 {
    c[0] * 0.2126 + c[1] * 0.7152 + c[2] * 0.0722
}

trait Scaled {
    fn scaled(self, by: f64) -> Self;
}

impl Scaled for wgpu::Color {
    fn scaled(self, by: f64) -> Self {
        Self {
            r: self.r * by,
            g: self.g * by,
            b: self.b * by,
            a: self.a * by,
        }
    }
}

/// Colour (premultiplied, cleared to nothing) and depth/stencil; the stencil
/// starts at zero in every pass.
fn scene_pass<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    gpu: &StudioGpu,
    clear: bool,
) -> wgpu::RenderPass<'a> {
    let load = if clear {
        wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
    } else {
        wgpu::LoadOp::Load
    };
    let mut depth = depth_attachment(&gpu.targets.depth, clear);
    depth.stencil_ops = Some(wgpu::Operations {
        load: wgpu::LoadOp::Clear(0),
        store: wgpu::StoreOp::Store,
    });
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("BIM studio scene pass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &gpu.targets.frame,
            resolve_target: None,
            ops: wgpu::Operations {
                load,
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: Some(depth),
        occlusion_query_set: None,
        timestamp_writes: None,
    })
}

fn screen_pass<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    clear: bool,
) -> wgpu::RenderPass<'a> {
    let load = if clear {
        wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
    } else {
        wgpu::LoadOp::Load
    };
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("BIM studio screen pass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            resolve_target: None,
            ops: wgpu::Operations {
                load,
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        occlusion_query_set: None,
        timestamp_writes: None,
    })
}

/// Sphere to light and height of the floor. No floor under something
/// transparent that reaches below the solids: it would hide it.
fn subject_of(scene: &BimScene) -> Subject {
    let solids = scene.visible_bounds(false);
    let clear = scene.visible_bounds(true);
    let (min, max) = solids.or(clear).unwrap_or((-Vec3::ONE, Vec3::ONE));
    let radius = ((max - min) * 0.5).length().max(0.05) * 1.02;
    let buried = clear.is_some_and(|(low, _)| low.y < min.y - radius * 0.02);
    Subject {
        center: (min + max) * 0.5,
        radius,
        floor: (!buried).then_some(min.y),
    }
}
