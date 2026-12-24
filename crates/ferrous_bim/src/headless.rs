//! Windowless harness for the BIM renderer (native only).
//!
//! Uses `ferrous_gpu::EngineContext` (lavapipe fallback when no hardware GPU
//! is present) and the existing `ferrous_renderer::headless::OffscreenTarget`
//! for colour readback, so measurement and capture share the engine's
//! established headless path.

use ferrous_core::scene::Camera;
use ferrous_gpu::EngineContext;
use ferrous_renderer::headless::{OffscreenTarget, ReadbackError};

use crate::renderer::{BimFrameStats, BimRenderer};
use crate::scene::BimScene;

/// Off-screen BIM rendering harness.
pub struct BimHarness {
    pub context: EngineContext,
    pub target: OffscreenTarget,
    pub renderer: BimRenderer,
    pub width: u32,
    pub height: u32,
    pub clear_color: wgpu::Color,
}

impl BimHarness {
    /// Creates a headless context, an sRGB target and the BIM renderer.
    pub fn new(width: u32, height: u32) -> anyhow::Result<Self> {
        let context = pollster::block_on(EngineContext::new())?;
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let target = OffscreenTarget::new(&context.device, width, height, format);
        let renderer = BimRenderer::new(
            context.device.clone(),
            context.queue.clone(),
            format,
            width,
            height,
        );
        Ok(Self {
            context,
            target,
            renderer,
            width,
            height,
            clear_color: wgpu::Color {
                r: 0.08,
                g: 0.10,
                b: 0.13,
                a: 1.0,
            },
        })
    }

    pub fn adapter_name(&self) -> String {
        self.context.adapter.get_info().name
    }

    pub fn set_clear_color(&mut self, color: wgpu::Color) {
        self.clear_color = color;
    }

    /// Encodes, submits and polls one frame; returns its counters.
    pub fn render(&mut self, scene: &mut BimScene, camera: &Camera) -> BimFrameStats {
        let mut encoder =
            self.context
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("BIM harness frame"),
                });
        let stats = self.renderer.render(
            &mut encoder,
            &self.target.view,
            scene,
            camera,
            self.clear_color,
        );
        self.context.queue.submit(Some(encoder.finish()));
        let _ = self.context.device.poll(wgpu::Maintain::Poll);
        stats
    }

    /// Encodes and submits only when something changed; returns `None`
    /// without submitting an empty command buffer when nothing changed.
    pub fn render_if_dirty(
        &mut self,
        scene: &mut BimScene,
        camera: &Camera,
    ) -> Option<BimFrameStats> {
        let mut encoder =
            self.context
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("BIM harness dirty frame"),
                });
        let stats = self.renderer.render_if_dirty(
            &mut encoder,
            &self.target.view,
            scene,
            camera,
            self.clear_color,
        )?;
        self.context.queue.submit(Some(encoder.finish()));
        let _ = self.context.device.poll(wgpu::Maintain::Poll);
        Some(stats)
    }

    /// Reads the rendered target into tightly packed RGBA8 rows.
    pub fn read_pixels_into(&self, out: &mut Vec<u8>) -> Result<(), ReadbackError> {
        self.target
            .read_rgba8_into(&self.context.device, &self.context.queue, out)
    }
}
