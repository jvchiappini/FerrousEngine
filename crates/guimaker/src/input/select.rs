//! Geometry and scrolling helpers for selectable text.
//!
//! These run only while the pointer hovers or drags over a selectable
//! container (hover cursor, press, drag, autoscroll); an idle frame with no
//! selection never calls them. Hit testing reuses the `TextShape` the layout
//! already shaped (glyph advances and wrapped lines), never re-measuring text.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)] // reason: text pixels and line indices are bounded UI quantities

use glam::Vec2;

use crate::input::grapheme;
use crate::input::text_selection::{TextPosition, TextSelection};
use crate::layout::LayoutEngine;
use crate::store::Store;
use crate::style::TextBlockBinding;
use crate::text::TextShape;
use crate::view::{NodeId, Tree};

/// Distance from a scroll container edge that starts autoscroll, in pixels.
const EDGE: f32 = 36.0;
/// Maximum autoscroll step per pointer event, in pixels.
const MAX_STEP: f32 = 28.0;

/// A hit on a selectable text node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextHit {
    /// The text node under the pointer.
    pub node: NodeId,
    /// The document position in the block.
    pub position: TextPosition,
    /// Byte offset inside the node's own text.
    pub local_byte: usize,
    /// The node's block binding.
    pub binding: TextBlockBinding,
}

/// The topmost selectable text node under `point`.
///
/// When `root` is supplied only its descendants are considered (the pointer
/// started inside that selectable container). Scans in reverse paint order;
/// it is called on pointer events, never per idle frame.
#[must_use]
pub fn hit_text<Msg>(
    tree: &Tree<Msg>,
    layout: &LayoutEngine,
    point: Vec2,
    root: Option<NodeId>,
) -> Option<TextHit> {
    for node in tree.nodes.iter().rev() {
        if !node.selectable || node.style.disabled || node.style.hidden {
            continue;
        }
        let Some(binding) = node.text_block else {
            continue;
        };
        if let Some(root) = root {
            if !is_descendant(tree, node.id, root) {
                continue;
            }
        }
        let Some(hit) = hit_node(tree, layout, node.id, binding, point) else {
            continue;
        };
        return Some(hit);
    }
    None
}

fn hit_node<Msg>(
    tree: &Tree<Msg>,
    layout: &LayoutEngine,
    id: NodeId,
    binding: TextBlockBinding,
    point: Vec2,
) -> Option<TextHit> {
    let node = tree.node(id)?;
    let text = node.text.as_ref()?.text();
    let rect = layout.rect(id);
    if point.x < rect.x
        || point.y < rect.y
        || point.x > rect.x + rect.width
        || point.y > rect.y + rect.height
    {
        return None;
    }
    let resolved = layout.resolved(id)?;
    let shape = layout.shape(id)?;
    let padding = resolved.padding;
    let content_x = rect.x + padding.left;
    let content_y = rect.y + padding.top;
    let content_h = (rect.height - padding.top - padding.bottom).max(0.0);
    let text_top = content_y + (content_h - shape.height) * 0.5;
    let line_height = resolved.text.style.line_height.max(1.0);
    let local = byte_at_point(shape, line_height, point.x - content_x, point.y - text_top);
    let local = grapheme::floor_boundary(&text, local);
    Some(TextHit {
        node: id,
        position: TextPosition {
            block: binding.block,
            byte: binding.start + local,
        },
        local_byte: local,
        binding,
    })
}

fn byte_at_point(shape: &TextShape, line_height: f32, x: f32, y: f32) -> usize {
    let line_index =
        ((y / line_height).floor().max(0.0) as usize).min(shape.lines.len().saturating_sub(1));
    let Some(line) = shape.lines.get(line_index) else {
        return 0;
    };
    for glyph in shape
        .glyphs
        .iter()
        .take(line.glyph_end)
        .skip(line.glyph_start)
    {
        if x < glyph.x + glyph.advance * 0.5 {
            return glyph.byte_start;
        }
    }
    line.end
}

fn is_descendant<Msg>(tree: &Tree<Msg>, id: NodeId, root: NodeId) -> bool {
    let mut current = Some(id);
    while let Some(candidate) = current {
        if candidate == root {
            return true;
        }
        current = tree.node(candidate).and_then(|node| node.parent);
    }
    false
}

