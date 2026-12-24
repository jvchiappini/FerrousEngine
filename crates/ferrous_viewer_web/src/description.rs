//! Scene description JSON for the browser viewer.
//!
//! Units are metres. A description has a `version` (must be `1`), a list of
//! named PBR materials (linear RGB, metallic, roughness, opacity) and a list
//! of pieces. A piece is a box, a tube swept along a polyline, or a free
//! triangle mesh; the engine only knows these shapes, never building
//! semantics such as footings or bars. Every object rejects unknown fields.

use serde::Deserialize;

fn default_one() -> f32 {
    1.0
}
fn default_roughness() -> f32 {
    0.7
}
fn default_bend_radius() -> f32 {
    0.15
}
fn default_radial() -> u32 {
    16
}
fn default_bend_segments() -> u32 {
    8
}
fn default_true() -> bool {
    true
}

/// Top-level scene description.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Description {
    pub version: u32,
    pub materials: Vec<MaterialDesc>,
    pub pieces: Vec<PieceDesc>,
    #[serde(default)]
    pub section: Option<SectionDesc>,
}

/// PBR material; `color` is linear RGB in `0..=1`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialDesc {
    pub name: String,
    pub color: [f32; 3],
    #[serde(default)]
    pub metallic: f32,
    #[serde(default = "default_roughness")]
    pub roughness: f32,
    #[serde(default = "default_one")]
    pub opacity: f32,
    #[serde(default)]
    pub finish: FinishDesc,
}

/// Procedural finish, drawn only by the realistic look.
#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FinishDesc {
    pub grain_m: f32,
    pub mottling: f32,
    pub relief: f32,
    pub rib_pitch_m: f32,
}

/// Cut faces of the realistic look: matrix, stones and largest stone.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SectionDesc {
    pub color: [f32; 3],
    pub stone_color: [f32; 3],
    #[serde(default)]
    pub stone_m: f32,
}

/// One piece placed at `position` (metres) with optional quaternion `rotation`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PieceDesc {
    pub id: u64,
    pub layer: String,
    pub material: String,
    pub position: [f32; 3],
    #[serde(default = "default_rotation")]
    pub rotation: [f32; 4],
    pub shape: ShapeDesc,
}

fn default_rotation() -> [f32; 4] {
    [0.0, 0.0, 0.0, 1.0]
}

/// Shape variants, tagged by `kind`: `box`, `tube` or `mesh`.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ShapeDesc {
    /// Axis-aligned box before `rotation`; `size` is the full extent in metres.
    Box { size: [f32; 3] },
    /// Circle swept along `points` (local metres) with rounded bends and caps.
    Tube {
        points: Vec<[f32; 3]>,
        radius: f32,
        #[serde(default = "default_bend_radius")]
        bend_radius: f32,
        #[serde(default = "default_radial")]
        radial_segments: u32,
        #[serde(default = "default_bend_segments")]
        bend_segments: u32,
        #[serde(default = "default_true")]
        caps: bool,
    },
    /// Free triangle mesh; `normals` may be omitted to compute smooth normals.
    Mesh {
        vertices: Vec<[f32; 3]>,
        #[serde(default)]
        normals: Vec<[f32; 3]>,
        indices: Vec<u32>,
    },
}

/// Parses and validates a description, returning an error message with code.
pub fn parse(json: &str) -> Result<Description, String> {
    let description: Description =
        serde_json::from_str(json).map_err(|e| format!("INVALID_DESCRIPTION: {e}"))?;
    validate(&description)?;
    Ok(description)
}

fn finite3(v: [f32; 3]) -> bool {
    v.iter().all(|x| x.is_finite())
}

fn unit_range(v: f32) -> bool {
    v.is_finite() && (0.0..=1.0).contains(&v)
}

fn validate(description: &Description) -> Result<(), String> {
    if description.version != 1 {
        return Err(format!(
            "UNSUPPORTED_VERSION: expected 1, got {}",
            description.version
        ));
    }
    if description.materials.is_empty() {
        return Err("INVALID_DESCRIPTION: at least one material is required".into());
    }
    let mut names = std::collections::HashSet::new();
    for material in &description.materials {
        if material.name.trim().is_empty() || !names.insert(material.name.as_str()) {
            return Err("INVALID_DESCRIPTION: material names must be non-empty and unique".into());
        }
        if !finite3(material.color) || !material.color.iter().all(|c| unit_range(*c)) {
            return Err(format!(
                "INVALID_DESCRIPTION: material {} color must be finite in 0..=1",
                material.name
            ));
        }
        if !unit_range(material.metallic)
            || !unit_range(material.roughness)
            || !unit_range(material.opacity)
        {
            return Err(format!(
                "INVALID_DESCRIPTION: material {} metallic/roughness/opacity must be in 0..=1",
                material.name
            ));
        }
    }
    let finishes_ok = description.materials.iter().all(|m| {
        let f = m.finish;
        let lengths = [f.grain_m, f.rib_pitch_m];
        unit_range(f.mottling)
            && unit_range(f.relief)
            && lengths.iter().all(|v| v.is_finite() && *v >= 0.0)
    });
    let section_ok = description.section.is_none_or(|s| {
        s.color.iter().chain(&s.stone_color).all(|c| unit_range(*c))
            && s.stone_m.is_finite()
            && s.stone_m >= 0.0
    });
    if !finishes_ok || !section_ok {
        return Err("INVALID_DESCRIPTION: finish and section values out of range".into());
    }
    let mut ids = std::collections::HashSet::new();
    for piece in &description.pieces {
        if !ids.insert(piece.id) {
            return Err(format!(
                "INVALID_DESCRIPTION: duplicate piece id {}",
                piece.id
            ));
        }
        if piece.layer.trim().is_empty() {
            return Err(format!(
                "INVALID_DESCRIPTION: piece {} needs a layer",
                piece.id
            ));
        }
        if !names.contains(piece.material.as_str()) {
            return Err(format!(
                "INVALID_DESCRIPTION: piece {} uses unknown material {}",
                piece.id, piece.material
            ));
        }
        if !finite3(piece.position) || piece.rotation.iter().any(|x| !x.is_finite()) {
            return Err(format!(
                "INVALID_DESCRIPTION: piece {} has non-finite transform",
                piece.id
            ));
        }
        validate_rotation(piece)?;
        validate_shape(piece)?;
    }
    Ok(())
}

