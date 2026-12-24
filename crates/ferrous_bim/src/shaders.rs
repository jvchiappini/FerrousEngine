//! WGSL sources used by the BIM renderer.
//!
//! Exposed so tests can validate every shader against the WGSL front end and
//! translate it to GLSL ES 3.00 for WebGL2.

pub const BIM_MESH: &str = concat!(
    include_str!("../../../assets/shaders/lighting_common.wgsl"),
    include_str!("shaders/bim_mesh.wgsl")
);
pub const BIM_EDGES: &str = include_str!("shaders/bim_edges.wgsl");
pub const BIM_ID: &str = include_str!("shaders/bim_id.wgsl");
pub const BIM_SHADOW: &str = include_str!("shaders/bim_shadow.wgsl");
pub const BIM_CAP: &str = include_str!("shaders/bim_cap.wgsl");

/// Every shader module used by `ferrous_bim`.
pub fn shader_sources() -> [(&'static str, &'static str); 5] {
    [
        ("bim_mesh", BIM_MESH),
        ("bim_edges", BIM_EDGES),
        ("bim_id", BIM_ID),
        ("bim_shadow", BIM_SHADOW),
        ("bim_cap", BIM_CAP),
    ]
}
