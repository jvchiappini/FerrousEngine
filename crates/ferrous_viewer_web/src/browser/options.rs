//! Parses the JavaScript options accepted by `create` and `setQuality`.
//!
//! Options are plain objects; unknown keys are rejected here for the same
//! reason the scene description rejects them: a typo must not fail silently.

use js_sys::{Object, Reflect};
use wasm_bindgen::{JsCast, JsValue};

/// Quality switches: smooth edges (4x MSAA) and directional shadows.
#[derive(Debug, Clone, Copy)]
pub struct Quality {
    pub antialias: Option<bool>,
    pub shadows: Option<bool>,
}

/// Parsed options passed to `create(canvas, options)`.
pub struct Options {
    pub clear_color: wgpu::Color,
    pub antialias: bool,
    pub shadows: bool,
    pub on_device_lost: JsValue,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            clear_color: wgpu::Color {
                r: 0.05,
                g: 0.06,
                b: 0.08,
                a: 1.0,
            },
            antialias: false,
            shadows: true,
            on_device_lost: JsValue::UNDEFINED,
        }
    }
}

fn missing(value: &JsValue) -> bool {
    value.is_undefined() || value.is_null()
}

fn as_object(value: &JsValue) -> Result<Object, String> {
    if !value.is_object() || value.is_null() || js_sys::Array::is_array(value) {
        return Err("INVALID_OPTIONS: expected an object".into());
    }
    Ok(value.clone().unchecked_into())
}

fn keys_of(object: &Object) -> Result<Vec<String>, String> {
    let keys = Object::keys(object);
    let mut out = Vec::with_capacity(keys.length() as usize);
    for index in 0..keys.length() {
        let key = keys
            .get(index)
            .as_string()
            .ok_or_else(|| "INVALID_OPTIONS: non-string key".to_string())?;
        out.push(key);
    }
    Ok(out)
}

/// Parses the object accepted by `setQuality`; absent keys keep current values.
pub fn parse_quality(value: &JsValue) -> Result<Quality, String> {
    let object = as_object(value)?;
    let mut quality = Quality {
        antialias: None,
        shadows: None,
    };
    for key in keys_of(&object)? {
        let field = Reflect::get(value, &JsValue::from_str(&key))
            .map_err(|_| "INVALID_OPTIONS: cannot read option".to_string())?;
        match key.as_str() {
            "antialias" => {
                quality.antialias = Some(read_bool(&field, "antialias")?);
            }
            "shadows" => {
                quality.shadows = Some(read_bool(&field, "shadows")?);
            }
            other => return Err(format!("INVALID_OPTIONS: unknown quality option {other}")),
        }
    }
    Ok(quality)
}

fn read_bool(value: &JsValue, name: &str) -> Result<bool, String> {
    value
        .as_bool()
        .ok_or_else(|| format!("INVALID_OPTIONS: {name} must be a boolean"))
}

pub fn parse(value: &JsValue) -> Result<Options, String> {
    if missing(value) {
        return Ok(Options::default());
    }
    let object = as_object(value)?;
    let mut options = Options::default();
    for key in keys_of(&object)? {
        let field = Reflect::get(value, &JsValue::from_str(&key))
            .map_err(|_| "INVALID_OPTIONS: cannot read option".to_string())?;
        match key.as_str() {
            "clearColor" => options.clear_color = parse_color(&field)?,
            "quality" if !missing(&field) => {
                let quality = parse_quality(&field)?;
                options.antialias = quality.antialias.unwrap_or(false);
                options.shadows = quality.shadows.unwrap_or(true);
            }
            "onDeviceLost" => {
                if !missing(&field) && !field.is_function() {
                    return Err("INVALID_OPTIONS: onDeviceLost must be a function".into());
                }
                options.on_device_lost = field;
            }
            other => return Err(format!("INVALID_OPTIONS: unknown option {other}")),
        }
    }
    Ok(options)
}

fn parse_color(value: &JsValue) -> Result<wgpu::Color, String> {
    let text = js_sys::JSON::stringify(value)
        .ok()
        .and_then(|v| v.as_string())
        .ok_or_else(|| "INVALID_OPTIONS: clearColor must be an array".to_string())?;
    let channels: Vec<f32> = serde_json::from_str(&text)
        .map_err(|_| "INVALID_OPTIONS: clearColor must be an array of numbers".to_string())?;
    if channels.len() != 3 && channels.len() != 4 {
        return Err("INVALID_OPTIONS: clearColor needs 3 or 4 values".into());
    }
    if channels
        .iter()
        .any(|c| !c.is_finite() || !(0.0..=1.0).contains(c))
    {
        return Err("INVALID_OPTIONS: clearColor values must be in 0..=1".into());
    }
    Ok(wgpu::Color {
        r: channels[0] as f64,
        g: channels[1] as f64,
        b: channels[2] as f64,
        a: *channels.get(3).unwrap_or(&1.0) as f64,
    })
}
