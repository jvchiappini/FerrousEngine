//! `ferrous_assets` — CPU-side asset loading for FerrousEngine.
//!
//! This crate is intentionally free of wgpu / GPU types (except for
//! the legacy `Texture2d` helper which still takes a `wgpu::Device`) so
//! it can be used in tools, headless tests, and the editor without a full
//! GPU context.
//!
//! ## Modules
//!
//! | Module           | Responsibility                                              |
//! |------------------|-------------------------------------------------------------|
//! | `gltf_loader`    | glTF/GLB import → `AssetModel` (CPU mesh + materials)       |
//! | `texture`        | PNG/JPEG → `Texture2d` (GPU upload, legacy)                 |
//! | `font`           | MSDF font atlas baking (parser, msdf_gen, atlas)            |
//! | `handle`         | `AssetHandle<T>`, `AssetState<T>` — type-safe handle system |
//! | `asset_trait`    | `Asset` trait — `import` + `type_name`                      |
//! | `server`         | `AssetServer` — non-blocking loader + hot-reload            |
//! | `gltf_importer`  | `GltfModel: Asset` — wraps `load_gltf`                      |
//! | `image_importer` | `ImageData: Asset` — CPU-side RGBA8 image                   |
//!
//! ## Phase 5 — Asset Pipeline (implemented)
//!
//! - `AssetHandle<T>` — type-safe, generation-tracked handle (8 bytes, `Copy`).
//! - `AssetServer` — background loading via rayon thread pool (native) /
//!   synchronous inline load (wasm32).
//! - `Asset` trait with `import` + `type_name`.
//! - Hot-reload via `notify` file watcher (non-wasm32 only).
//! - `GltfModel: Asset` and `ImageData: Asset` importers.

// ── existing modules ────────────────────────────────────────────────────────
// font support has been extracted to the `ferrous_font` crate.  The old
// module declaration is removed; consumers enable text support via the
// `text` feature (see below).
#[cfg(feature = "image")]
pub mod gltf_loader;
#[cfg(all(feature = "gpu", feature = "image"))]
pub mod texture;

/// Adobe `.cube` 3-D LUT parsing and validation (no GPU or image dependency).
pub mod lut;

/// CPU-side 3-D LUT and its parser errors.
pub use lut::{Lut3d, LutError};

// ── Phase 5: asset pipeline ─────────────────────────────────────────────────
// The core asset types have been extracted into `ferrous_asset_types`.
// We retain re-exports here for backward compatibility so existing imports
// continue to work.  The implementation logic (importers, server,
// etc.) still lives in this crate.
pub mod font_importer;
#[cfg(feature = "image")]
pub mod gltf_importer;
#[cfg(feature = "image")]
pub mod image_importer;
pub mod server;

// ── re-exports: legacy API (unchanged) ──────────────────────────────────────
/// Character set helpers (Spanish, French, full Unicode, etc.) — text feature only.
#[cfg(feature = "text")]
pub use ferrous_font::charset;
/// Memory-inventory bridge shared by the font and asset caches (text only).
#[cfg(feature = "text")]
pub use ferrous_font::inventory;
// Re-export `Font` from the new crate when text support is enabled so
// existing import paths continue to work.
#[cfg(feature = "text")]
pub use ferrous_font::Font;
#[cfg(feature = "image")]
pub use gltf_loader::{load_gltf, AssetMesh, AssetModel, RawMaterial};
/// Content-keyed SVG raster cache (`svg` + `gpu` + `image`); see
/// [`texture::SvgCache`].
#[cfg(all(feature = "gpu", feature = "svg", feature = "image"))]
pub use texture::SvgCache;
#[cfg(all(feature = "gpu", feature = "image"))]
pub use texture::Texture2d;

// ── re-exports: Phase 5 API ──────────────────────────────────────────────────
// types moved to `ferrous_asset_types`
pub use ferrous_asset_types::Asset;
pub use ferrous_asset_types::{AssetHandle, AssetState};
pub use font_importer::FontData;
#[cfg(feature = "image")]
pub use gltf_importer::GltfModel;
#[cfg(feature = "image")]
pub use image_importer::ImageData;
pub use server::AssetServer;

/// Convenience prelude — glob-import this in game/editor code.
pub mod prelude {
    pub use crate::{Asset, AssetHandle, AssetServer, AssetState, FontData};
    #[cfg(feature = "image")]
    pub use crate::{GltfModel, ImageData};
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "image")]
    use std::path::Path;

    #[cfg(feature = "image")]
    #[test]
    fn missing_file_returns_error() {
        let res = load_gltf(Path::new("this-file-does-not-exist.gltf"));
        assert!(res.is_err());
    }

    #[test]
    fn asset_server_can_be_constructed() {
        let _server = AssetServer::new();
    }

    #[cfg(feature = "image")]
    #[test]
    fn image_data_type_name() {
        assert_eq!(ImageData::type_name(), "ImageData");
    }

    #[cfg(feature = "image")]
    #[test]
    fn gltf_model_type_name() {
        assert_eq!(GltfModel::type_name(), "GltfModel");
    }
}
