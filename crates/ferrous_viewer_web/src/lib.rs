//! Minimal browser viewer front on `ferrous_bim` (cdylib for WebAssembly).
//!
//! Receives a JSON description in metres (materials + boxes, tubes and free
//! meshes with id, layer, material and position), builds a `ferrous_bim`
//! scene and presents it on an HTML canvas with WebGPU when available and
//! WebGL2 otherwise. It does not know building semantics (footings, bars):
//! the engine only draws generic shapes. It renders on demand (no work while
//! the view is unchanged), exposes layers, clip planes, pick and quality, and
//! contains no visible user text: the page owns all labels and error messages,
//! using the error codes in `viewer.d.ts`.
//!
//! `description` and `build_scene` are pure data modules covered by native
//! tests; `browser` holds the wasm-bindgen surface.

#[cfg(target_arch = "wasm32")]
mod browser;
#[cfg(any(target_arch = "wasm32", test))]
mod build_scene;
#[cfg(any(target_arch = "wasm32", test))]
mod description;

#[cfg(target_arch = "wasm32")]
pub use browser::{create, Viewer};
#[cfg(any(target_arch = "wasm32", test))]
pub use description::{Description, MaterialDesc, PieceDesc, ShapeDesc};
