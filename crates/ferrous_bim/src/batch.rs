//! CPU mirror of one large instance buffer, with partial dirty tracking.
//!
//! Elements are appended into the batch of their mesh; changing one element
//! marks only its slot. `take_dirty_ranges` merges contiguous dirty slots so
//! the renderer uploads only the changed bytes (one slot = 128 bytes) instead
//! of re-sending the whole batch every frame.

use crate::geometry::BimInstance;

/// Instance array for one mesh, with dirty-slot tracking.
#[derive(Debug, Default)]
pub struct MeshBatchCpu {
    pub instances: Vec<BimInstance>,
    /// Element index that owns each slot (kept in sync on swap-remove).
    pub owners: Vec<usize>,
    dirty_slots: Vec<u32>,
    dirty_all: bool,
}

impl MeshBatchCpu {
    /// Number of live instances in this batch.
    pub fn len(&self) -> usize {
        self.instances.len()
    }

    pub fn is_empty(&self) -> bool {
        self.instances.is_empty()
    }

    /// Marks one instance slot as needing a GPU upload.
    pub fn mark_slot(&mut self, slot: u32) {
        if !self.dirty_all {
            self.dirty_slots.push(slot);
        }
    }

    /// Marks the whole batch dirty (used when the origin or a material moves).
    pub fn mark_all(&mut self) {
        self.dirty_all = true;
        self.dirty_slots.clear();
    }

    /// `true` when at least one byte needs uploading.
    pub fn has_dirty(&self) -> bool {
        self.dirty_all || !self.dirty_slots.is_empty()
    }

    /// Takes the dirty slots as merged contiguous `(start, count)` ranges and
    /// clears the dirty state. Duplicate slots are collapsed.
    pub fn take_dirty_ranges(&mut self) -> Vec<(u32, u32)> {
        let len = self.instances.len() as u32;
        if self.dirty_all {
            self.dirty_all = false;
            self.dirty_slots.clear();
            return if len == 0 { Vec::new() } else { vec![(0, len)] };
        }
        if self.dirty_slots.is_empty() {
            return Vec::new();
        }
        self.dirty_slots.sort_unstable();
        self.dirty_slots.dedup();
        let mut ranges: Vec<(u32, u32)> = Vec::new();
        for slot in self.dirty_slots.drain(..) {
            if slot >= len {
                continue;
            }
            match ranges.last_mut() {
                Some((start, count)) if *start + *count == slot => *count += 1,
                _ => ranges.push((slot, 1)),
            }
        }
        ranges
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::BimInstance;
    use bytemuck::Zeroable;

    fn dummy() -> BimInstance {
        BimInstance::zeroed()
    }

    #[test]
    fn single_element_change_uploads_only_its_slot() {
        let mut batch = MeshBatchCpu::default();
        for _ in 0..1000 {
            batch.instances.push(dummy());
        }
        batch.take_dirty_ranges();
        batch.mark_slot(417);
        assert_eq!(batch.take_dirty_ranges(), vec![(417, 1)]);
        assert!(!batch.has_dirty());
    }

    #[test]
    fn adjacent_and_duplicate_slots_merge_into_ranges() {
        let mut batch = MeshBatchCpu::default();
        for _ in 0..10 {
            batch.instances.push(dummy());
        }
        batch.take_dirty_ranges();
        for slot in [3u32, 1, 2, 2, 7] {
            batch.mark_slot(slot);
        }
        assert_eq!(batch.take_dirty_ranges(), vec![(1, 3), (7, 1)]);
    }

    #[test]
    fn initial_append_is_one_contiguous_range() {
        let mut batch = MeshBatchCpu::default();
        for slot in 0..50u32 {
            batch.instances.push(dummy());
            batch.mark_slot(slot);
        }
        assert_eq!(batch.take_dirty_ranges(), vec![(0, 50)]);
    }
}
