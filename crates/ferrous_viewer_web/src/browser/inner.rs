//! Browser renderer state: surface, device, BIM renderer/scene and camera.
//!
//! All mutations only mark the viewer dirty; the page calls `render()` (for
//! example from `requestAnimationFrame`) and only then is one frame encoded.
//! With no changes `render()` returns `false` and does no GPU work.

use std::collections::HashMap;
use std::sync::Arc;

use ferrous_bim::camera::BimCamera;
use ferrous_bim::transform::LocalOrigin;
use ferrous_bim::{BimRenderer, BimScene, StudioLook};
use glam::{Vec2, Vec3};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::HtmlCanvasElement;

use crate::browser::{input, options};
use crate::build_scene::{apply_layer_opacity, build, ElementInfo, LayerInfo};
use crate::description;

const ORBIT_RAD_PER_PX: f32 = 0.006;
const PICK_TRIES: u32 = 5000;

pub struct Inner {
    adapter: wgpu::Adapter,
    device: Arc<wgpu::Device>,
    queue: Arc<wgpu::Queue>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    renderer: BimRenderer,
    scene: BimScene,
    camera: BimCamera,
    layers: Vec<LayerInfo>,
    elements: HashMap<u64, ElementInfo>,
    clear_color: wgpu::Color,
    dirty: bool,
    lost_state: JsValue,
    backend: String,
    look: StudioLook,
}

pub async fn create_inner(canvas: HtmlCanvasElement, options_js: JsValue) -> Result<Inner, String> {
    let options = options::parse(&options_js)?;
    let width = canvas.width().max(1);
    let height = canvas.height().max(1);
    let instance = wgpu::util::new_instance_with_webgpu_detection(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::BROWSER_WEBGPU | wgpu::Backends::GL,
        ..Default::default()
    })
    .await;
    let surface = instance
        .create_surface(wgpu::SurfaceTarget::Canvas(canvas))
        .map_err(|e| format!("NO_GRAPHICS_BACKEND: could not create canvas surface: {e}"))?;
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
        })
        .await
        .ok_or_else(|| "NO_GRAPHICS_BACKEND: neither WebGPU nor WebGL2 is available".to_string())?;
    let info = adapter.get_info();
    let limits = if info.backend == wgpu::Backend::Gl {
        wgpu::Limits::downlevel_webgl2_defaults()
    } else {
        wgpu::Limits::default()
    }
    .using_resolution(adapter.limits());
    let descriptor = wgpu::DeviceDescriptor {
        label: Some("ferrous viewer web device"),
        required_features: wgpu::Features::empty(),
        required_limits: limits,
        memory_hints: wgpu::MemoryHints::MemoryUsage,
    };
    let (device, queue) = adapter
        .request_device(&descriptor, None)
        .await
        .map_err(|e| format!("DEVICE_UNAVAILABLE: {e}"))?;
    let device = Arc::new(device);
    let queue = Arc::new(queue);
    let config = surface
        .get_default_config(&adapter, width, height)
        .ok_or_else(|| "SURFACE_UNAVAILABLE: no default configuration".to_string())?;
    surface.configure(&device, &config);
    let samples = if options.antialias { 4 } else { 1 };
    let mut renderer = BimRenderer::new_with_msaa(
        device.clone(),
        queue.clone(),
        config.format,
        width,
        height,
        samples,
    );
    renderer.set_shadows_enabled(options.shadows);
    let lost_state: JsValue = js_sys::Array::new().into();
    register_device_lost(&device, &lost_state, &options.on_device_lost);
    let camera = BimCamera::new(width as f32 / height as f32);
    let backend = match info.backend {
        wgpu::Backend::BrowserWebGpu => "webgpu",
        wgpu::Backend::Gl => "webgl2",
        _ => "other",
    }
    .to_string();
    Ok(Inner {
        adapter,
        device,
        queue,
        surface,
        config,
        renderer,
        scene: BimScene::new(LocalOrigin::default()),
        camera,
        layers: Vec::new(),
        elements: HashMap::new(),
        clear_color: options.clear_color,
        dirty: false,
        lost_state,
        backend,
        look: StudioLook::default(),
    })
}

fn register_device_lost(device: &wgpu::Device, lost: &JsValue, callback: &JsValue) {
    let lost_js = lost.clone();
    let callback_js = callback.clone();
    device.set_device_lost_callback(move |reason, message| {
        let info = format!("{reason:?}: {message}");
        let array: js_sys::Array = lost_js.clone().unchecked_into();
        array.set(0, JsValue::from_str(&info));
        if callback_js.is_function() {
            let function: js_sys::Function = callback_js.clone().unchecked_into();
            let _ = function.call1(&JsValue::UNDEFINED, &JsValue::from_str(&info));
        }
    });
}

