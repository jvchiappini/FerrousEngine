//! Parses the small JavaScript inputs that are not scene descriptions:
//! clip planes and standard view names.

use ferrous_bim::camera::StandardView;
use ferrous_bim::clip::{ClipPlane, MAX_CLIP_PLANES};
use glam::Vec3;
use serde::Deserialize;
use wasm_bindgen::JsValue;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ClipDesc {
    normal: [f32; 3],
    point: [f32; 3],
}

/// Parses `null`/`undefined` (clear) or an array of `{normal, point}` planes.
pub fn parse_clip(value: &JsValue) -> Result<Vec<ClipPlane>, String> {
    if value.is_undefined() || value.is_null() {
        return Ok(Vec::new());
    }
    let text = js_sys::JSON::stringify(value)
        .ok()
        .and_then(|v| v.as_string())
        .ok_or_else(|| "INVALID_CLIP: clip must be an array or null".to_string())?;
    let planes: Vec<ClipDesc> =
        serde_json::from_str(&text).map_err(|e| format!("INVALID_CLIP: {e}"))?;
    if planes.len() > MAX_CLIP_PLANES {
        return Err(format!(
            "INVALID_CLIP: at most {MAX_CLIP_PLANES} planes are supported"
        ));
    }
    let mut out = Vec::with_capacity(planes.len());
    for plane in planes {
        let normal = Vec3::from_array(plane.normal);
        let point = Vec3::from_array(plane.point);
        if !normal.is_finite() || !point.is_finite() || normal.length_squared() < 1e-12 {
            return Err(
                "INVALID_CLIP: plane normal and point must be finite, normal non-zero".into(),
            );
        }
        out.push(ClipPlane::new(normal, point));
    }
    Ok(out)
}

/// Parses a standard view name used by `standardView`.
pub fn parse_view(name: &str) -> Result<StandardView, String> {
    match name {
        "front" => Ok(StandardView::Front),
        "back" => Ok(StandardView::Back),
        "left" => Ok(StandardView::Left),
        "right" => Ok(StandardView::Right),
        "top" => Ok(StandardView::Top),
        "bottom" => Ok(StandardView::Bottom),
        "iso" | "isometric" => Ok(StandardView::Iso),
        other => Err(format!("INVALID_VIEW: unknown view {other}")),
    }
}
