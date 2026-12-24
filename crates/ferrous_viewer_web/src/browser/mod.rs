//! Browser entry point: the `Viewer` class and `create(canvas, options)`.
//!
//! The engine draws building shapes without knowing any semantic element;
//! visible texts are left entirely to the page. Error messages always start
//! with a stable code (`NO_GRAPHICS_BACKEND`, `INVALID_DESCRIPTION`, ...) so
//! the page can translate and explain them.

mod inner;
mod input;
mod options;

use wasm_bindgen::prelude::*;
use web_sys::HtmlCanvasElement;

fn js_err(message: String) -> JsError {
    JsError::new(&message)
}

/// Opens a canvas and returns a viewer. Throws with code
/// `NO_GRAPHICS_BACKEND` when neither WebGPU nor WebGL2 can provide an adapter.
#[wasm_bindgen(js_name = create)]
pub async fn create(canvas: HtmlCanvasElement, options: JsValue) -> Result<Viewer, JsError> {
    console_error_panic_hook::set_once();
    let inner = inner::create_inner(canvas, options).await.map_err(js_err)?;
    Ok(Viewer { inner: Some(inner) })
}

#[wasm_bindgen]
pub struct Viewer {
    inner: Option<inner::Inner>,
}

impl Viewer {
    fn inner_mut(&mut self) -> Result<&mut inner::Inner, JsError> {
        self.inner
            .as_mut()
            .ok_or_else(|| js_err("DISPOSED: viewer was disposed".into()))
    }
}

#[wasm_bindgen]
impl Viewer {
    /// Replaces the scene from a JSON description.
    pub fn load(&mut self, json: &str) -> Result<(), JsError> {
        self.inner_mut()?.load(json).map_err(js_err)
    }

    #[wasm_bindgen(js_name = setLayerVisible)]
    pub fn set_layer_visible(&mut self, layer: &str, visible: bool) -> Result<(), JsError> {
        self.inner_mut()?
            .set_layer_visible(layer, visible)
            .map_err(js_err)
    }

    #[wasm_bindgen(js_name = setLayerOpacity)]
    pub fn set_layer_opacity(&mut self, layer: &str, opacity: f32) -> Result<(), JsError> {
        self.inner_mut()?
            .set_layer_opacity(layer, opacity)
            .map_err(js_err)
    }

    /// Orbits the work camera; deltas are in canvas pixels.
    pub fn orbit(&mut self, dx: f32, dy: f32) {
        if let Ok(inner) = self.inner_mut() {
            inner.orbit(dx, dy);
        }
    }

    /// Pans the work camera; deltas are in canvas pixels.
    pub fn pan(&mut self, dx: f32, dy: f32) {
        if let Ok(inner) = self.inner_mut() {
            inner.pan(dx, dy);
        }
    }

    /// Zooms by a multiplier (`< 1` zooms in) at cursor canvas pixels.
    pub fn zoom(&mut self, factor: f32, x: Option<f32>, y: Option<f32>) -> Result<(), JsError> {
        self.inner_mut()?.zoom(factor, x, y).map_err(js_err)
    }

    /// Frames the loaded scene.
    pub fn frame(&mut self) {
        if let Ok(inner) = self.inner_mut() {
            inner.frame();
        }
    }

    /// Sets a standard view: front, back, left, right, top, bottom or iso.
    #[wasm_bindgen(js_name = standardView)]
    pub fn standard_view(&mut self, view: &str) -> Result<(), JsError> {
        self.inner_mut()?.standard_view(view).map_err(js_err)
    }

    /// Replaces active clip planes (`null` clears them).
    #[wasm_bindgen(js_name = setClip)]
    pub fn set_clip(&mut self, clip: JsValue) -> Result<(), JsError> {
        self.inner_mut()?.set_clip(&clip).map_err(js_err)
    }

    /// Lets a layer stick out of the clip planes (`false`) or be cut (`true`).
    #[wasm_bindgen(js_name = setLayerClipped)]
    pub fn set_layer_clipped(&mut self, layer: &str, clipped: bool) -> Result<(), JsError> {
        self.inner_mut()?
            .set_layer_clipped(layer, clipped)
            .map_err(js_err)
    }

    /// Switches between the plain look and the realistic one.
    #[wasm_bindgen(js_name = setRealistic)]
    pub fn set_realistic(&mut self, on: bool) -> Result<(), JsError> {
        self.inner_mut()?.set_realistic(on).map_err(js_err)
    }

    /// Highlights one element id (or `null` to clear the selection).
    #[wasm_bindgen(js_name = setSelected)]
    pub fn set_selected(&mut self, id: Option<f64>) -> Result<(), JsError> {
        self.inner_mut()?.set_selected(id).map_err(js_err)
    }

    /// Picks the element at canvas pixel `(x, y)`; `null` is the background.
    pub async fn pick(&mut self, x: f64, y: f64) -> Result<JsValue, JsError> {
        let pick = self.inner_mut()?.pick(x, y).await.map_err(js_err)?;
        Ok(match pick {
            Some(id) => JsValue::from_f64(id),
            None => JsValue::NULL,
        })
    }

    /// Turns smooth edges (4x MSAA) and/or shadows on or off.
    #[wasm_bindgen(js_name = setQuality)]
    pub fn set_quality(&mut self, quality: JsValue) -> Result<(), JsError> {
        self.inner_mut()?.set_quality(&quality).map_err(js_err)
    }

    /// Resizes the canvas backing store (pixels).
    pub fn resize(&mut self, width: u32, height: u32) -> Result<(), JsError> {
        self.inner_mut()?.resize(width, height).map_err(js_err)
    }

    /// Draws one frame if something changed or the realistic image still
    /// improves; returns whether it drew, so call again while it is `true`.
    pub fn render(&mut self) -> Result<bool, JsError> {
        self.inner_mut()?.render().map_err(js_err)
    }

    /// Releases the GPU device, surface, buffers and scene.
    pub fn dispose(&mut self) {
        self.inner = None;
    }

    #[wasm_bindgen(getter)]
    pub fn backend(&self) -> String {
        self.inner
            .as_ref()
            .map(|inner| inner.backend().to_string())
            .unwrap_or_default()
    }

    /// Last device-lost notice reported by wgpu, or `undefined` while healthy.
    #[wasm_bindgen(getter = deviceLost)]
    pub fn device_lost(&self) -> Option<String> {
        self.inner.as_ref().and_then(|inner| inner.lost_message())
    }
}