impl Inner {
    pub fn backend(&self) -> &str {
        &self.backend
    }

    pub fn lost_message(&self) -> Option<String> {
        let array: js_sys::Array = self.lost_state.clone().unchecked_into();
        array.get(0).as_string()
    }

    fn touch(&mut self) {
        self.dirty = true;
    }

    pub fn load(&mut self, json: &str) -> Result<(), String> {
        let description = description::parse(json)?;
        let built = build(&description)?;
        self.scene = built.scene;
        self.layers = built.layers;
        self.elements = built.elements;
        if let Some(section) = description.section {
            self.look.section_color = section.color;
            self.look.section_stone_color = section.stone_color;
            self.look.section_stone_m = section.stone_m;
        }
        if self.renderer.studio_enabled() {
            self.set_realistic(true)?;
        }
        self.renderer.clear_clip_planes();
        self.renderer.set_selected(None);
        self.renderer.set_hovered(None);
        self.renderer.mark_dirty();
        self.touch();
        Ok(())
    }

    fn layer_index(&self, name: &str) -> Result<usize, String> {
        self.layers
            .iter()
            .position(|layer| layer.name == name)
            .ok_or_else(|| format!("UNKNOWN_LAYER: {name}"))
    }

    pub fn set_layer_visible(&mut self, name: &str, visible: bool) -> Result<(), String> {
        let index = self.layer_index(name)?;
        for id in &self.layers[index].elements {
            self.scene.set_element_visible(*id, visible);
        }
        self.touch();
        Ok(())
    }

    pub fn set_layer_opacity(&mut self, name: &str, opacity: f32) -> Result<(), String> {
        if !opacity.is_finite() || !(0.0..=1.0).contains(&opacity) {
            return Err("INVALID_OPACITY: opacity must be in 0..=1".into());
        }
        let index = self.layer_index(name)?;
        self.layers[index].opacity = opacity;
        apply_layer_opacity(&mut self.scene, &self.layers, &self.elements, index);
        self.touch();
        Ok(())
    }

    /// Lets one layer stick out of the clip planes.
    pub fn set_layer_clipped(&mut self, name: &str, clipped: bool) -> Result<(), String> {
        let index = self.layer_index(name)?;
        for id in &self.layers[index].elements {
            self.scene.set_element_clipped(*id, clipped);
        }
        self.touch();
        Ok(())
    }

    pub fn set_realistic(&mut self, on: bool) -> Result<(), String> {
        self.touch();
        self.renderer
            .set_studio(on.then_some(self.look), &self.adapter)
            .map_err(|e| format!("LOOK_UNAVAILABLE: {e}"))
    }

    pub fn set_selected(&mut self, id: Option<f64>) -> Result<(), String> {
        match id {
            Some(value) => {
                let id = value as u64;
                if self.scene.element(id).is_none() {
                    return Err(format!("UNKNOWN_ELEMENT: {id}"));
                }
                self.renderer.set_selected(Some(id));
            }
            None => self.renderer.set_selected(None),
        }
        self.touch();
        Ok(())
    }

    pub fn orbit(&mut self, dx: f32, dy: f32) {
        if !dx.is_finite() || !dy.is_finite() {
            return;
        }
        self.camera
            .orbit(-dx * ORBIT_RAD_PER_PX, -dy * ORBIT_RAD_PER_PX);
        self.touch();
    }

    pub fn pan(&mut self, dx: f32, dy: f32) {
        if !dx.is_finite() || !dy.is_finite() {
            return;
        }
        let viewport = Vec2::new(self.config.width as f32, self.config.height as f32);
        self.camera.pan_pixels(dx, dy, viewport);
        self.touch();
    }

    pub fn zoom(&mut self, factor: f32, x: Option<f32>, y: Option<f32>) -> Result<(), String> {
        if !factor.is_finite() || factor <= 0.0 {
            return Err("INVALID_ZOOM: factor must be positive".into());
        }
        let viewport = Vec2::new(self.config.width as f32, self.config.height as f32);
        let cursor = Vec2::new(x.unwrap_or(viewport.x * 0.5), y.unwrap_or(viewport.y * 0.5));
        self.camera.zoom_at_pixel(cursor, viewport, factor);
        self.touch();
        Ok(())
    }

