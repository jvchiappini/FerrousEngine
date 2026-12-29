//! A windowed list whose rows have different heights (chat messages, logs).
//!
//! [`super::virtual_list::VirtualList`] needs equal rows. This one keeps each
//! row's measured height and answers "which rows are visible" and "where does
//! row `n` start" in `O(log n)`. It also owns the two behaviours a growing
//! list needs: it follows the end while the reader is there, and it keeps the
//! text under the reader still when a row above changes height.

#![allow(clippy::cast_precision_loss)] // reason: row counts are bounded UI quantities
use std::ops::Range;

/// How close to the end, in logical pixels, still counts as being there.
const END_SLACK: f32 = 4.0;

/// The window over a list of rows with measured heights.
#[derive(Clone, Debug, Default)]
pub struct FlowList {
    heights: Vec<f32>,
    /// Fenwick tree of `heights`, 1-based.
    sums: Vec<f64>,
    offset: f32,
    viewport: f32,
    away: bool,
}

impl FlowList {
    /// An empty list that follows its end.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The number of rows.
    #[must_use]
    pub fn len(&self) -> usize {
        self.heights.len()
    }

    /// Whether the list has no rows.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.heights.is_empty()
    }

    /// Changes the number of rows; new ones start with `estimate` as height.
    pub fn set_len(&mut self, len: usize, estimate: f32) {
        if len != self.heights.len() {
            self.heights.resize(len, clean(estimate));
            self.rebuild();
        }
        self.settle();
    }

    /// Records the measured height of a row.
    pub fn set_height(&mut self, index: usize, height: f32) {
        let height = clean(height);
        let Some(old) = self.heights.get(index).copied() else {
            return;
        };
        if (old - height).abs() < f32::EPSILON {
            return;
        }
        let above = self.top(index) + old <= self.offset;
        self.heights[index] = height;
        let mut node = index + 1;
        while node < self.sums.len() {
            self.sums[node] += f64::from(height) - f64::from(old);
            node += node & node.wrapping_neg();
        }
        if self.away && above {
            self.offset += height - old;
        }
        self.settle();
    }

    /// Sets the visible height.
    pub fn set_viewport(&mut self, height: f32) {
        self.viewport = clean(height);
        self.settle();
    }

    /// Scrolls by `delta` pixels (positive goes down). Reaching the end
    /// resumes following it; leaving it stops.
    pub fn scroll_by(&mut self, delta: f32) {
        if delta.is_finite() {
            self.offset = (self.offset + delta).clamp(0.0, self.max_offset());
            self.away = self.max_offset() - self.offset > END_SLACK;
        }
    }

    /// Goes to the end and follows it.
    pub fn follow_end(&mut self) {
        self.away = false;
        self.settle();
    }

    /// Whether new content keeps the end in view.
    #[must_use]
    pub const fn follows_end(&self) -> bool {
        !self.away
    }

    /// The current scroll offset.
    #[must_use]
    pub const fn offset(&self) -> f32 {
        self.offset
    }

    /// The height of every row together.
    #[must_use]
    pub fn total_height(&self) -> f32 {
        self.top(self.len())
    }

    /// Where a row starts, from the top of the content.
    #[must_use]
    #[allow(clippy::cast_possible_truncation)] // reason: pixels fit in f32
    pub fn top(&self, index: usize) -> f32 {
        let (mut node, mut sum) = (index.min(self.len()), 0.0);
        while node > 0 {
            sum += self.sums[node];
            node -= node & node.wrapping_neg();
        }
        sum as f32
    }

    /// The row at a content height; the last one past the end.
    #[must_use]
    pub fn index_at(&self, y: f32) -> Option<usize> {
        if self.is_empty() {
            return None;
        }
        let (mut node, mut left) = (0, f64::from(y.max(0.0)));
        let mut step = self.len().next_power_of_two();
        while step > 0 {
            if let Some(sum) = self.sums.get(node + step).filter(|sum| **sum <= left) {
                left -= sum;
                node += step;
            }
            step /= 2;
        }
        Some(node.min(self.len() - 1))
    }

    /// The rows to build, with `overscan` more on each side.
    #[must_use]
    pub fn window(&self, overscan: usize) -> Range<usize> {
        let Some(first) = self.index_at(self.offset) else {
            return 0..0;
        };
        let last = self.index_at(self.offset + self.viewport).unwrap_or(first);
        first.saturating_sub(overscan)..(last + 1 + overscan).min(self.len())
    }

    fn max_offset(&self) -> f32 {
        (self.total_height() - self.viewport).max(0.0)
    }

    fn settle(&mut self) {
        let end = self.max_offset();
        self.offset = if self.away {
            self.offset.clamp(0.0, end)
        } else {
            end
        };
    }

    fn rebuild(&mut self) {
        self.sums = vec![0.0; self.heights.len() + 1];
        for index in 1..self.sums.len() {
            self.sums[index] += f64::from(self.heights[index - 1]);
            let parent = index + (index & index.wrapping_neg());
            if parent < self.sums.len() {
                self.sums[parent] += self.sums[index];
            }
        }
    }
}

fn clean(height: f32) -> f32 {
    if height.is_finite() {
        height.max(0.0)
    } else {
        0.0
    }
}
