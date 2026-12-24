//! Turns a validated [`Description`] into a `ferrous_bim` scene plus the layer
//! bookkeeping the viewer needs to hide, fade and select pieces.
//!
//! Shapes stay generic: boxes use the built-in unit cube, tubes and free
//! meshes become custom meshes. Each element owns one material slot so a
//! layer opacity change never affects another layer sharing the same material.

use std::collections::HashMap;

use ferrous_bim::geometry::{BimMesh, BimVertex};
use ferrous_bim::scene::{BimMaterial, BimScene, Finish};
use ferrous_bim::transform::LocalOrigin;
use ferrous_core::scene::AlphaMode;
use ferrous_core::sweep::TubeParams;
use glam::{Quat, Vec3};

use crate::description::{Description, MaterialDesc, PieceDesc, ShapeDesc};

/// Visibility and opacity state of one named layer.
#[derive(Debug, Clone)]
pub struct LayerInfo {
    pub name: String,
    pub opacity: f32,
    pub elements: Vec<u64>,
}

/// Per-element material state used when a layer opacity changes.
#[derive(Debug, Clone)]
pub struct ElementInfo {
    pub material_slot: u32,
    pub base: BimMaterial,
}

/// Scene and metadata built from one description.
pub struct BuiltScene {
    pub scene: BimScene,
    pub layers: Vec<LayerInfo>,
    pub elements: HashMap<u64, ElementInfo>,
}

pub fn build(description: &Description) -> Result<BuiltScene, String> {
    let mut scene = BimScene::new(LocalOrigin::default());
    let materials: HashMap<&str, &MaterialDesc> = description
        .materials
        .iter()
        .map(|m| (m.name.as_str(), m))
        .collect();
    let mut layers: Vec<LayerInfo> = Vec::new();
    let mut layer_index: HashMap<String, usize> = HashMap::new();
    let mut elements = HashMap::new();

    for piece in &description.pieces {
        let material = materials[piece.material.as_str()];
        let base = base_material(material);
        let (mesh_id, scale) = shape_mesh(&mut scene, piece)?;
        let rotation = rotation_of(piece.rotation);
        let slot = scene.add_material(base.clone());
        let position = [
            piece.position[0] as f64,
            piece.position[1] as f64,
            piece.position[2] as f64,
        ];
        scene
            .add_element(piece.id, mesh_id, position, scale, rotation, slot)
            .map_err(|e| format!("INVALID_DESCRIPTION: {e}"))?;
        let index = match layer_index.get(&piece.layer) {
            Some(&index) => index,
            None => {
                let index = layers.len();
                layer_index.insert(piece.layer.clone(), index);
                layers.push(LayerInfo {
                    name: piece.layer.clone(),
                    opacity: 1.0,
                    elements: Vec::new(),
                });
                index
            }
        };
        layers[index].elements.push(piece.id);
        elements.insert(
            piece.id,
            ElementInfo {
                material_slot: slot,
                base,
            },
        );
    }
    Ok(BuiltScene {
        scene,
        layers,
        elements,
    })
}

fn shape_mesh(scene: &mut BimScene, piece: &PieceDesc) -> Result<(u32, Vec3), String> {
    match &piece.shape {
        ShapeDesc::Box { size } => Ok((0, Vec3::from_array(*size) * 0.5)),
        ShapeDesc::Tube {
            points,
            radius,
            bend_radius,
            radial_segments,
            bend_segments,
            caps,
        } => {
            let points: Vec<Vec3> = points.iter().map(|p| Vec3::from_array(*p)).collect();
            let params = TubeParams {
                radius: *radius,
                bend_radius: *bend_radius,
                radial_segments: *radial_segments,
                bend_segments: *bend_segments,
                caps: *caps,
            };
            Ok((scene.add_mesh(BimMesh::tube(&points, &params)), Vec3::ONE))
        }
        ShapeDesc::Mesh {
            vertices,
            normals,
            indices,
        } => {
            let mesh = free_mesh(vertices, normals, indices);
            Ok((scene.add_mesh(mesh), Vec3::ONE))
        }
    }
}

fn free_mesh(vertices: &[[f32; 3]], normals: &[[f32; 3]], indices: &[u32]) -> BimMesh {
    let normals: Vec<[f32; 3]> = if normals.is_empty() {
        smooth_normals(vertices, indices)
    } else {
        normals.to_vec()
    };
    BimMesh {
        vertices: vertices
            .iter()
            .zip(normals.iter())
            .map(|(position, normal)| BimVertex {
                position: *position,
                normal: *normal,
                sweep: [-1.0, 0.0],
            })
            .collect(),
        indices: indices.to_vec(),
    }
}

