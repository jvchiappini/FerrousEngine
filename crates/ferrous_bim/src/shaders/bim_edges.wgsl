// Constant-pixel-width edges: every sharp mesh edge is expanded in screen
// space into a quad of `camera.params.z` pixels, independent of depth. The
// quad is nudged toward the camera in clip space to avoid z-fighting; the
// pipeline uses depth test LessEqual without depth writes.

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

struct Instance {
    model: mat4x4<f32>,
    color: vec4<f32>,
    params: vec4<f32>,
    ids: vec4<u32>,
};
@group(1) @binding(0) var<storage, read> instances: array<Instance>;

struct Edge {
    a: vec4<f32>,
    b: vec4<f32>,
};
@group(2) @binding(0) var<storage, read> edges: array<Edge>;

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) @interpolate(flat) ids: vec2<u32>,
};

fn hidden(out_color: vec4<f32>, ids: vec2<u32>) -> VsOut {
    var out: VsOut;
    out.clip_pos = vec4<f32>(0.0, 0.0, 2.0, 1.0);
    out.color = out_color;
    out.ids = ids;
    return out;
}

@vertex
fn vs_main(
    @builtin(vertex_index) vertex_index: u32,
    @builtin(instance_index) instance_index: u32,
) -> VsOut {
    let inst = instances[instance_index];
    let edge_count = arrayLength(&edges);
    if ((inst.ids.z & 1u) == 0u || edge_count == 0u) {
        return hidden(inst.color, inst.ids.xy);
    }
    let edge_index = vertex_index / 6u;
    if (edge_index >= edge_count) {
        return hidden(inst.color, inst.ids.xy);
    }
    let edge = edges[edge_index];
    var world_a = (inst.model * vec4<f32>(edge.a.xyz, 1.0)).xyz;
    var world_b = (inst.model * vec4<f32>(edge.b.xyz, 1.0)).xyz;
    let clip_count = u32(camera.params.w);
    for (var i: u32 = 0u; i < 8u; i = i + 1u) {
        if (i >= clip_count) {
            break;
        }
        let plane = camera.clip_planes[i];
        let da = dot(plane.xyz, world_a) - plane.w;
        let db = dot(plane.xyz, world_b) - plane.w;
        if (da > 0.0 && db > 0.0) {
            return hidden(inst.color, inst.ids.xy);
        } else if (da > 0.0) {
            let t = da / (da - db);
            world_a = mix(world_a, world_b, t);
        } else if (db > 0.0) {
            let t = db / (db - da);
            world_b = mix(world_b, world_a, t);
        }
    }
    var clip_a = camera.view_proj * vec4<f32>(world_a, 1.0);
    var clip_b = camera.view_proj * vec4<f32>(world_b, 1.0);
    let eps = 0.001;
    if (clip_a.w < eps && clip_b.w < eps) {
        return hidden(inst.color, inst.ids.xy);
    }
    if (clip_a.w < eps) {
        let t = (eps - clip_a.w) / (clip_b.w - clip_a.w);
        clip_a = mix(clip_a, clip_b, t);
    }
    if (clip_b.w < eps) {
        let t = (eps - clip_b.w) / (clip_a.w - clip_b.w);
        clip_b = mix(clip_b, clip_a, t);
    }
    let resolution = camera.params.xy;
    let ndc_a = clip_a.xy / clip_a.w;
    let ndc_b = clip_b.xy / clip_b.w;
    let px_a = ndc_a * resolution * 0.5;
    let px_b = ndc_b * resolution * 0.5;
    var dir = px_b - px_a;
    let len = length(dir);
    if (len < 1e-4) {
        dir = vec2<f32>(1.0, 0.0);
    } else {
        dir = dir / len;
    }
    let perp = vec2<f32>(-dir.y, dir.x);
    let half_width = max(camera.params.z, 1.0) * 0.5;
    let offset_ndc = perp * half_width * 2.0 / resolution;
    var corner = vertex_index % 6u;
    if (corner == 3u) {
        corner = 2u;
    } else if (corner == 4u) {
        corner = 3u;
    } else if (corner == 5u) {
        corner = 0u;
    }
    var corner_ndc: vec2<f32>;
    var clip_out: vec4<f32>;
    if (corner == 0u) {
        corner_ndc = ndc_a + offset_ndc;
        clip_out = clip_a;
    } else if (corner == 1u) {
        corner_ndc = ndc_a - offset_ndc;
        clip_out = clip_a;
    } else if (corner == 2u) {
        corner_ndc = ndc_b - offset_ndc;
        clip_out = clip_b;
    } else {
        corner_ndc = ndc_b + offset_ndc;
        clip_out = clip_b;
    }
    clip_out = vec4<f32>(corner_ndc * clip_out.w, clip_out.z, clip_out.w);
    // Pull the line slightly toward the camera so it wins over the mesh face.
    clip_out.z = clip_out.z - 0.0008 * clip_out.w;
    var out: VsOut;
    out.clip_pos = clip_out;
    out.color = inst.color;
    out.ids = inst.ids.xy;
    return out;
}

@fragment
fn fs_main(input: VsOut) -> @location(0) vec4<f32> {
    let is_selected = input.ids.x == camera.selection.x && input.ids.y == camera.selection.y;
    let is_hovered = input.ids.x == camera.selection.z && input.ids.y == camera.selection.w;
    if (is_selected) {
        return vec4<f32>(0.35, 0.75, 1.0, 1.0);
    }
    if (is_hovered) {
        return vec4<f32>(1.0, 0.65, 0.18, 1.0);
    }
    let dark = mix(input.color.rgb * 0.22, vec3<f32>(0.015, 0.018, 0.022), 0.35);
    return vec4<f32>(dark, 1.0);
}
