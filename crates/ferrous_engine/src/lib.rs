//! # Ferrous Engine SDK
//!
//! Librería de Renderizado Profesional (SDK) de código abierto.
//!
//! Este crate es el punto de entrada principal para trabajar con el motor de renderizado Ferrous.
//! Permite inicializar el contexto gráfico, gestionar la escena y ejecutar el pipeline
//! de renderizado de forma determinista y profesional.
//!
//! ## Ejemplo de uso (SDK)
//!
//! ```rust,ignore
//! use ferrous_engine::Renderer;
//!
//! fn main() -> anyhow::Result<()> {
//!     let mut renderer = Renderer::builder()
//!         .with_dimensions(1920, 1080)
//!         .with_headless_mode(false)
//!         .build()?;
//!
//!     let mesh = renderer.spawn_mesh("player", Transform::identity());
//!     renderer.update_color(mesh, [0.8, 0.2, 0.2, 1.0]);
//!
//!     Ok(())
//! }
//! ```

/// glTF/image upload bridge: it registers GPU textures/materials/meshes, so
/// it belongs to the 3-D renderer and is absent from a Flat2D build.
#[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
mod asset_bridge;
mod builder;
pub mod config;
pub mod context;
mod graphics;
pub mod plugin;
/// Desktop-only: presenting a popup frame through the selected backend.
#[cfg(not(target_arch = "wasm32"))]
pub mod popup_present;
pub mod redraw;
pub mod render_context;
pub mod renderer;
mod runner;
pub mod runtime_font;
pub mod screenshot;
pub mod text_input;
pub mod traits;
mod window_style;
pub mod windows;

// --- Re-exports Principales (SDK Facade) ---
/// The GPU startup policy types, so an application can name them.
#[cfg(not(target_arch = "wasm32"))]
pub use graphics::pipeline_cache_key;
pub use renderer::{EngineError, Renderer, RendererBuilder, RendererConfig};

// --- Tipos de Escena y Transformación ---
pub use ferrous_core::api::types::NodeId;
pub use ferrous_core::scene::{
    AnimJob, Animator, BillboardMode, Camera3D, Camera3DBuilder, DirectionalLight, EasingType,
    Material, MaterialBuilder, MaterialComponent, OrbitCamera,
};
pub use ferrous_core::{Color, Transform, World};

// --- Sistema de Exportación ---
pub use ferrous_renderer::exporter::{FFmpegExporter, FrameExporter};

// --- Compatibilidad con Framework (Opcional) ---
pub use builder::{
    default_backends, default_backends_for_mode, flat2d_backends, resolve_present_mode, App,
    AppConfig, AppMode, Backend, PipelineCacheConfig, PresentMode, DX12_COMPILER_ENV,
    PRESENT_MODE_ENV,
};
pub use context::{AppContext, WindowResizeDirection};
pub use ferrous_core::scene::camera::Projection as ProjectionType;
pub use redraw::{RedrawPolicy, Waker};
pub use render_context::RenderContext;
pub use screenshot::Screenshot;
pub use traits::{DrawContext, FerrousApp, FileDropEvent, FileDropKind};

// --- Re-exports de Utilidad (ferrous_core / glam) ---
pub use ferrous_core::glam;
pub use ferrous_core::glam::{Mat4, Quat, Vec2, Vec3, Vec4};
pub use ferrous_core::scene::world::types::{PathCommand, PathData};
pub use ferrous_core::{
    Handle, InputState, KeyCode, MouseButton, RenderQuality, RenderStats, Time, TimeClock, Viewport,
};
pub use ferrous_ecs::prelude::Entity;

// --- Estilos de Renderizado ---
#[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
pub use ferrous_renderer::{AntialiasingMode, FxaaParams};
pub use ferrous_renderer::{RenderStyle, RendererMode};
// Runtime 2D performance/config API (metrics + knobs).  Re-exported so a
// consumer only needs to depend on `ferrous_engine`.
pub use ferrous_renderer::{
    Antialiasing2d, Frame2dCounters, Frame2dStats, Grid2dParams, Render2dConfig, Static2dBatchId,
};

// --- Helpers de Assets ---
#[cfg(any(feature = "render-3d", not(feature = "flat2d")))]
pub use crate::asset_bridge::{spawn_gltf, spawn_gltf_async, GltfSpawnTask};

// --- Startup trace (generic marks so an application can add its own) ---
/// The process-wide GPU/CPU memory inventory (`memory::report_json`), so an
/// app that exits on its own can print the same report the runner prints.
pub use ferrous_core::memory;
pub use ferrous_core::startup;

// Gizmo types
pub use ferrous_renderer::scene::GizmoDraw;

// Export wgpu and winit types for consumers
pub use wgpu;
pub use winit;
pub use winit::window::CursorIcon;
