// ID pass: renders each visible element's 1-based pick index packed into the
// four bytes of an Rgba8Unorm target (works on WebGPU and WebGL2). The pick
// index maps back to the element id through `BimScene`. Instances arrive as
// per-instance vertex attributes, so the pass needs no storage buffers.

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

fn pack_pick(pick: u32) -> vec4<f32> {
    return vec4<f32>(
        f32(pick & 255u) / 255.0,
        f32((pick >> 8u) & 255u) / 255.0,
        f32((pick >> 16u) & 255u) / 255.0,
        f32((pick >> 24u) & 255u) / 255.0,
    );
}

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) @interpolate(flat) pick: u32,
    @location(2) @interpolate(flat) flags: u32,
    @location(3) alpha: f32,
    @location(4) cutoff: f32,
};

@vertex
fn vs_main(input: VsIn) -> VsOut {
    var out: VsOut;
    out.pick = input.ids.w;
    out.flags = input.ids.z;
    out.alpha = input.color.a;
    out.cutoff = input.params.w;
    if ((input.ids.z & 1u) == 0u || (input.ids.z & 2u) != 0u) {
        out.clip_pos = vec4<f32>(0.0, 0.0, 2.0, 1.0);
        out.world_pos = vec3<f32>(0.0);
        out.pick = 0u;
        return out;
    }
    let model = mat4x4<f32>(
        input.model_0,
        input.model_1,
        input.model_2,
        input.model_3,
    );
    let world = model * vec4<f32>(input.position, 1.0);
    out.clip_pos = camera.view_proj * world;
    out.world_pos = world.xyz;
    return out;
}

@fragment
fn fs_main(input: VsOut) -> @location(0) vec4<f32> {
    let clip_count = u32(camera.params.w);
    for (var i: u32 = 0u; i < 8u; i = i + 1u) {
        if (i >= clip_count) {
            break;
        }
        let plane = camera.clip_planes[i];
        if ((input.flags & 8u) == 0u && dot(plane.xyz, input.world_pos) - plane.w > 0.0) {
            discard;
        }
    }
    if ((input.flags & 4u) != 0u && input.alpha < input.cutoff) {
        discard;
    }
    return pack_pick(input.pick);
}