    /// Frames what is visible; a hidden layer takes no room.
    pub fn frame(&mut self) {
        let visible = [true, false].map(|see_through| self.scene.visible_bounds(see_through));
        let bounds = visible
            .into_iter()
            .flatten()
            .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
            .or_else(|| self.scene.local_bounds());
        if let Some((min, max)) = bounds {
            self.camera.frame_box(min, max);
        } else {
            self.camera.set_target(Vec3::ZERO);
            self.camera.set_distance(20.0);
        }
        self.touch();
    }

    pub fn standard_view(&mut self, name: &str) -> Result<(), String> {
        let view = input::parse_view(name)?;
        self.camera.set_standard_view(view);
        self.touch();
        Ok(())
    }

    pub fn set_clip(&mut self, planes_js: &JsValue) -> Result<(), String> {
        let planes = input::parse_clip(planes_js)?;
        self.renderer.set_clip_planes(&planes);
        self.touch();
        Ok(())
    }

    pub fn set_quality(&mut self, quality_js: &JsValue) -> Result<(), String> {
        let quality = options::parse_quality(quality_js)?;
        if let Some(antialias) = quality.antialias {
            self.renderer
                .set_msaa_samples(if antialias { 4 } else { 1 });
        }
        if let Some(shadows) = quality.shadows {
            self.renderer.set_shadows_enabled(shadows);
        }
        self.touch();
        Ok(())
    }

    pub fn resize(&mut self, width: u32, height: u32) -> Result<(), String> {
        let width = width.max(1);
        let height = height.max(1);
        if width == self.config.width && height == self.config.height {
            return Ok(());
        }
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.device, &self.config);
        self.renderer.resize(&self.device, width, height);
        self.camera.set_aspect(width as f32 / height as f32);
        self.touch();
        Ok(())
    }

    pub fn render(&mut self) -> Result<bool, String> {
        if let Some(message) = self.lost_message() {
            return Err(format!("DEVICE_LOST: {message}"));
        }
        let improving = self.renderer.studio_pending();
        if !self.dirty && !improving && !self.renderer.needs_redraw() {
            return Ok(false);
        }
        let frame = match self.surface.get_current_texture() {
            Ok(frame) => frame,
            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                self.surface.configure(&self.device, &self.config);
                self.surface
                    .get_current_texture()
                    .map_err(|e| format!("SURFACE_UNAVAILABLE: {e:?}"))?
            }
            Err(error) => return Err(format!("SURFACE_UNAVAILABLE: {error:?}")),
        };
        let view = frame.texture.create_view(&Default::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("ferrous viewer web frame"),
            });
        if let Some(bounds) = self.scene.local_bounds() {
            let (min, max) = self.renderer.studio_bounds(bounds);
            self.camera.fit_depth(min, max);
        }
        let core_camera = self.camera.to_core_camera();
        let (scene, clear) = (&mut self.scene, self.clear_color);
        let drew = if self.renderer.studio_enabled() {
            self.renderer
                .render_studio(&mut encoder, &view, scene, &core_camera, clear)
        } else {
            self.renderer
                .render_if_dirty(&mut encoder, &view, scene, &core_camera, clear)
                .is_some()
        };
        self.queue.submit(Some(encoder.finish()));
        if drew {
            frame.present();
        }
        self.dirty = false;
        Ok(drew)
    }

    pub async fn pick(&mut self, x: f64, y: f64) -> Result<Option<f64>, String> {
        if self.dirty {
            let _ = self.render()?;
        }
        if !x.is_finite() || !y.is_finite() {
            return Err("INVALID_PICK: coordinates must be finite".into());
        }
        let px = (x.floor() as i64).clamp(0, self.config.width as i64 - 1) as u32;
        let py = (y.floor() as i64).clamp(0, self.config.height as i64 - 1) as u32;
        self.renderer
            .request_pick(px, py)
            .map_err(|e| format!("PICK_FAILED: {e}"))?;
        for _ in 0..PICK_TRIES {
            if let Some(message) = self.lost_message() {
                return Err(format!("DEVICE_LOST: {message}"));
            }
            if let Some(result) = self.renderer.poll_pick(&self.scene) {
                let pick = result.map_err(|e| format!("PICK_FAILED: {e}"))?;
                return Ok(pick.map(|id| id as f64));
            }
            next_tick().await;
        }
        Err("PICK_TIMEOUT: id readback did not complete".into())
    }
}

async fn next_tick() {
    let promise = js_sys::Promise::new(&mut |resolve, _reject| {
        if let Some(window) = web_sys::window() {
            let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 0);
        }
    });
    let _ = JsFuture::from(promise).await;
}
