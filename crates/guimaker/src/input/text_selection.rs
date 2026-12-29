//! A selection that spans several read-only text blocks.
//!
//! A [`super::text_editor::TextEditor`] owns one editable text. A document is
//! many blocks (paragraphs, list items, table cells, code), laid out apart and
//! often virtualised. This controller stores only two positions — a block
//! identity and a byte offset inside that block's plain text — plus whether a
//! drag is in progress. Coordinates are never stored: layout changes, scrolling,
//! text growth and rows outside the viewport do not move the endpoints.
//!
//! Block identities must be stable and ordered in document reading order
//! (monotonic ids, for example `row * 1000 + part * 100 + block`). That lets a
//! visible block know whether it lies between the two endpoints without keeping
//! a map of the whole document. Copying uses the application's full block list:
//! plain text with `\n` between blocks (table cells already carry `\t` and rows
//! `\n` in their block text, code keeps its exact text).

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use crate::input::grapheme;
use crate::style::TextBlockBinding;

/// A place in a document: a block and a byte inside its plain text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct TextPosition {
    /// Stable block identity, ordered in document reading order.
    pub block: u64,
    /// Byte offset in the block's plain text.
    pub byte: usize,
}

/// The selection of a document, empty until a drag moves it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TextSelection {
    /// Anchor and moving end; `None` when no selection is active.
    ends: Option<(TextPosition, TextPosition)>,
}

impl TextSelection {
    /// Starts at a position (pointer down).
    pub fn begin(&mut self, at: TextPosition) {
        self.ends = Some((at, at));
    }

    /// Moves the free end (pointer drag, or Shift+click).
    pub fn extend(&mut self, to: TextPosition) {
        let anchor = self.ends.map_or(to, |(anchor, _)| anchor);
        self.ends = Some((anchor, to));
    }

    /// Extends when a selection already exists, otherwise starts one.
    pub fn extend_or_begin(&mut self, at: TextPosition) {
        if self.ends.is_some() {
            self.extend(at);
        } else {
            self.begin(at);
        }
    }

    /// Sets both ends directly (Shift+click from a known anchor, word/block
    /// selection computed by the caller).
    pub fn set_ends(&mut self, anchor: TextPosition, head: TextPosition) {
        self.ends = Some((anchor, head));
    }

    /// The anchor and moving end, when a selection exists.
    #[must_use]
    pub fn ends(&self) -> Option<(TextPosition, TextPosition)> {
        self.ends
    }

    /// The normalized endpoints in reading order.
    #[must_use]
    pub fn ordered(&self) -> Option<(TextPosition, TextPosition)> {
        let (anchor, head) = self.ends?;
        Some(if anchor <= head {
            (anchor, head)
        } else {
            (head, anchor)
        })
    }

    /// Selects the word at a position (double click).
    ///
    /// `text` is the full block plain text and `at.byte` is inside it.
    pub fn select_word(&mut self, at: TextPosition, text: &str) {
        let (start, end) = grapheme::word_at(text, at.byte);
        self.ends = Some((
            TextPosition {
                block: at.block,
                byte: start,
            },
            TextPosition {
                block: at.block,
                byte: end,
            },
        ));
    }

    /// Selects the word at a local byte of a bound node (double click).
    pub fn select_word_local(&mut self, binding: TextBlockBinding, local_byte: usize, text: &str) {
        let (start, end) = grapheme::word_at(text, local_byte);
        let block = binding.block;
        self.ends = Some((
            TextPosition {
                block,
                byte: binding.start + start,
            },
            TextPosition {
                block,
                byte: binding.start + end,
            },
        ));
    }

    /// Selects a whole block (triple click).
    pub fn select_block(&mut self, block: u64, text: &str) {
        let end = TextPosition {
            block,
            byte: text.len(),
        };
        self.ends = Some((TextPosition { block, byte: 0 }, end));
    }

    /// Selects a whole bound node range (triple click on a paragraph/cell).
    pub fn select_binding(&mut self, binding: TextBlockBinding) {
        self.ends = Some((
            TextPosition {
                block: binding.block,
                byte: binding.start,
            },
            TextPosition {
                block: binding.block,
                byte: binding.end,
            },
        ));
    }