fn validate_rotation(piece: &PieceDesc) -> Result<(), String> {
    let norm = piece.rotation.iter().map(|x| x * x).sum::<f32>();
    if norm < 1e-8 {
        return Err(format!(
            "INVALID_DESCRIPTION: piece {} rotation is zero",
            piece.id
        ));
    }
    Ok(())
}

fn validate_shape(piece: &PieceDesc) -> Result<(), String> {
    match &piece.shape {
        ShapeDesc::Box { size } => {
            if !finite3(*size) || size.iter().any(|s| *s <= 0.0) {
                return Err(format!(
                    "INVALID_DESCRIPTION: piece {} box size must be positive",
                    piece.id
                ));
            }
        }
        ShapeDesc::Tube {
            points,
            radius,
            bend_radius,
            radial_segments,
            bend_segments,
            ..
        } => {
            if points.len() < 2 || points.iter().any(|p| !finite3(*p)) {
                return Err(format!(
                    "INVALID_DESCRIPTION: piece {} tube needs at least two finite points",
                    piece.id
                ));
            }
            if !radius.is_finite()
                || *radius <= 0.0
                || !bend_radius.is_finite()
                || *bend_radius < 0.0
            {
                return Err(format!(
                    "INVALID_DESCRIPTION: piece {} tube radius invalid",
                    piece.id
                ));
            }
            if *radial_segments < 3
                || *radial_segments > 128
                || *bend_segments < 1
                || *bend_segments > 64
            {
                return Err(format!(
                    "INVALID_DESCRIPTION: piece {} tube segments out of range",
                    piece.id
                ));
            }
        }
        ShapeDesc::Mesh {
            vertices,
            normals,
            indices,
        } => {
            if vertices.is_empty() || vertices.iter().any(|v| !finite3(*v)) {
                return Err(format!(
                    "INVALID_DESCRIPTION: piece {} mesh needs finite vertices",
                    piece.id
                ));
            }
            if !normals.is_empty()
                && (normals.len() != vertices.len() || normals.iter().any(|n| !finite3(*n)))
            {
                return Err(format!(
                    "INVALID_DESCRIPTION: piece {} mesh normals must match vertices",
                    piece.id
                ));
            }
            if indices.len() < 3
                || indices.len() % 3 != 0
                || indices.iter().any(|i| *i as usize >= vertices.len())
            {
                return Err(format!(
                    "INVALID_DESCRIPTION: piece {} mesh indices invalid",
                    piece.id
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINIMAL: &str = r#"{
        "version": 1,
        "materials": [{"name":"steel","color":[0.6,0.6,0.65],"metallic":0.8,"roughness":0.3,"opacity":1.0}],
        "pieces": [
            {"id":1,"layer":"shell","material":"steel","position":[0,0,0],
             "shape":{"kind":"box","size":[2,2,2]}},
            {"id":2,"layer":"bars","material":"steel","position":[0,1,0],
             "shape":{"kind":"tube","points":[[0,0,0],[1,0,0],[1,0,1]],"radius":0.05}},
            {"id":3,"layer":"meshes","material":"steel","position":[0,0,0],
             "shape":{"kind":"mesh","vertices":[[0,0,0],[1,0,0],[0,1,0]],"indices":[0,1,2]}}
        ]
    }"#;

    #[test]
    fn parses_all_three_shapes() {
        let d = parse(MINIMAL).expect("valid description");
        assert_eq!(d.pieces.len(), 3);
        assert!(matches!(d.pieces[0].shape, ShapeDesc::Box { .. }));
        assert!(matches!(d.pieces[1].shape, ShapeDesc::Tube { .. }));
        assert!(matches!(d.pieces[2].shape, ShapeDesc::Mesh { .. }));
    }

    #[test]
    fn rejects_unknown_fields_everywhere() {
        for case in [
            MINIMAL.replace("\"version\": 1,", "\"version\": 1, \"extra\": true,"),
            MINIMAL.replace("\"metallic\":0.8,", "\"metallic\":0.8, \"shiny\": true,"),
            MINIMAL.replace("\"layer\":\"shell\",", "\"layer\":\"shell\", \"note\": 1,"),
            MINIMAL.replace("\"kind\":\"box\",", "\"kind\":\"box\", \"bevel\": 1,"),
        ] {
            assert!(parse(&case).is_err());
        }
    }

    #[test]
    fn rejects_wrong_version_and_bad_references() {
        assert!(parse(&MINIMAL.replace("\"version\": 1", "\"version\": 2")).is_err());
        assert!(
            parse(&MINIMAL.replace("\"material\":\"steel\"", "\"material\":\"nope\"")).is_err()
        );
        assert!(parse(&MINIMAL.replace("\"id\":2", "\"id\":1")).is_err());
        assert!(parse(&MINIMAL.replace("\"indices\":[0,1,2]", "\"indices\":[0,1,9]")).is_err());
    }
}
