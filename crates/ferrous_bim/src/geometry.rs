//! CPU-side geometry types shared by the BIM scene and renderer.

use std::collections::HashMap;

use bytemuck::{Pod, Zeroable};
use glam::Vec3;

/// Vertex format for BIM meshes: position + normal + sweep (32 bytes).
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, Pod, Zeroable)]
pub struct BimVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    /// Swept shapes only: turn around the axis (0..=1) and metres along it.
    pub sweep: [f32; 2],
}

impl BimVertex {
    pub const fn layout() -> wgpu::VertexBufferLayout<'static> {
        const ATTRS: [wgpu::VertexAttribute; 3] = [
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
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x2,
                offset: 24,
                shader_location: 10,
            },
        ];
        wgpu::VertexBufferLayout {
            array_stride: 32,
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
        let mut vertices = Vec::with_capacity(24);
        let mut add_face = |n: [f32; 3], c: [[f32; 3]; 4]| {
            for position in c {
                vertices.push(BimVertex {
                    position,
                    normal: n,
                    sweep: [0.0; 2],
                });
            }
        };
        add_face(
            [0.0, 0.0, 1.0],
            [
                [-1.0, -1.0, 1.0],
                [1.0, -1.0, 1.0],
                [1.0, 1.0, 1.0],
                [-1.0, 1.0, 1.0],
            ],
        );
        add_face(
            [0.0, 0.0, -1.0],
            [
                [1.0, -1.0, -1.0],
                [-1.0, -1.0, -1.0],
                [-1.0, 1.0, -1.0],
                [1.0, 1.0, -1.0],
            ],
        );
        add_face(
            [-1.0, 0.0, 0.0],
            [
                [-1.0, -1.0, -1.0],
                [-1.0, -1.0, 1.0],
                [-1.0, 1.0, 1.0],
                [-1.0, 1.0, -1.0],
            ],
        );
        add_face(
            [1.0, 0.0, 0.0],
            [
                [1.0, -1.0, 1.0],
                [1.0, -1.0, -1.0],
                [1.0, 1.0, -1.0],
                [1.0, 1.0, 1.0],
            ],
        );
        add_face(
            [0.0, 1.0, 0.0],
            [
                [-1.0, 1.0, 1.0],
                [1.0, 1.0, 1.0],
                [1.0, 1.0, -1.0],
                [-1.0, 1.0, -1.0],
            ],
        );
        add_face(
            [0.0, -1.0, 0.0],
            [
                [-1.0, -1.0, -1.0],
                [1.0, -1.0, -1.0],
                [1.0, -1.0, 1.0],
                [-1.0, -1.0, 1.0],
            ],
        );
        let mut indices = Vec::with_capacity(36);
        for f in 0..6u32 {
            let b = f * 4;
            indices.extend_from_slice(&[b, b + 1, b + 2, b + 2, b + 3, b]);
        }
        Self { vertices, indices }
    }

    /// Extracts sharp edges (dihedral angle above `angle_threshold_deg`) as
    /// flat endpoint pairs. Coplanar triangle diagonals are dropped, so a box
    /// yields its 12 crisp edges instead of 18 triangle edges.
    ///
    /// A corner shaded as one smooth surface (both faces share their vertex
    /// normals, as around a tube) is not an edge, however few faces it has.
    pub fn extract_edges(&self, angle_threshold_deg: f32) -> Vec<[f32; 3]> {
        type PosKey = [u32; 3];
        let threshold = angle_threshold_deg.to_radians().cos();
        let key_of = |p: Vec3| [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()];
        /// Face normal, then the shading normal at each end of the edge.
        type Side = [Vec3; 3];
        let mut adjacency: HashMap<(PosKey, PosKey), (Vec3, Vec3, Vec<Side>)> = HashMap::new();
        for tri in self.indices.chunks_exact(3) {
            let (i0, i1, i2) = (tri[0], tri[1], tri[2]);
            let (Some(a), Some(b), Some(c)) = (
                self.vertices.get(i0 as usize),
                self.vertices.get(i1 as usize),
                self.vertices.get(i2 as usize),
            ) else {
                continue;
            };
            let pa = Vec3::from_array(a.position);
            let pb = Vec3::from_array(b.position);
            let pc = Vec3::from_array(c.position);
            let normal = (pb - pa).cross(pc - pa).normalize_or_zero();
            for (u, v) in [(i0, i1), (i1, i2), (i2, i0)] {
                let pu = Vec3::from_array(self.vertices[u as usize].position);
                let pv = Vec3::from_array(self.vertices[v as usize].position);
                let (ka, kb) = (key_of(pu), key_of(pv));
                let key = if ka <= kb { (ka, kb) } else { (kb, ka) };
                let shading = |i: u32| Vec3::from_array(self.vertices[i as usize].normal);
                let (a_pos, b_pos, side) = if ka <= kb {
                    (pu, pv, [normal, shading(u), shading(v)])
                } else {
                    (pv, pu, [normal, shading(v), shading(u)])
                };
                adjacency
                    .entry(key)
                    .or_insert_with(|| (a_pos, b_pos, Vec::new()))
                    .2
                    .push(side);
            }
        }
        let mut keys: Vec<(PosKey, PosKey)> = adjacency.keys().copied().collect();
        keys.sort_unstable();
        let mut out = Vec::new();
        for key in keys {
            let (a_pos, b_pos, sides) = &adjacency[&key];
            let boundary = sides.len() == 1;
            let smooth = |a: &Side, b: &Side| a[1].dot(b[1]) > 0.999 && a[2].dot(b[2]) > 0.999;
            let sharp = sides.iter().enumerate().any(|(i, a)| {
                sides[i + 1..]
                    .iter()
                    .any(|b| a[0].dot(b[0]) < threshold && !smooth(a, b))
            });
            if boundary || sharp {
                out.push(a_pos.to_array());
                out.push(b_pos.to_array());
            }
        }
        out
    }

    /// Sweeps a circle along a 3D polyline with rounded bends and caps.
    pub fn tube(points: &[Vec3], params: &ferrous_core::sweep::TubeParams) -> Self {
        let mesh = ferrous_core::sweep::tube(points, params);
        // Caps come last and are flat: a negative turn leaves them without ribs.
        let caps = if params.caps {
            2 * (params.radial_segments as usize + 1)
        } else {
            0
        };
        let side = mesh.vertices.len().saturating_sub(caps);
        Self {
            vertices: mesh
                .vertices
                .iter()
                .enumerate()
                .map(|(index, v)| BimVertex {
                    position: v.position,
                    normal: v.normal,
                    sweep: if index < side { v.uv } else { [-1.0, 0.0] },
                })
                .collect(),
            indices: mesh.indices,
        }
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
            (0, 1),
            (1, 2),
            (2, 3),
            (3, 0),
            (4, 5),
            (5, 6),
            (6, 7),
            (7, 4),
            (0, 4),
            (1, 5),
            (2, 6),
            (3, 7),
        ];
        edges.iter().flat_map(|&(a, b)| [c[a], c[b]]).collect()
    }
}

