// Displacement: samples the layer at an offset taken from another layer's
// red/green channels.
//
// `map_tex` is the finished texture of a layer already pushed this frame.  Its
// `(r, g)` in `0.0..=1.0` becomes `(2r - 1, 2g - 1) * amount * scale` pixels.
// Sampling uses the shared clamp-to-edge sampler, so offsets at the border
// clamp instead of wrapping.
//
// Uniform layout matches the finishing shader (80 bytes).  Only `p0` is used:
//   p0.x = amount (pixels), p0.y = x scale, p0.z = y scale.
// `space` is accepted for parity; displacement does not perform colour maths.

struct DisplacementParams {
    mode: f32,
    space: f32,
    seed: f32,
    reserved: f32,
    p0: vec4<f32>,
    p1: vec4<f32>,
    p2: vec4<f32>,
    p3: vec4<f32>,
};

@group(0) @binding(0) var source_tex: texture_2d<f32>;
@group(0) @binding(1) var source_sampler: sampler;
@group(0) @binding(2) var<uniform> params: DisplacementParams;
@group(0) @binding(3) var map_tex: texture_2d<f32>;

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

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

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let size = max(vec2<f32>(textureDimensions(source_tex)), vec2<f32>(1.0));
    let map = textureSample(map_tex, source_sampler, in.uv);
    let direction = (map.rg - vec2<f32>(0.5)) * 2.0;
    let offset = direction * params.p0.x * vec2<f32>(params.p0.y, params.p0.z);
    let uv = in.uv + offset / size;
    return textureSample(source_tex, source_sampler, uv);
}