    /// Selects everything in a block list whose ids are slice indices.
    pub fn select_all(&mut self, blocks: &[&str]) {
        self.ends = blocks.last().map(|text| {
            let end = TextPosition {
                block: blocks.len() as u64 - 1,
                byte: text.len(),
            };
            (TextPosition { block: 0, byte: 0 }, end)
        });
    }

    /// Selects everything in a document with explicit stable block ids.
    pub fn select_all_blocks(&mut self, blocks: &[(u64, &str)]) {
        self.ends = blocks.last().map(|(id, text)| {
            let end = TextPosition {
                block: *id,
                byte: text.len(),
            };
            (
                TextPosition {
                    block: blocks[0].0,
                    byte: 0,
                },
                end,
            )
        });
    }

    /// Selects nothing.
    pub fn clear(&mut self) {
        self.ends = None;
    }

    /// Whether nothing is selected.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ends.is_none_or(|(anchor, head)| anchor == head)
    }

    /// The selected bytes of a block, on character boundaries.
    #[must_use]
    pub fn range_in(&self, block: u64, text: &str) -> Option<Range<usize>> {
        let (from, to) = self.ordered()?;
        if block < from.block || block > to.block {
            return None;
        }
        let start = if block == from.block {
            floor(text, from.byte)
        } else {
            0
        };
        let end = if block == to.block {
            floor(text, to.byte)
        } else {
            text.len()
        };
        (start < end).then_some(start..end)
    }

    /// The selected local byte range inside a bound text node.
    ///
    /// The range is relative to the node's own text (`0..node_len`), ready to
    /// paint or compare with shaped glyph offsets. It never includes bytes
    /// outside the binding (for example a table cell separator).
    #[must_use]
    pub fn local_range(&self, binding: TextBlockBinding) -> Option<Range<usize>> {
        let (from, to) = self.ordered()?;
        if binding.block < from.block || binding.block > to.block {
            return None;
        }
        let block_start = if binding.block == from.block {
            from.byte.max(binding.start)
        } else {
            binding.start
        };
        let block_end = if binding.block == to.block {
            to.byte.min(binding.end)
        } else {
            binding.end
        };
        let start = block_start.min(binding.end).saturating_sub(binding.start);
        let end = block_end.min(binding.end).saturating_sub(binding.start);
        (start < end).then_some(start..end)
    }

    /// The selected text, one block per line, from a provider in reading order.
    ///
    /// Blocks are paired with their stable identity, so a virtualised list can
    /// supply its whole document model even when only some rows are built.
    #[must_use]
    pub fn copy_blocks(&self, blocks: &[(u64, &str)]) -> String {
        let parts: Vec<&str> = blocks
            .iter()
            .filter_map(|(id, text)| self.range_in(*id, text).map(|range| &text[range]))
            .collect();
        parts.join("\n")
    }

    /// Compatibility helper for callers whose block ids are slice indices.
    #[must_use]
    pub fn copy(&self, blocks: &[&str]) -> String {
        let parts: Vec<&str> = blocks
            .iter()
            .enumerate()
            .filter_map(|(index, text)| self.range_in(index as u64, text).map(|range| &text[range]))
            .collect();
        parts.join("\n")
    }
}

/// The nearest grapheme-cluster boundary at or before `byte`.
///
/// Snapping to clusters (not scalar values) keeps combining accents and ZWJ
/// emoji whole in copied text and painted ranges.
fn floor(text: &str, byte: usize) -> usize {
    grapheme::floor_boundary(text, byte)
}

/// The word boundaries around a byte, exposed for hit-test helpers/tests.
#[must_use]
pub fn word_range(text: &str, byte: usize) -> Range<usize> {
    let (start, end) = grapheme::word_at(text, byte);
    start..end
}

/// Unified grapheme boundary helper for callers filling a position from a
/// pointer.
#[must_use]
pub fn snap_position(text: &str, block: u64, byte: usize) -> TextPosition {
    TextPosition {
        block,
        byte: grapheme::floor_boundary(text, byte),
    }
}

/// Segments `text` into words for tests and callers that need word spans.
#[must_use]
pub fn word_spans(text: &str) -> Vec<Range<usize>> {
    text.split_word_bound_indices()
        .map(|(start, word)| start..start + word.len())
        .collect()
}
