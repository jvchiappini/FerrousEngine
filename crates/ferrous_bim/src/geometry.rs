//! CPU-side geometry types shared by the BIM scene and renderer.

use bytemuck::{Pod, Zeroable};

/// Vertex format for BIM meshes: position + normal (24 bytes).
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, Pod, Zeroable)]
pub struct BimVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
}

impl BimVertex {
    pub const fn layout() -> wgpu::VertexBufferLayout<'static> {
        const ATTRS: [wgpu::VertexAttribute; 2] = [
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x3,
                offset: 0,
                shader_location: 0,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x3,
                offset: 12,
                shader_location: 1,
            },
        ];
        wgpu::VertexBufferLayout {
            array_stride: 24,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &ATTRS,
        }
    }
}

/// CPU mesh uploaded once to large vertex/index buffers and drawn instanced.
#[derive(Debug, Clone, Default)]
pub struct BimMesh {
    pub vertices: Vec<BimVertex>,
    pub indices: Vec<u32>,
}

impl BimMesh {
    /// Unit cube spanning `[-1, 1]^3` with 24 vertices and 36 CCW indices.
    /// Element scale carries the half extents, so every box shares this mesh.
    pub fn unit_box() -> Self {
        let face = |n: [f32; 3], corners: [[f32; 3]; 4]| {
            [
                BimVertex {
                    position: corners[0],
                    normal: n,
                },
                BimVertex {
                    position: corners[1],
                    normal: n,
                },
                BimVertex {
                    position: corners[2],
                    normal: n,
                },
                BimVertex {
                    position: corners[3],
                    normal: n,
                },
            ]
        };
        let mut vertices = Vec::with_capacity(24);
        vertices.extend(face(
            [0.0, 0.0, 1.0],
            [
                [-1.0, -1.0, 1.0],
                [1.0, -1.0, 1.0],
                [1.0, 1.0, 1.0],
                [-1.0, 1.0, 1.0],
            ],
        ));
        vertices.extend(face(
            [0.0, 0.0, -1.0],
            [
                [1.0, -1.0, -1.0],
                [-1.0, -1.0, -1.0],
                [-1.0, 1.0, -1.0],
                [1.0, 1.0, -1.0],
            ],
        ));
        vertices.extend(face(
            [-1.0, 0.0, 0.0],
            [
                [-1.0, -1.0, -1.0],
                [-1.0, -1.0, 1.0],
                [-1.0, 1.0, 1.0],
                [-1.0, 1.0, -1.0],
            ],
        ));
        vertices.extend(face(
            [1.0, 0.0, 0.0],
            [
                [1.0, -1.0, 1.0],
                [1.0, -1.0, -1.0],
                [1.0, 1.0, -1.0],
                [1.0, 1.0, 1.0],
            ],
        ));
        vertices.extend(face(
            [0.0, 1.0, 0.0],
            [
                [-1.0, 1.0, 1.0],
                [1.0, 1.0, 1.0],
                [1.0, 1.0, -1.0],
                [-1.0, 1.0, -1.0],
            ],
        ));
        vertices.extend(face(
            [0.0, -1.0, 0.0],
            [
                [-1.0, -1.0, -1.0],
                [1.0, -1.0, -1.0],
                [1.0, -1.0, 1.0],
                [-1.0, -1.0, 1.0],
            ],
        ));
        let mut indices = Vec::with_capacity(36);
        for f in 0..6u32 {
            let b = f * 4;
            indices.extend_from_slice(&[b, b + 1, b + 2, b + 2, b + 3, b]);
        }
        Self { vertices, indices }
    }

    /// Unit cube edge endpoints (12 edges × 2 vertices) for the edge pass.
    pub fn unit_box_edges() -> Vec<[f32; 3]> {
        let c = [
            [-1.0, -1.0, -1.0],
            [1.0, -1.0, -1.0],
            [1.0, 1.0, -1.0],
            [-1.0, 1.0, -1.0],
            [-1.0, -1.0, 1.0],
            [1.0, -1.0, 1.0],
            [1.0, 1.0, 1.0],
            [-1.0, 1.0, 1.0],
        ];
        let edges = [
            (0, 1), (1, 2), (2, 3), (3, 0),
            (4, 5), (5, 6), (6, 7), (7, 4),
            (0, 4), (1, 5), (2, 6), (3, 7),
        ];
        edges.iter().flat_map(|&(a, b)| [c[a], c[b]]).collect()
    }
}

/// Per-element GPU instance. The material is baked into `color`/`params` so a
/// single batch can mix materials and still draw in one instanced call.
#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
pub struct BimInstance {
    pub model: [[f32; 4]; 4],
    pub color: [f32; 4],
    /// x = metallic, y = roughness, z = emissive strength, w = reserved.
    pub params: [f32; 4],
    /// [id low, id high, flags, material index].
    pub ids: [u32; 4],
}

pub const INSTANCE_SIZE: usize = std::mem::size_of::<BimInstance>();
pub const FLAG_VISIBLE: u32 = 1;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_box_is_closed_with_twelve_triangles() {
        let m = BimMesh::unit_box();
        assert_eq!(m.vertices.len(), 24);
        assert_eq!(m.indices.len(), 36);
        assert_eq!(m.indices.iter().copied().max(), Some(23));
        assert_eq!(BimMesh::unit_box_edges().len(), 24);
    }

    #[test]
    fn instance_size_matches_wgsl_alignment() {
        assert_eq!(INSTANCE_SIZE, 112);
        assert_eq!(INSTANCE_SIZE % 16, 0);
    }
}