/// The marked selectable container an element belongs to.
#[must_use]
pub fn selectable_root<Msg>(tree: &Tree<Msg>, id: NodeId) -> Option<NodeId> {
    let mut current = Some(id);
    while let Some(candidate) = current {
        let node = tree.node(candidate)?;
        if node.style.selectable_text {
            return Some(candidate);
        }
        current = node.parent;
    }
    None
}

/// A node found by its stable path hash.
#[must_use]
pub fn find_by_path<Msg>(tree: &Tree<Msg>, path: u64) -> Option<NodeId> {
    tree.nodes
        .iter()
        .find(|node| node.path_hash == path)
        .map(|node| node.id)
}

/// The nearest clipping scroll ancestor of `id`.
#[must_use]
pub fn scroll_ancestor<Msg>(
    tree: &Tree<Msg>,
    layout: &LayoutEngine,
    id: NodeId,
) -> Option<(NodeId, u64)> {
    let mut current = tree.node(id).and_then(|node| node.parent);
    while let Some(candidate) = current {
        let scrolls = layout
            .resolved(candidate)
            .is_some_and(|style| style.scroll.clips())
            || tree
                .node(candidate)
                .is_some_and(|node| node.style.scroll.any(|axes| axes.clips()));
        if scrolls {
            if let Some(node) = tree.node(candidate) {
                return Some((candidate, node.path_hash));
            }
        }
        current = tree.node(candidate).and_then(|node| node.parent);
    }
    None
}

/// Scrolls the container at `path` by `delta` (positive scrolls toward the end).
pub fn scroll_by<Msg>(
    tree: &Tree<Msg>,
    layout: &LayoutEngine,
    store: &mut Store,
    path: u64,
    delta: Vec2,
) -> bool {
    let Some(node) = find_by_path(tree, path) else {
        return false;
    };
    let rect = layout.rect(node);
    let content = layout.content_size(node);
    let max = Vec2::new(
        (content.width - rect.width).max(0.0),
        (content.height - rect.height).max(0.0),
    );
    let current = store.scroll(path);
    let next = Vec2::new(
        (current.x + delta.x).clamp(0.0, max.x),
        (current.y + delta.y).clamp(0.0, max.y),
    );
    store.set_scroll(path, next)
}

/// Scrolls when the dragged pointer is near the top or bottom edge.
///
/// Returns whether the scroll offset moved. The caller pushes the pointer
/// event before this, so the scroll is applied on the same frame.
pub fn auto_scroll<Msg>(
    tree: &Tree<Msg>,
    layout: &LayoutEngine,
    store: &mut Store,
    root_path: Option<u64>,
    pointer: Vec2,
) -> bool {
    let Some(root_path) = root_path else {
        return false;
    };
    let Some(root) = find_by_path(tree, root_path) else {
        return false;
    };
    let Some((_, path)) = scroll_ancestor(tree, layout, root) else {
        return false;
    };
    let Some(node) = find_by_path(tree, path) else {
        return false;
    };
    let rect = layout.rect(node);
    let (top, bottom) = (rect.y, rect.y + rect.height);
    let step = if pointer.y < top + EDGE {
        -edge_step(top + EDGE - pointer.y)
    } else if pointer.y > bottom - EDGE {
        edge_step(pointer.y - (bottom - EDGE))
    } else {
        0.0
    };
    if step == 0.0 {
        return false;
    }
    scroll_by(tree, layout, store, path, Vec2::new(0.0, step))
}

fn edge_step(distance: f32) -> f32 {
    (distance.clamp(0.0, EDGE) / EDGE * MAX_STEP).clamp(1.0, MAX_STEP)
}

/// Extends a selection to the text under `point` inside the selectable root.
pub fn extend_selection<Msg>(
    tree: &Tree<Msg>,
    layout: &LayoutEngine,
    selection: &mut TextSelection,
    root_path: Option<u64>,
    point: Vec2,
) -> bool {
    let root = root_path.and_then(|path| find_by_path(tree, path));
    let Some(hit) = hit_text(tree, layout, point, root) else {
        return false;
    };
    selection.extend(hit.position);
    true
}

/// Snaps a local byte of a node to a grapheme boundary in the node's text.
#[must_use]
pub fn snap_local(text: &str, byte: usize) -> usize {
    grapheme::floor_boundary(text, byte)
}
