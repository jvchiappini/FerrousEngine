// BIM instanced mesh shader: PBR (shared BRDF/tone) directional light +
// hemisphere ambient, no textures. Instances arrive as per-instance vertex
// attributes (locations 2..8), so no storage buffers are needed.
// `fs_main` draws opaque/masked elements; `fs_blend` draws transparent ones.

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

struct ShadowData {
    light_view_proj: mat4x4<f32>,
    params: vec4<f32>,
};
@group(1) @binding(0) var<uniform> shadow: ShadowData;
@group(1) @binding(1) var shadow_sampler: sampler_comparison;
@group(1) @binding(2) var shadow_map: texture_depth_2d;

struct VsIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) model_0: vec4<f32>,
    @location(3) model_1: vec4<f32>,
    @location(4) model_2: vec4<f32>,
    @location(5) model_3: vec4<f32>,
    @location(6) color: vec4<f32>,
    @location(7) params: vec4<f32>,
    @location(8) ids: vec4<u32>,
};

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) color: vec4<f32>,
    @location(3) params: vec4<f32>,
    @location(4) @interpolate(flat) ids: vec2<u32>,
};

@vertex
fn vs_main(input: VsIn) -> VsOut {
    var out: VsOut;
    if ((input.ids.z & 1u) == 0u) {
        // Hidden element: push outside the clip volume.
        out.clip_pos = vec4<f32>(0.0, 0.0, 2.0, 1.0);
        out.world_pos = vec3<f32>(0.0);
        out.world_normal = vec3<f32>(0.0, 1.0, 0.0);
        out.color = vec4<f32>(0.0);
        out.params = vec4<f32>(0.0);
        out.ids = vec2<u32>(0u, 0u);
        return out;
    }
    let model = mat4x4<f32>(
        input.model_0,
        input.model_1,
        input.model_2,
        input.model_3,
    );
    let world = model * vec4<f32>(input.position, 1.0);
    let normal_mat = mat3x3<f32>(model[0].xyz, model[1].xyz, model[2].xyz);
    out.clip_pos = camera.view_proj * world;
    out.world_pos = world.xyz;
    out.world_normal = normalize(normal_mat * input.normal);
    out.color = input.color;
    out.params = input.params;
    out.ids = input.ids.xy;
    return out;
}

fn aces(x: vec3<f32>) -> vec3<f32> {
    let a = 2.51;
    let b = 0.03;
    let c = 2.43;
    let d = 0.59;
    let e = 0.14;
    return clamp((x * (a * x + b)) / (x * (c * x + d) + e), vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fs_main(input: VsOut) -> @location(0) vec4<f32> {
    let clip_count = u32(camera.params.w);
    for (var i: u32 = 0u; i < 8u; i = i + 1u) {
        if (i >= clip_count) {
            break;
        }
        let plane = camera.clip_planes[i];
        if (dot(plane.xyz, input.world_pos) - plane.w > 0.0) {
            discard;
        }
    }
    let n = normalize(input.world_normal);
    let l = normalize(camera.light_dir.xyz);
    let v = normalize(camera.eye.xyz - input.world_pos);
    let h = normalize(l + v);
    let albedo = input.color.rgb;
    let metallic = clamp(input.params.x, 0.0, 1.0);
    let roughness = clamp(input.params.y, 0.02, 1.0);
    let emissive = input.params.z;

    let n_dot_l = max(dot(n, l), 0.0);
    let n_dot_v = max(dot(n, v), 0.0001);
    let n_dot_h = max(dot(n, h), 0.0);
    let spec_power = mix(4.0, 256.0, pow(1.0 - roughness, 2.0));
    let f0 = mix(vec3<f32>(0.04), albedo, metallic);
    let spec = pow(n_dot_h, spec_power) * f0 * (1.0 - roughness * 0.75);
    let diffuse = albedo * (1.0 - metallic) * n_dot_l * camera.light_color.rgb / 3.14159265;
    let hemisphere = 0.55 + 0.45 * n.y;
    let ambient = camera.ambient.rgb * camera.ambient.a * albedo * hemisphere;
    let shadow_pos = shadow.light_view_proj * vec4<f32>(input.world_pos, 1.0);
    let shadow_ndc = shadow_pos.xyz / max(shadow_pos.w, 0.0001);
    let shadow_uv = vec2<f32>(shadow_ndc.x * 0.5 + 0.5, -shadow_ndc.y * 0.5 + 0.5);
    let shadow_in = shadow_uv.x >= 0.0 && shadow_uv.x <= 1.0 &&
        shadow_uv.y >= 0.0 && shadow_uv.y <= 1.0 &&
        shadow_ndc.z >= 0.0 && shadow_ndc.z <= 1.0;
    let texel = shadow.params.z;
    var pcf = 0.0;
    for (var oy: i32 = -1; oy <= 1; oy = oy + 1) {
        for (var ox: i32 = -1; ox <= 1; ox = ox + 1) {
            let off = vec2<f32>(f32(ox), f32(oy)) * texel;
            let sample_uv = clamp(shadow_uv + off, vec2<f32>(0.0), vec2<f32>(1.0));
            pcf += textureSampleCompare(
                shadow_map,
                shadow_sampler,
                sample_uv,
                shadow_ndc.z - shadow.params.y,
            );
        }
    }
    let shadow_on = shadow.params.x > 0.5 && shadow_in;
    let shadow_factor = select(1.0, pcf / 9.0, shadow_on);
    let direct = (diffuse + spec * n_dot_l * camera.light_color.rgb) * shadow_factor;
    var lit = ambient + direct + albedo * emissive;
    let is_selected = input.ids.x == camera.selection.x && input.ids.y == camera.selection.y;
    let is_hovered = input.ids.x == camera.selection.z && input.ids.y == camera.selection.w;
    if (is_selected) {
        lit = mix(lit, vec3<f32>(0.10, 0.35, 0.95), 0.55) + vec3<f32>(0.04, 0.10, 0.22);
    } else if (is_hovered) {
        lit = mix(lit, vec3<f32>(1.0, 0.60, 0.16), 0.45) + vec3<f32>(0.08, 0.04, 0.0);
    }
    let out_color = aces(lit);
    return vec4<f32>(out_color, input.color.a);
}
