//! The `GUIMaker` visual designer.
//!
//! The designer is a `GUIMaker` app that edits a small design model — a tree of
//! containers, text and buttons that holds **tokens, never geometry** — and
//! shows three things at once: a component palette, a live preview rendered by
//! the library itself, and the `GUIMaker` builder code the model emits.
//!
//! The preview and the code come from the same [`design::Design`], so what the
//! designer shows and what it writes cannot diverge. [`codegen::module`] is
//! deterministic: the same model always produces the same source, and
//! `src/generated_views.rs` is exactly its output for
//! [`design::reference_designs`].
//!
//! Run the window with `cargo run -p guimaker_designer --features window`.
//!
//! # Scope
//!
//! The palette covers the component kinds the library proves today (columns,
//! rows, cards, text and buttons), and the inspector edits their spacing and
//! tone tokens. The rest of the component catalogue, click-selection on the
//! canvas and multi-element documents are recorded in
//! `crates/guimaker/docs/roadmap.md`.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod codegen;
pub mod design;
/// The generated reference views: exactly [`codegen::module`] for
/// [`design::reference_designs`], and compiled as an example target too.
pub mod generated_views;
pub mod ui;
