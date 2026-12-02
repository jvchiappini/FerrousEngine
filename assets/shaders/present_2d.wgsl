// Full-target present of the Pure2D root into the sRGB window/readback target.
//
// The root is always an `Rgba16Float` texture that holds premultiplied colour
// in the frame's blend space (see `BlendSpace2d`).  This pass is the only place
// the root reaches the 8-bit sRGB target:
//
//   linear space: write the root texels unchanged; the sRGB target encodes.
//   sRGB space:   the root already holds display-referred premultiplied values,
//                 so decode them with the exact piecewise sRGB EOTF and write
//                 linear; the sRGB target then encodes back to the same bytes.
//
// Decoding the *premultiplied* encoded value (rgb = s*a) and letting the
// target encode is exact: encode(decode(s*a)) == s*a, whereas scaling after
// decoding would change the coverage relationship.
//
// UVs map the full-screen triangle 1:1 onto the root (row 0 = top).

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@group(0) @binding(0) var source_tex: texture_2d<f32>;
@group(0) @binding(1) var source_sampler: sampler;

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32) -> VertexOutput {
    var positions: array<vec2<f32>, 3> = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    let p = positions[vertex_index];
    var out: VertexOutput;
    out.clip_position = vec4<f32>(p, 0.0, 1.0);
    out.uv = vec2<f32>((p.x + 1.0) * 0.5, (1.0 - p.y) * 0.5);
    return out;
}

// Exact piecewise sRGB decode of one display-referred channel.
fn p2d_srgb_to_linear(channel: f32) -> f32 {
    let c = clamp(channel, 0.0, 1.0);
    if (c <= 0.04045) {
        return c / 12.92;
    }
    return pow((c + 0.055) / 1.055, 2.4);
}

@fragment
fn fs_linear(in: VertexOutput) -> @location(0) vec4<f32> {
    return textureSample(source_tex, source_sampler, in.uv);
}

@fragment
fn fs_srgb(in: VertexOutput) -> @location(0) vec4<f32> {
    let colour = textureSample(source_tex, source_sampler, in.uv);
    return vec4<f32>(
        p2d_srgb_to_linear(colour.r),
        p2d_srgb_to_linear(colour.g),
        p2d_srgb_to_linear(colour.b),
        colour.a,
    );
}
