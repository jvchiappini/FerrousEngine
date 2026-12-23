//! JSON the page sends: shapes in metres, z up.

use ferrous_pathtracer::{Axis, Material, PathScene, RibbedSlab, View};
use glam::Vec3;
use serde::Deserialize;

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AxisName {
    X,
    Y,
}

impl From<AxisName> for Axis {
    fn from(a: AxisName) -> Self {
        match a {
            AxisName::X => Self::X,
            AxisName::Y => Self::Y,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaterialName {
    Wood { seed: f32, grain: AxisName },
    Pan,
    Steel,
    Concrete,
    Mortar,
}

impl From<MaterialName> for Material {
    fn from(m: MaterialName) -> Self {
        match m {
            MaterialName::Wood { seed, grain } => Self::Wood { seed, grain: grain.into() },
            MaterialName::Pan => Self::Pan,
            MaterialName::Steel => Self::Steel,
            MaterialName::Concrete => Self::Concrete,
            MaterialName::Mortar => Self::Mortar,
        }
    }
}

/// Shapes that are shown and hidden together.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Group {
    layer: u8,
    shapes: Vec<Shape>,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(tag = "shape", rename_all = "snake_case", deny_unknown_fields)]
pub enum Shape {
    Block { lo: [f32; 3], hi: [f32; 3], bevel: f32, material: MaterialName },
    Bar { start: [f32; 3], axis: AxisName, length: f32, diameter: f32 },
    Wire { a: [f32; 3], b: [f32; 3], diameter: f32 },
    RibbedSlab { length: f32, ribs: u32, rib_spacing: f32, rib_width: f32, rib_height: f32, total_height: f32, rib_cut: f32, top_cut: f32 },
    Floor { z: f32 },
}

pub fn scene(json: &str) -> Result<PathScene, String> {
    let groups: Vec<Group> = serde_json::from_str(json).map_err(|e| format!("scene: {e}"))?;
    let mut out = PathScene::new();
    for (layer, shape) in groups.into_iter().flat_map(|g| g.shapes.into_iter().map(move |s| (g.layer, s))) {
        out.on_layer(layer);
        match shape {
            Shape::Block { lo, hi, bevel, material } => out.block(lo.into(), hi.into(), bevel, material.into()),
            Shape::Bar { start, axis, length, diameter } => out.bar(start.into(), axis.into(), length, diameter),
            Shape::Wire { a, b, diameter } => out.wire(a.into(), b.into(), diameter),
            Shape::RibbedSlab { length, ribs, rib_spacing, rib_width, rib_height, total_height, rib_cut, top_cut } => {
                out.ribbed_slab(&RibbedSlab { length, ribs, rib_spacing, rib_width, rib_height, total_height, rib_cut, top_cut })
            }
            Shape::Floor { z } => out.floor(z),
        }
    }
    Ok(out)
}

pub fn view(eye: &[f32], target: &[f32], fov_x_degrees: f32) -> Result<View, String> {
    let point = |v: &[f32]| <[f32; 3]>::try_from(v).map(Vec3::from).map_err(|_| "a point needs 3 numbers".to_string());
    Ok(View { eye: point(eye)?, target: point(target)?, fov_x_degrees, lens_radius: 0.0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_shapes_and_rejects_what_it_does_not_know() {
        let json = r#"[{"layer":2,"shapes":[
            {"shape":"block","lo":[0,0,0],"hi":[1,0.1,0.02],"bevel":0.002,"material":{"wood":{"seed":0.4,"grain":"x"}}},
            {"shape":"bar","start":[0,0,0.03],"axis":"x","length":1.2,"diameter":0.016},
            {"shape":"floor","z":0}
        ]}]"#;
        assert_eq!(scene(json).unwrap().len(), 3);
        assert!(scene(r#"[{"layer":0,"shapes":[{"shape":"sphere"}]}]"#).is_err());
        assert!(scene(r#"[{"layer":0,"shapes":[{"shape":"floor","z":0,"color":"red"}]}]"#).is_err());
    }
}
