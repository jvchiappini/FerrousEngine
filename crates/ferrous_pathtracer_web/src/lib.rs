//! Path-traced picture on a canvas, computed by the visitor's own GPU.
//!
//! The page calls `frame(now)` from `requestAnimationFrame` until it returns
//! `false`; after that nothing runs until the view changes.

mod description;
mod pace;
mod snapshot;
#[cfg(feature = "demo")]
#[path = "../../ferrous_pathtracer/examples/still/scenes.rs"]
mod scenes;

use ferrous_pathtracer::{Layers, PathScene, PathTracer, View};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub struct PathTracerCanvas {
    device: wgpu::Device,
    queue: wgpu::Queue,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    tracer: PathTracer,
    scene: PathScene,
    layers: Layers,
    view: View,
    pace: pace::Pace,
    shown: u32,
    adapter: String,
}

/// The floor has its own layer: hiding a part never hides the ground.
#[cfg(feature = "demo")]
const FLOOR: u8 = 31;

fn error(e: impl std::fmt::Display) -> JsError {
    JsError::new(&e.to_string())
}

#[cfg(target_arch = "wasm32")]
async fn open(canvas: web_sys::HtmlCanvasElement, scene: PathScene, view: View) -> Result<PathTracerCanvas, JsError> {
    console_error_panic_hook::set_once();
    let size = (canvas.width().max(1), canvas.height().max(1));
    let descriptor = wgpu::InstanceDescriptor { backends: wgpu::Backends::BROWSER_WEBGPU | wgpu::Backends::GL, ..Default::default() };
    let instance = wgpu::util::new_instance_with_webgpu_detection(descriptor).await;
    let surface = instance.create_surface(wgpu::SurfaceTarget::Canvas(canvas)).map_err(error)?;
    let options = wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, compatible_surface: Some(&surface), force_fallback_adapter: false };
    let adapter = instance.request_adapter(&options).await.ok_or_else(|| error("no_gpu"))?;
    let info = adapter.get_info();
    let limits = if info.backend == wgpu::Backend::Gl { wgpu::Limits::downlevel_webgl2_defaults() } else { wgpu::Limits::default() };
    let descriptor = wgpu::DeviceDescriptor { label: None, required_features: wgpu::Features::empty(), required_limits: limits.using_resolution(adapter.limits()), memory_hints: wgpu::MemoryHints::MemoryUsage };
    let (device, queue) = adapter.request_device(&descriptor, None).await.map_err(error)?;
    let config = surface.get_default_config(&adapter, size.0, size.1).ok_or_else(|| error("no_surface"))?;
    surface.configure(&device, &config);
    let tracer = PathTracer::new(&device, &queue, &scene, view, size, config.format);
    let adapter = format!("{:?} · {}", info.backend, info.name);
    Ok(PathTracerCanvas { device, queue, surface, config, tracer, scene, layers: Layers::ALL, view, pace: Default::default(), shown: 0, adapter })
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
impl PathTracerCanvas {
    /// Opens the canvas with the shapes in `scene_json`.
    pub async fn create(canvas: web_sys::HtmlCanvasElement, scene_json: String, eye: Vec<f32>, target: Vec<f32>, fov_x: f32) -> Result<PathTracerCanvas, JsError> {
        let scene = description::scene(&scene_json).map_err(error)?;
        open(canvas, scene, description::view(&eye, &target, fov_x).map_err(error)?).await
    }

    #[cfg(feature = "demo")]
    pub async fn demo(canvas: web_sys::HtmlCanvasElement, slab: bool, eye: Vec<f32>, target: Vec<f32>, fov_x: f32) -> Result<PathTracerCanvas, JsError> {
        let mut scene = if slab { scenes::slab() } else { scenes::formwork() };
        scene.on_layer(FLOOR).floor(if slab { 0.0 } else { -0.0262 });
        open(canvas, scene, description::view(&eye, &target, fov_x).map_err(error)?).await
    }
}

#[wasm_bindgen]
impl PathTracerCanvas {
    /// Works for a slice of a frame. `false` once the picture is finished.
    pub fn frame(&mut self, now_ms: f64) -> Result<bool, JsError> {
        if self.tracer.progress().finished && self.shown == self.tracer.quality.samples {
            return Ok(false);
        }
        let tiles = self.pace.next(now_ms);
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let progress = self.tracer.advance(&self.device, &mut encoder, tiles);
        // Cleaning costs as much as some tiles: only when there is news worth showing.
        let news = progress.samples > 0 && (progress.finished || progress.samples >= self.shown + 1 + self.shown / 8);
        if !news {
            self.queue.submit([encoder.finish()]);
            return Ok(true);
        }
        let target = self.surface.get_current_texture().map_err(error)?;
        self.tracer.resolve(&self.device, &mut encoder, &target.texture.create_view(&Default::default()));
        self.queue.submit([encoder.finish()]);
        target.present();
        self.shown = progress.samples;
        Ok(!progress.finished)
    }

    /// RGBA bytes of the current picture, `width * height * 4`.
    pub async fn pixels(&self) -> Result<Vec<u8>, JsError> {
        snapshot::read(&self.device, &self.queue, &self.tracer, self.config.format, (self.config.width, self.config.height)).await.map_err(error)
    }

    #[wasm_bindgen(js_name = setView)]
    pub fn set_view(&mut self, eye: &[f32], target: &[f32], fov_x: f32) -> Result<(), JsError> {
        self.view = description::view(eye, target, fov_x).map_err(error)?;
        self.tracer.set_view(self.view);
        self.shown = 0;
        Ok(())
    }

    /// Shows or hides one layer of the piece.
    #[wasm_bindgen(js_name = setLayer)]
    pub fn set_layer(&mut self, layer: u8, visible: bool) {
        let layers = self.layers.with(layer, visible);
        if layers != self.layers {
            self.layers = layers;
            self.tracer.set_scene(&self.device, &self.queue, &self.scene, layers);
            self.shown = 0;
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        (self.config.width, self.config.height) = (width.max(1), height.max(1));
        self.surface.configure(&self.device, &self.config);
        self.tracer.resize(&self.device, (self.config.width, self.config.height));
        self.shown = 0;
    }

    #[wasm_bindgen(js_name = setQuality)]
    pub fn set_quality(&mut self, samples: u32, bounces: u32) {
        self.tracer.quality.samples = samples.max(1);
        self.tracer.quality.bounces = bounces.clamp(1, 12);
        self.tracer.restart();
        self.shown = 0;
    }

    /// 0..1 position of a point of the piece, to place labels over the picture.
    pub fn project(&self, x: f32, y: f32, z: f32) -> Option<Vec<f32>> {
        let aspect = self.config.height as f32 / self.config.width as f32;
        self.view.project(glam::vec3(x, y, z), aspect).map(|p| vec![p.x, p.y])
    }

    #[wasm_bindgen(getter)]
    pub fn samples(&self) -> u32 {
        self.tracer.progress().samples
    }

    #[wasm_bindgen(getter)]
    pub fn adapter(&self) -> String {
        self.adapter.clone()
    }
}
