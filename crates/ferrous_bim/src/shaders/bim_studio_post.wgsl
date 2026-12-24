// Realistic look, screen passes: adds one frame to the running average and
// blends the average over the page colour with the shared tone curve.

struct Post {
    /// Page colour (linear, shown as is).
    page: vec4<f32>,
    /// x = share of the average against the moving frame, y = exposure.
    params: vec4<f32>,
};
@group(0) @binding(0) var<uniform> post: Post;
@group(0) @binding(1) var frame_tex: texture_2d<f32>;
@group(0) @binding(2) var average_tex: texture_2d<f32>;

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let x = f32((index << 1u) & 2u);
    let y = f32(index & 2u);
    return vec4<f32>(x * 2.0 - 1.0, y * 2.0 - 1.0, 0.0, 1.0);
}

/// The blend constant (1/n) turns this copy into a running average.
@fragment
fn fs_add(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    // One stray highlight must not leave a bright dot behind.
    return clamp(textureLoad(frame_tex, vec2<i32>(frag.xy), 0), vec4<f32>(-8.0), vec4<f32>(8.0));
}

@fragment
fn fs_show(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let at = vec2<i32>(frag.xy);
    let color = mix(textureLoad(frame_tex, at, 0), textureLoad(average_tex, at, 0), post.params.x);
    let cover = clamp(color.a, 0.0, 1.0);
    let lit = aces_filmic(max(color.rgb, vec3<f32>(0.0)) / max(cover, 1e-4) * post.params.y);
    return vec4<f32>(mix(post.page.rgb, lit, cover), 1.0);
}