/// Per-element GPU instance. The material is baked into `color`/`params` so a
/// single batch can mix materials and still draw in one instanced call.
///
/// Instances travel as per-instance vertex attributes (locations 2..9) so the
/// same path works on WebGPU and WebGL2, where storage buffers are absent.
#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
pub struct BimInstance {
    pub model: [[f32; 4]; 4],
    pub color: [f32; 4],
    /// x = metallic, y = roughness, z = emissive strength, w = reserved.
    pub params: [f32; 4],
    /// [id low, id high, flags, 1-based pick index].
    pub ids: [u32; 4],
    /// Procedural finish, see [`crate::scene::Finish`].
    pub finish: [f32; 4],
}

impl BimInstance {
    /// Vertex-buffer layout bound at buffer slot 1 with `step_mode` Instance.
    pub fn layout() -> wgpu::VertexBufferLayout<'static> {
        const ATTRS: [wgpu::VertexAttribute; 8] = [
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x4,
                offset: 0,
                shader_location: 2,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x4,
                offset: 16,
                shader_location: 3,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x4,
                offset: 32,
                shader_location: 4,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x4,
                offset: 48,
                shader_location: 5,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x4,
                offset: 64,
                shader_location: 6,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x4,
                offset: 80,
                shader_location: 7,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Uint32x4,
                offset: 96,
                shader_location: 8,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x4,
                offset: 112,
                shader_location: 9,
            },
        ];
        wgpu::VertexBufferLayout {
            array_stride: INSTANCE_SIZE as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &ATTRS,
        }
    }
}

pub const INSTANCE_SIZE: usize = std::mem::size_of::<BimInstance>();
/// Instance flag bits stored in `ids.z`.
pub const FLAG_VISIBLE: u32 = 1;
/// Transparent (`AlphaMode::Blend`) element: back-to-front, no depth write, no shadow/id.
pub const FLAG_BLEND: u32 = 2;
/// Alpha-tested (`AlphaMode::Mask`) element; cutoff is stored in `params.w`.
pub const FLAG_ALPHA_MASK: u32 = 4;
/// Element kept whole by the clip planes (it sticks out of the cut).
pub const FLAG_UNCLIPPED: u32 = 8;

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
        assert_eq!(m.extract_edges(15.0).len(), 24);
    }

    /// Una barra es redonda: solo se marcan los dos círculos de las puntas.
    #[test]
    fn a_tube_only_shows_the_rims_of_its_caps() {
        let params = ferrous_core::sweep::TubeParams {
            radius: 0.006,
            bend_radius: 0.0,
            radial_segments: 10,
            bend_segments: 4,
            caps: true,
        };
        let bar = BimMesh::tube(&[Vec3::ZERO, Vec3::Y], &params);
        let edges = bar.extract_edges(15.0);
        assert_eq!(edges.len(), 2 * 2 * 10);
        assert!(
            edges.chunks(2).all(|e| e[0][1] == e[1][1]),
            "ninguna línea a lo largo"
        );
    }

    #[test]
    fn instance_size_matches_wgsl_alignment() {
        assert_eq!(INSTANCE_SIZE, 128);
        assert_eq!(INSTANCE_SIZE % 16, 0);
    }
}
