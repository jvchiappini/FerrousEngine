//! A selection that spans several read-only text blocks.
//!
//! A [`super::text_editor::TextEditor`] owns one text. A document is many
//! blocks, laid out apart; this controller only stores two positions and turns
//! them into a byte range per block (to paint) and a text (to copy).

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

/// A place in a document: a block and a byte inside its text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct TextPosition {
    /// The block index.
    pub block: usize,
    /// The byte offset in the block's text.
    pub byte: usize,
}

/// The selection of a document, empty until a drag moves it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TextSelection {
    ends: Option<(TextPosition, TextPosition)>,
}

impl TextSelection {
    /// Starts at a position (pointer down).
    pub fn begin(&mut self, at: TextPosition) {
        self.ends = Some((at, at));
    }

    /// Moves the free end (pointer drag, or shift + click).
    pub fn extend(&mut self, to: TextPosition) {
        let anchor = self.ends.map_or(to, |(anchor, _)| anchor);
        self.ends = Some((anchor, to));
    }

    /// Selects the word at a position (double click).
    pub fn select_word(&mut self, at: TextPosition, text: &str) {
        let word = text
            .split_word_bound_indices()
            .find(|(start, word)| at.byte < start + word.len())
            .or_else(|| text.split_word_bound_indices().next_back());
        if let Some((start, word)) = word {
            let end = TextPosition {
                byte: start + word.len(),
                ..at
            };
            self.ends = Some((TextPosition { byte: start, ..at }, end));
        }
    }

    /// Selects a whole block (triple click).
    pub fn select_block(&mut self, block: usize, text: &str) {
        let end = TextPosition {
            block,
            byte: text.len(),
        };
        self.ends = Some((TextPosition { block, byte: 0 }, end));
    }

    /// Selects everything.
    pub fn select_all(&mut self, blocks: &[&str]) {
        self.ends = blocks.last().map(|text| {
            let end = TextPosition {
                block: blocks.len() - 1,
                byte: text.len(),
            };
            (TextPosition::default(), end)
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
    pub fn range_in(&self, block: usize, text: &str) -> Option<Range<usize>> {
        let (anchor, head) = self.ends?;
        let (from, to) = (anchor.min(head), anchor.max(head));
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

    /// The selected text, one line per block.
    #[must_use]
    pub fn copy(&self, blocks: &[&str]) -> String {
        let parts: Vec<&str> = blocks
            .iter()
            .enumerate()
            .filter_map(|(index, text)| self.range_in(index, text).map(|range| &text[range]))
            .collect();
        parts.join("\n")
    }
}

/// The nearest character boundary at or before `byte`.
fn floor(text: &str, byte: usize) -> usize {
    let mut byte = byte.min(text.len());
    while !text.is_char_boundary(byte) {
        byte -= 1;
    }
    byte
}
