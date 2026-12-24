//! BIM scene: materials, meshes and elements in local-origin coordinates.
//!
//! Element transforms are stored as double-precision world centres; the GPU
//! instance matrix is built from the `LocalOrigin` so UTM-sized coordinates
//! never reach `f32` untranslated. Every mutation marks only the affected
//! batch slot, which is what lets the renderer upload one element's 128-byte
//! instance instead of the whole scene.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use glam::{Mat4, Quat, Vec3};

use crate::batch::MeshBatchCpu;
use crate::geometry::{
    BimInstance, BimMesh, FLAG_ALPHA_MASK, FLAG_BLEND, FLAG_UNCLIPPED, FLAG_VISIBLE,
};
use crate::transform::LocalOrigin;
use ferrous_core::scene::AlphaMode;

mod material;

pub use material::{BimMaterial, Finish};

/// Process-wide mesh revision so a new scene never reuses a revision the
/// renderer already uploaded for different geometry.
static NEXT_MESH_REVISION: AtomicU64 = AtomicU64::new(1);

fn next_mesh_revision() -> u64 {
    NEXT_MESH_REVISION.fetch_add(1, Ordering::Relaxed)
}

/// Mesh slot plus a revision that increments on geometry updates.
#[derive(Debug, Clone)]
pub(crate) struct BimMeshEntry {
    pub mesh: BimMesh,
    pub revision: u64,
}

/// One building element. `mesh == 0` is the shared unit box.
#[derive(Debug, Clone)]
pub struct BimElement {
    pub id: u64,
    pub mesh: u32,
    pub world_center: [f64; 3],
    pub scale: Vec3,
    pub rotation: Quat,
    pub material: u32,
    pub visible: bool,
    /// Whether clip planes cut this element.
    pub clipped: bool,
    pub(crate) batch_slot: u32,
}

/// Scene storage for BIM elements. Additive: owns no 2D/GUIMaker state.
#[derive(Debug)]
pub struct BimScene {
    origin: LocalOrigin,
    materials: Vec<BimMaterial>,
    meshes: Vec<BimMeshEntry>,
    batches: Vec<MeshBatchCpu>,
    elements: Vec<BimElement>,
    index_by_id: HashMap<u64, usize>,
    revision: u64,
}

impl BimScene {
    /// Creates an empty scene with the built-in box mesh (id 0) and one
    /// default material (id 0).
    pub fn new(origin: LocalOrigin) -> Self {
        Self {
            origin,
            materials: vec![BimMaterial::default()],
            meshes: vec![BimMeshEntry {
                mesh: BimMesh::unit_box(),
                revision: next_mesh_revision(),
            }],
            batches: vec![MeshBatchCpu::default()],
            elements: Vec::new(),
            index_by_id: HashMap::new(),
            revision: 1,
        }
    }

