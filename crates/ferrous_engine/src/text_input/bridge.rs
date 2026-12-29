//! Browser bridge for the text-editing session (`wasm32` only).
//!
//! The DOM work lives in `bridge.js`: one invisible real `<textarea>` follows
//! the active request (position, inputmode, enterkeyhint, font size 16 px,
//! `position: fixed`), receives composition/input/Enter events, focuses inside
//! pointer gestures and reports `visualViewport` height. This module installs
//! that script, converts its snapshots into [`PlatformSnapshot`] values (UTF-16
//! offsets become UTF-8 byte offsets) and syncs the request each frame.
//!
//! It never reads or writes the document text directly: the session state in
//! [`super::TextInputSession`] remains the single source of truth, so the same
//! logic is covered by host tests with the browser event order recorded there.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;

use js_sys::{Array, Function, Object, Reflect};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};

use super::{
    utf16_to_bytes, PlatformSnapshot, TextInputSession, TextNavigation, TextSessionRequest,
};

const BRIDGE_JS: &str = include_str!("bridge.js");

enum Queued {
    Snapshot(PlatformSnapshot),
    Submit,
    Cancel,
    Navigate(TextNavigation, bool),
    Viewport(f32, f32),
}

thread_local! {
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
    static QUEUE: RefCell<VecDeque<Queued>> = const { RefCell::new(VecDeque::new()) };
}

fn bridge_object() -> Option<Object> {
    let window = web_sys::window()?;
    let value = Reflect::get(window.as_ref(), &JsValue::from_str("__ferrousTextInput")).ok()?;
    value.dyn_into::<Object>().ok()
}

fn ensure_installed() -> Option<Object> {
    if INSTALLED.with(Cell::get) {
        return bridge_object();
    }
    INSTALLED.with(|installed| installed.set(true));
    let _ = js_sys::eval(BRIDGE_JS);
    let bridge = bridge_object()?;
    let install = Reflect::get(&bridge, &JsValue::from_str("install"))
        .ok()?
        .dyn_into::<Function>()
        .ok()?;
    let callback = Closure::<dyn FnMut(JsValue)>::new(move |value: JsValue| {
        enqueue(&value);
    });
    let _ = install.call1(&bridge, callback.as_ref());
    callback.forget();
    Some(bridge)
}

fn enqueue(value: &JsValue) {
    let Some(object) = value.clone().dyn_into::<Object>().ok() else {
        return;
    };
    let kind = string_property(&object, "type");
    match kind.as_str() {
        "snapshot" => {
            let text = string_property(&object, "value");
            let start = number_property(&object, "start").max(0.0) as usize;
            let end = number_property(&object, "end").max(0.0) as usize;
            let selection = utf16_to_bytes(&text, start, end);
            let composing = Reflect::get(&object, &JsValue::from_str("composing"))
                .ok()
                .and_then(|value| value.as_bool())
                .unwrap_or(false);
            QUEUE.with(|queue| {
                queue
                    .borrow_mut()
                    .push_back(Queued::Snapshot(PlatformSnapshot {
                        value: text,
                        selection,
                        composing,
                    }));
            });
        }
        "submit" => QUEUE.with(|queue| queue.borrow_mut().push_back(Queued::Submit)),
        "cancel" => QUEUE.with(|queue| queue.borrow_mut().push_back(Queued::Cancel)),
        "navigate" => {
            let key = match string_property(&object, "key").as_str() {
                "up" => Some(TextNavigation::Up),
                "down" => Some(TextNavigation::Down),
                "home" => Some(TextNavigation::Home),
                "end" => Some(TextNavigation::End),
                "pageup" => Some(TextNavigation::PageUp),
                "pagedown" => Some(TextNavigation::PageDown),
                _ => None,
            };
            if let Some(key) = key {
                let shift = Reflect::get(&object, &JsValue::from_str("shift"))
                    .ok()
                    .and_then(|value| value.as_bool())
                    .unwrap_or(false);
                QUEUE.with(|queue| queue.borrow_mut().push_back(Queued::Navigate(key, shift)));
            }
        }
        "viewport" => {
            let height = number_property(&object, "height") as f32;
            let offset_top = number_property(&object, "offsetTop") as f32;
            QUEUE.with(|queue| {
                queue
                    .borrow_mut()
                    .push_back(Queued::Viewport(height, offset_top));
            });
        }
        _ => {}
    }
}

