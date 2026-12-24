use crate::geometry::{compute_tangents, Mesh, Vertex};
use crate::resources::buffer;
use glam::Vec3;

pub use ferrous_core::sweep::TubeParams;

/// Sweeps a circle along a 3D polyline (rounded corners, caps, configurable
/// segments). See [`ferrous_core::sweep::tube`] for the shared generator.
pub fn tube(device: &wgpu::Device, points: &[Vec3], params: &TubeParams) -> Mesh {
    let data = ferrous_core::sweep::tube(points, params);
    if data.vertices.is_empty() || data.indices.is_empty() {
        return Mesh::empty(device);
    }
    let mut vertices: Vec<Vertex> = data
        .vertices
        .iter()
        .map(|v| {
            let mut vert = Vertex::new(v.position, v.normal, v.uv);
            vert.color = [1.0, 1.0, 1.0, 1.0];
            vert
        })
        .collect();
    compute_tangents(&mut vertices, &data.indices);
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for v in &data.vertices {
        let p = Vec3::from_array(v.position);
        min = min.min(p);
        max = max.max(p);
    }
    let (index_buffer, index_format) = if vertices.len() <= u16::MAX as usize {
        let idx: Vec<u16> = data.indices.iter().map(|&i| i as u16).collect();
        (
            buffer::create_index(device, "Tube IB", &idx),
            wgpu::IndexFormat::Uint16,
        )
    } else {
        (
            buffer::create_index(device, "Tube IB", &data.indices),
            wgpu::IndexFormat::Uint32,
        )
    };
    Mesh {
        vertex_buffer: buffer::create_vertex(device, "Tube VB", &vertices),
        index_buffer,
        index_count: data.indices.len() as u32,
        vertex_count: vertices.len() as u32,
        index_format,
        aabb: crate::scene::culling::Aabb::new(min, max),
    }
}