fn smooth_normals(vertices: &[[f32; 3]], indices: &[u32]) -> Vec<[f32; 3]> {
    let mut sums = vec![Vec3::ZERO; vertices.len()];
    for tri in indices.chunks_exact(3) {
        let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        let pa = Vec3::from_array(vertices[a]);
        let pb = Vec3::from_array(vertices[b]);
        let pc = Vec3::from_array(vertices[c]);
        let face = (pb - pa).cross(pc - pa);
        sums[a] += face;
        sums[b] += face;
        sums[c] += face;
    }
    sums.into_iter()
        .map(|n| {
            let n = n.normalize_or_zero();
            if n == Vec3::ZERO {
                [0.0, 1.0, 0.0]
            } else {
                n.to_array()
            }
        })
        .collect()
}

fn rotation_of(q: [f32; 4]) -> Quat {
    Quat::from_xyzw(q[0], q[1], q[2], q[3]).normalize()
}

fn base_material(material: &MaterialDesc) -> BimMaterial {
    let opacity = material.opacity;
    BimMaterial {
        base_color: [
            material.color[0],
            material.color[1],
            material.color[2],
            opacity,
        ],
        metallic: material.metallic,
        roughness: material.roughness,
        emissive: 0.0,
        alpha_mode: alpha_mode(opacity),
        finish: Finish {
            grain_m: material.finish.grain_m,
            mottling: material.finish.mottling,
            relief: material.finish.relief,
            rib_pitch_m: material.finish.rib_pitch_m,
        },
    }
}

fn alpha_mode(opacity: f32) -> AlphaMode {
    if opacity < 1.0 - 1e-4 {
        AlphaMode::Blend
    } else {
        AlphaMode::Opaque
    }
}

/// Applies a layer's opacity to every element it owns (multiplied with the
/// material's own opacity) and switches between opaque and blended modes.
pub fn apply_layer_opacity(
    scene: &mut BimScene,
    layers: &[LayerInfo],
    elements: &HashMap<u64, ElementInfo>,
    layer: usize,
) {
    let opacity = layers[layer].opacity;
    for id in &layers[layer].elements {
        let Some(info) = elements.get(id) else {
            continue;
        };
        let mut material = info.base.clone();
        let alpha = info.base.base_color[3] * opacity;
        material.base_color[3] = alpha;
        material.alpha_mode = alpha_mode(alpha);
        scene.set_material(info.material_slot, material);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::description::parse;

    const SCENE: &str = r#"{
        "version": 1,
        "materials": [
            {"name":"glass","color":[0.5,0.7,1.0],"metallic":0.0,"roughness":0.2,"opacity":0.3},
            {"name":"steel","color":[0.6,0.6,0.65],"metallic":0.8,"roughness":0.3,"opacity":1.0}
        ],
        "pieces": [
            {"id":1,"layer":"shell","material":"glass","position":[0,0,0],
             "shape":{"kind":"box","size":[4,4,4]}},
            {"id":2,"layer":"bars","material":"steel","position":[0,0,0],
             "shape":{"kind":"tube","points":[[-1,0,-1],[1,0,-1],[1,0,1]],"radius":0.05}},
            {"id":3,"layer":"bars","material":"steel","position":[0,0,0],
             "shape":{"kind":"mesh","vertices":[[0,0,0],[1,0,0],[0,1,0]],"indices":[0,1,2]}}
        ]
    }"#;

    #[test]
    fn builds_layers_and_generic_shapes() {
        let built = build(&parse(SCENE).unwrap()).unwrap();
        assert_eq!(built.scene.element_count(), 3);
        assert_eq!(built.layers.len(), 2);
        assert_eq!(built.layers[0].name, "shell");
        assert_eq!(built.layers[1].elements, vec![2, 3]);
        assert_eq!(built.scene.mesh_count(), 3);
        let (min, max) = built.scene.local_bounds().unwrap();
        assert!(min.x <= -1.0 && max.y >= 1.0);
    }

    #[test]
    fn layer_opacity_multiplies_base_opacity_and_blends() {
        let mut built = build(&parse(SCENE).unwrap()).unwrap();
        let shell = 0usize;
        built.layers[shell].opacity = 0.5;
        apply_layer_opacity(&mut built.scene, &built.layers, &built.elements, shell);
        let slot = built.elements[&1].material_slot;
        let material = built.scene.material(slot).unwrap();
        assert!((material.base_color[3] - 0.15).abs() < 1e-6);
        assert_eq!(material.alpha_mode, AlphaMode::Blend);
    }

    #[test]
    fn computed_normals_are_unit_length() {
        let mesh = free_mesh(
            &[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            &[],
            &[0, 1, 2],
        );
        for v in mesh.vertices {
            let len = Vec3::from_array(v.normal).length();
            assert!((len - 1.0).abs() < 1e-5);
        }
    }
}
