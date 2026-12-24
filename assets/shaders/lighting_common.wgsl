// Shared physically based BRDF and tone mapping formulas.
// Prepended (by Rust `concat!`) to `pbr.wgsl`, `instanced.wgsl`,
// `bim_mesh.wgsl` and `post.wgsl` so every raster path uses one formula.
const PI: f32 = 3.14159265359;

fn distribution_ggx(NdotH: f32, roughness: f32) -> f32 {
    let a = roughness * roughness;
    let a2 = a * a;
    let denom = (NdotH * NdotH) * (a2 - 1.0) + 1.0;
    return a2 / (PI * denom * denom + 0.0001);
}

// Geometry term for direct lighting: k = (roughness+1)² / 8
fn geometry_schlick_ggx_direct(NdotV: f32, roughness: f32) -> f32 {
    let r = roughness + 1.0;
    let k = (r * r) / 8.0;
    return NdotV / (NdotV * (1.0 - k) + k + 0.0001);
}

// Geometry term for IBL/ambient: k = roughness² / 2
fn geometry_schlick_ggx_ibl(NdotV: f32, roughness: f32) -> f32 {
    let a = roughness * roughness;
    let k = a / 2.0;
    return NdotV / (NdotV * (1.0 - k) + k + 0.0001);
}

// Smith geometry for direct lighting
fn geometry_smith(NdotV: f32, NdotL: f32, roughness: f32) -> f32 {
    let ggx1 = geometry_schlick_ggx_direct(NdotV, roughness);
    let ggx2 = geometry_schlick_ggx_direct(NdotL, roughness);
    return ggx1 * ggx2;
}

// Smith geometry for ambient/IBL
fn geometry_smith_ibl(NdotV: f32, roughness: f32) -> f32 {
    return geometry_schlick_ggx_ibl(NdotV, roughness);
}

fn fresnel_schlick(cosTheta: f32, F0: vec3<f32>) -> vec3<f32> {
    return F0 + (1.0 - F0) * pow(clamp(1.0 - cosTheta, 0.0, 1.0), 5.0);
}

// Physical inverse-square falloff with smooth cutoff at the light radius.
// Formula: saturate(1 - (d/r)^4)^2 / (d^2 + 1)
// The + 1 in the denominator prevents the singularity at d=0.
fn point_attenuation(dist: f32, radius: f32) -> f32 {
    let d_over_r = dist / radius;
    let numerator = saturate(1.0 - d_over_r * d_over_r * d_over_r * d_over_r);
    return (numerator * numerator) / (dist * dist + 1.0);
}

// ACES filmic tone mapping shared by post-processing and the BIM view.
fn aces_filmic(x: vec3<f32>) -> vec3<f32> {
    let a = 2.51;
    let b = 0.03;
    let c = 2.43;
    let d = 0.59;
    let e = 0.14;
    return saturate((x * (a * x + b)) / (x * (c * x + d) + e));
}