fn string_property(object: &Object, name: &str) -> String {
    Reflect::get(object, &JsValue::from_str(name))
        .ok()
        .and_then(|value| value.as_string())
        .unwrap_or_default()
}

fn number_property(object: &Object, name: &str) -> f64 {
    Reflect::get(object, &JsValue::from_str(name))
        .ok()
        .and_then(|value| value.as_f64())
        .unwrap_or(0.0)
}

/// Drains browser events into the session. Call once before the app's update.
pub fn pump(session: &mut TextInputSession) {
    let queued: Vec<Queued> = QUEUE.with(|queue| queue.borrow_mut().drain(..).collect());
    for item in queued {
        match item {
            Queued::Snapshot(snapshot) => session.platform_snapshot(snapshot),
            Queued::Submit => session.platform_submit(),
            Queued::Cancel => session.platform_cancel(),
            Queued::Navigate(key, shift) => session.platform_navigate(key, shift),
            Queued::Viewport(height, offset_top) => session.set_viewport(height, offset_top),
        }
    }
}

/// Pushes the session's active request (or `None`) into the DOM control.
///
/// Runs only when the session changed (value, selection, cursor, attributes,
/// focus) so a steady frame does no DOM work. When called from a pointer event
/// handler the browser focus call stays inside the user gesture.
pub fn sync(session: &mut TextInputSession) {
    if !session.dom_dirty() && !session.focus_pending() {
        return;
    }
    let Some(bridge) = ensure_installed() else {
        session.mark_dom_synced();
        let _ = session.take_focus_request();
        return;
    };
    let focus = session.take_focus_request();
    let payload = match session.request().cloned() {
        Some(request) => active_payload(session, &request, focus),
        None => JsValue::NULL,
    };
    if let Ok(sync) = Reflect::get(&bridge, &JsValue::from_str("sync"))
        .and_then(|value| value.dyn_into::<Function>())
    {
        let _ = sync.call1(&bridge, &payload);
    }
    session.mark_dom_synced();
}

fn active_payload(
    session: &TextInputSession,
    request: &TextSessionRequest,
    focus: bool,
) -> JsValue {
    let object = Object::new();
    set(&object, "active", JsValue::from_bool(true));
    set(&object, "field", JsValue::from_f64(request.field as f64));
    let text = session.document_text();
    set(&object, "value", JsValue::from_str(text));
    let selection = session.document_selection();
    set(
        &object,
        "start",
        JsValue::from_f64(bytes_to_utf16(text, selection.start) as f64),
    );
    set(
        &object,
        "end",
        JsValue::from_f64(bytes_to_utf16(text, selection.end) as f64),
    );
    let cursor = Array::of4(
        &JsValue::from_f64(f64::from(request.cursor.x)),
        &JsValue::from_f64(f64::from(request.cursor.y)),
        &JsValue::from_f64(f64::from(request.cursor.width)),
        &JsValue::from_f64(f64::from(request.cursor.height)),
    );
    set(&object, "cursor", cursor.into());
    match request.field_rect {
        Some(rect) => {
            let bounds = Array::of4(
                &JsValue::from_f64(f64::from(rect.x)),
                &JsValue::from_f64(f64::from(rect.y)),
                &JsValue::from_f64(f64::from(rect.width)),
                &JsValue::from_f64(f64::from(rect.height)),
            );
            set(&object, "bounds", bounds.into());
        }
        None => set(&object, "bounds", JsValue::NULL),
    }
    set(&object, "multiline", JsValue::from_bool(request.multiline));
    set(
        &object,
        "keyboard",
        JsValue::from_str(request.keyboard.attribute()),
    );
    set(
        &object,
        "enter",
        JsValue::from_str(request.enter.attribute()),
    );
    set(&object, "focus", JsValue::from_bool(focus));
    object.into()
}

fn set(object: &Object, name: &str, value: JsValue) {
    let _ = Reflect::set(object, &JsValue::from_str(name), &value);
}

fn bytes_to_utf16(text: &str, byte: usize) -> usize {
    let mut byte = byte.min(text.len());
    while !text.is_char_boundary(byte) {
        byte -= 1;
    }
    text[..byte].encode_utf16().count()
}
