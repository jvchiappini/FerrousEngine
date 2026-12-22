// Filled section cap: full-screen triangle; the fragment reconstructs the
// world point on the current clip plane via inv_view_proj, checks that it is
// inside every other clip plane, and writes colour + frag_depth where the
// stencil buffer is non-zero (interior of cut solids).

struct Camera {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    eye: vec4<f32>,
    light_dir: vec4<f32>,
    light_color: vec4<f32>,
    ambient: vec4<f32>,
    params: vec4<f32>,
    selection: vec4<u32>,
    clip_planes: array<vec4<f32>, 8>,
};
@group(0) @binding(0) var<uniform> camera: Camera;

struct CapPlane {
    plane: vec4<f32>,
};
@group(0) @binding(1) var<uniform> cap_plane: CapPlane;

struct CapOut {
    @location(0) color: vec4<f32>,
    @builtin(frag_depth) depth: f32,
};

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32) -> @builtin(position) vec4<f32> {
    var corners = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    return vec4<f32>(corners[vertex_index], 0.0, 1.0);
}

@fragment
fn fs_main(@builtin(position) frag_pos: vec4<f32>) -> CapOut {
    var out: CapOut;
    let resolution = camera.params.xy;
    let ndc = vec2<f32>(
        frag_pos.x / resolution.x * 2.0 - 1.0,
        1.0 - frag_pos.y / resolution.y * 2.0,
    );
    let p0 = camera.inv_view_proj * vec4<f32>(ndc, 0.0, 1.0);
    let p1 = camera.inv_view_proj * vec4<f32>(ndc, 1.0, 1.0);
    let near = p0.xyz / p0.w;
    let far = p1.xyz / p1.w;
    let dir = normalize(far - near);
    let plane = cap_plane.plane;
    let denom = dot(plane.xyz, dir);
    if (abs(denom) < 1e-6) {
        discard;
    }
    let t = (plane.w - dot(plane.xyz, near)) / denom;
    if (t < 0.0) {
        discard;
    }
    let world = near + dir * t;
    let clip_count = u32(camera.params.w);
    for (var i: u32 = 0u; i < 8u; i = i + 1u) {
        if (i >= clip_count) {
            break;
        }
        let other = camera.clip_planes[i];
        if (dot(other.xyz, world) - other.w > 0.001) {
            discard;
        }
    }
    let clip = camera.view_proj * vec4<f32>(world, 1.0);
    if (clip.w <= 0.0) {
        discard;
    }
    let depth = clip.z / clip.w;
    if (depth < 0.0 || depth > 1.0) {
        discard;
    }
    // Warm section fill, slightly shaded so multiple cuts read clearly.
    let shade = 0.82 + 0.18 * abs(plane.y);
    out.color = vec4<f32>(0.66 * shade, 0.38 * shade, 0.22 * shade, 1.0);
    out.depth = depth;
    return out;
}