    /// Monotonic revision that changes on every scene mutation. The renderer
    /// uses it to decide whether colour and shadow passes need re-encoding.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    fn touch(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn origin(&self) -> LocalOrigin {
        self.origin
    }

    /// Re-centres the local origin. All instances are rebuilt and marked dirty.
    pub fn set_origin(&mut self, origin: LocalOrigin) {
        if origin == self.origin {
            return;
        }
        self.origin = origin;
        self.touch();
        let indices: Vec<usize> = (0..self.elements.len()).collect();
        for index in indices {
            let element = &self.elements[index];
            let mesh = element.mesh;
            let slot = element.batch_slot;
            self.write_instance(index);
            if let Some(batch) = self.batches.get_mut(mesh as usize) {
                batch.mark_slot(slot);
            }
        }
    }

    /// Adds a material and returns its index.
    pub fn add_material(&mut self, material: BimMaterial) -> u32 {
        self.materials.push(material);
        self.touch();
        (self.materials.len() - 1) as u32
    }

    pub fn material(&self, index: u32) -> Option<&BimMaterial> {
        self.materials.get(index as usize)
    }

    /// Replaces a material and refreshes every element that uses it.
    pub fn set_material(&mut self, index: u32, material: BimMaterial) {
        let Some(slot) = self.materials.get_mut(index as usize) else {
            return;
        };
        *slot = material;
        self.touch();
        for element_index in 0..self.elements.len() {
            if self.elements[element_index].material == index {
                let mesh = self.elements[element_index].mesh;
                let slot = self.elements[element_index].batch_slot;
                self.write_instance(element_index);
                if let Some(batch) = self.batches.get_mut(mesh as usize) {
                    batch.mark_slot(slot);
                }
            }
        }
    }

    /// Registers a custom mesh and returns its id (the box is id 0).
    pub fn add_mesh(&mut self, mesh: BimMesh) -> u32 {
        let id = self.meshes.len() as u32;
        self.meshes.push(BimMeshEntry {
            mesh,
            revision: next_mesh_revision(),
        });
        self.batches.push(MeshBatchCpu::default());
        self.touch();
        id
    }

    /// Replaces a registered mesh's geometry and bumps its revision.
    pub fn update_mesh(&mut self, id: u32, mesh: BimMesh) {
        if let Some(entry) = self.meshes.get_mut(id as usize) {
            entry.mesh = mesh;
            entry.revision = next_mesh_revision();
            self.touch();
        }
    }

    pub fn mesh_count(&self) -> u32 {
        self.meshes.len() as u32
    }

    /// Adds a box from local metres (convenience for tests and local scenes).
    pub fn add_box_local(
        &mut self,
        id: u64,
        center: Vec3,
        half_extents: Vec3,
        material: u32,
    ) -> Result<(), BimError> {
        self.add_box_world(id, self.origin.to_world(center), half_extents, material)
    }

    /// Adds a box from double-precision world coordinates (UTM-safe).
    pub fn add_box_world(
        &mut self,
        id: u64,
        world_center: [f64; 3],
        half_extents: Vec3,
        material: u32,
    ) -> Result<(), BimError> {
        self.add_element(id, 0, world_center, half_extents, Quat::IDENTITY, material)
    }

    /// Adds an instance of a registered mesh.
    pub fn add_element(
        &mut self,
        id: u64,
        mesh: u32,
        world_center: [f64; 3],
        scale: Vec3,
        rotation: Quat,
        material: u32,
    ) -> Result<(), BimError> {
        if self.index_by_id.contains_key(&id) {
            return Err(BimError::DuplicateId(id));
        }
        if mesh as usize >= self.meshes.len() {
            return Err(BimError::UnknownMesh(mesh));
        }
        if material as usize >= self.materials.len() {
            return Err(BimError::UnknownMaterial(material));
        }
        let slot = self.batches[mesh as usize].len() as u32;
        let index = self.elements.len();
        self.elements.push(BimElement {
            id,
            mesh,
            world_center,
            scale,
            rotation,
            material,
            visible: true,
            clipped: true,
            batch_slot: slot,
        });
        self.index_by_id.insert(id, index);
        let instance = self.build_instance(index);
        let batch = &mut self.batches[mesh as usize];
        batch.instances.push(instance);
        batch.owners.push(index);
        batch.mark_slot(slot);
        self.touch();
        Ok(())
    }

    /// Removes an element; the last slot in its batch is swapped into place.
    pub fn remove_element(&mut self, id: u64) -> bool {
        let Some(index) = self.index_by_id.remove(&id) else {
            return false;
        };
        let last = self.elements.len() - 1;
        let removed = self.elements.swap_remove(index);
        if index != last {
            let moved_id = self.elements[index].id;
            self.index_by_id.insert(moved_id, index);
        }
        let mesh = removed.mesh as usize;
        let slot = removed.batch_slot as usize;
        let last_slot = self.batches[mesh].instances.len() - 1;
        self.batches[mesh].instances.swap_remove(slot);
        let mut owner = self.batches[mesh].owners.swap_remove(slot);
        if owner == last {
            owner = index;
        }
        if slot != last_slot {
            self.elements[owner].batch_slot = slot as u32;
            let instance = self.build_instance(owner);
            self.batches[mesh].instances[slot] = instance;
            self.batches[mesh].mark_slot(slot as u32);
        }
        self.touch();
        true
    }

    /// Updates an element's transform; marks only its batch slot dirty.
    pub fn set_element_transform(
        &mut self,
        id: u64,
        world_center: [f64; 3],
        scale: Vec3,
        rotation: Quat,
    ) -> bool {
        let Some(&index) = self.index_by_id.get(&id) else {
            return false;
        };
        let element = &mut self.elements[index];
        element.world_center = world_center;
        element.scale = scale;
        element.rotation = rotation;
        self.mark_element_dirty(index);
        self.touch();
        true
    }

    /// Changes an element's material index; updates only its instance.
    pub fn set_element_material(&mut self, id: u64, material: u32) -> bool {
        if material as usize >= self.materials.len() {
            return false;
        }
        let Some(&index) = self.index_by_id.get(&id) else {
            return false;
        };
        self.elements[index].material = material;
        self.mark_element_dirty(index);
        self.touch();
        true
    }

    /// Shows or hides an element without removing it.
    pub fn set_element_visible(&mut self, id: u64, visible: bool) -> bool {
        let Some(&index) = self.index_by_id.get(&id) else {
            return false;
        };
        self.elements[index].visible = visible;
        self.mark_element_dirty(index);
        self.touch();
        true
    }

    /// Chooses whether the clip planes cut one element.
    pub fn set_element_clipped(&mut self, id: u64, clipped: bool) -> bool {
        let Some(&index) = self.index_by_id.get(&id) else {
            return false;
        };
        self.elements[index].clipped = clipped;
        self.mark_element_dirty(index);
        self.touch();
        true
    }

    /// Bounds of the visible elements that are transparent, or of those that
    /// are not; `None` when there is nothing of that kind.
    pub fn visible_bounds(&self, transparent: bool) -> Option<(Vec3, Vec3)> {
        self.elements
            .iter()
            .filter(|e| e.visible)
            .filter(|e| {
                let material = self.materials.get(e.material as usize);
                material.is_some_and(|m| m.alpha_mode == AlphaMode::Blend) == transparent
            })
            .map(|e| self.element_bounds(e))
            .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
    }

    fn element_bounds(&self, element: &BimElement) -> (Vec3, Vec3) {
        let c = self.origin.to_local(element.world_center);
        if element.mesh != 0 {
            if let Some(entry) = self.meshes.get(element.mesh as usize) {
                let mut min = Vec3::splat(f32::INFINITY);
                let mut max = Vec3::splat(f32::NEG_INFINITY);
                for v in &entry.mesh.vertices {
                    let p = c + element.rotation * (Vec3::from_array(v.position) * element.scale);
                    min = min.min(p);
                    max = max.max(p);
                }
                return (min, max);
            }
        }
        let half = element.scale.abs();
        (c - half, c + half)
    }

    /// Maps a 1-based id-buffer pick value back to the element id. Pick 0 is
    /// background.
    pub fn element_id_by_pick(&self, pick: u32) -> Option<u64> {
        if pick == 0 {
            return None;
        }
        self.elements.get((pick - 1) as usize).map(|e| e.id)
    }

    pub fn element(&self, id: u64) -> Option<&BimElement> {
        self.index_by_id
            .get(&id)
            .and_then(|&i| self.elements.get(i))
    }

    pub fn element_count(&self) -> usize {
        self.elements.len()
    }

    pub fn elements(&self) -> &[BimElement] {
        &self.elements
    }

    /// Local-space bounds of all elements (used by camera framing).
    pub fn local_bounds(&self) -> Option<(Vec3, Vec3)> {
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        for element in &self.elements {
            let (low, high) = self.element_bounds(element);
            min = min.min(low);
            max = max.max(high);
        }
        if self.elements.is_empty() {
            None
        } else {
            Some((min, max))
        }
    }

    fn mark_element_dirty(&mut self, index: usize) {
        let mesh = self.elements[index].mesh;
        let slot = self.elements[index].batch_slot;
        self.write_instance(index);
        if let Some(batch) = self.batches.get_mut(mesh as usize) {
            batch.mark_slot(slot);
        }
    }

    fn write_instance(&mut self, index: usize) {
        let mesh = self.elements[index].mesh;
        let slot = self.elements[index].batch_slot as usize;
        let instance = self.build_instance(index);
        if let Some(slot_ref) = self.batches[mesh as usize].instances.get_mut(slot) {
            *slot_ref = instance;
        }
    }

    fn build_instance(&self, index: usize) -> BimInstance {
        let element = &self.elements[index];
        let center = self.origin.to_local(element.world_center);
        let model = Mat4::from_scale_rotation_translation(element.scale, element.rotation, center);
        let material = self
            .materials
            .get(element.material as usize)
            .cloned()
            .unwrap_or_default();
        let mut flags = 0u32;
        if element.visible {
            flags |= FLAG_VISIBLE;
        }
        if !element.clipped {
            flags |= FLAG_UNCLIPPED;
        }
        let mut alpha_cutoff = 0.0f32;
        match material.alpha_mode {
            AlphaMode::Opaque => {}
            AlphaMode::Mask { cutoff } => {
                flags |= FLAG_ALPHA_MASK;
                alpha_cutoff = cutoff;
            }
            AlphaMode::Blend => {
                flags |= FLAG_BLEND;
            }
        }
        BimInstance {
            model: model.to_cols_array_2d(),
            color: material.base_color,
            params: [
                material.metallic,
                material.roughness,
                material.emissive,
                alpha_cutoff,
            ],
            ids: [
                element.id as u32,
                (element.id >> 32) as u32,
                flags,
                (index + 1) as u32,
            ],
            finish: [
                material.finish.grain_m,
                material.finish.mottling,
                material.finish.relief,
                material.finish.rib_pitch_m,
            ],
        }
    }

    pub(crate) fn meshes(&self) -> &[BimMeshEntry] {
        &self.meshes
    }

    pub(crate) fn batches(&self) -> &[MeshBatchCpu] {
        &self.batches
    }

    pub(crate) fn batches_mut(&mut self) -> &mut [MeshBatchCpu] {
        &mut self.batches
    }
}

/// Errors from scene mutation calls.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BimError {
    DuplicateId(u64),
    UnknownMesh(u32),
    UnknownMaterial(u32),
}

impl std::fmt::Display for BimError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::DuplicateId(id) => write!(f, "element id {id} already exists"),
            Self::UnknownMesh(id) => write!(f, "mesh {id} is not registered"),
            Self::UnknownMaterial(id) => write!(f, "material {id} is not registered"),
        }
    }
}

impl std::error::Error for BimError {}

#[cfg(test)]
mod tests;
