//! Additive BIM scene layer for FerrousEngine.
//!
//! The 2D API and GUIMaker are untouched: this crate adds a building-oriented
//! 3D layer on top of `ferrous_gpu`/`wgpu` and reuses the engine's camera
//! projection conventions and headless `EngineContext`.
//!
//! The layer is built in steps, each one committed on its own:
//!
//! 1. measurement harness + deterministic 5 000 / 20 000 box scene
//! 2. chunked, per-element instance buffers with partial uploads
//! 3. work camera math (orbit, pan, zoom to cursor, frame box, views)
//! 4. constant-pixel-width edge lines
//! 5. clipping planes with filled cut faces
//! 6. 3D id buffer with non-blocking readback and hover/selection highlight
//! 7. on-demand rendering (shadows included)

pub mod test_scene;

/// Number of boxes and materials used by the baseline benchmark.
pub use test_scene::{box_scene, TestBox};
