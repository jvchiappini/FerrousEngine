// Realistic look. Every frame uses two shadowed lights: the sun, jittered
// inside its disc, and one direction of the surrounding sky/ground sphere.
// Averaging many frames converges to soft shadows and ambient occlusion
// without ray tracing, so it also runs on WebGL2. Output is linear,
// premultiplied by coverage; `bim_studio_post.wgsl` maps it to the screen.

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

struct Studio {
    sun_view_proj: mat4x4<f32>,
    sky_view_proj: mat4x4<f32>,
    /// xyz = towards the sun, w = normal offset of shadow lookups (m).
    sun_dir: vec4<f32>,
    sun_color: vec4<f32>,
    /// xyz = sampled sky direction, w = its weight.
    sky_dir: vec4<f32>,
    /// Radiance straight up, at the horizon and from the ground; `zenith.w`
    /// is the weight of the unshadowed fill used while the camera moves.
    zenith: vec4<f32>,
    /// w = light an open floor gets, to measure shadow against.
    horizon: vec4<f32>,
    ground: vec4<f32>,
    /// Centre x, height, centre z and radius of the floor disc.
    floor_disc: vec4<f32>,
    /// w = 1 when the floor only shows its shadow over a bright page.
    floor_color: vec4<f32>,
    /// Matrix colour and stone size (m) of cut faces.
    section: vec4<f32>,
    /// Stone colour of cut faces; w = shadow map texel.
    section_stone: vec4<f32>,
};
@group(1) @binding(0) var<uniform> studio: Studio;
@group(1) @binding(1) var shadow_sampler: sampler_comparison;
@group(1) @binding(2) var sun_map: texture_depth_2d;
@group(1) @binding(3) var sky_map: texture_depth_2d;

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
    @location(9) finish: vec4<f32>,
    @location(10) sweep: vec2<f32>,
};

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) color: vec4<f32>,
    @location(3) params: vec4<f32>,
    @location(4) @interpolate(flat) ids: vec4<u32>,
    @location(5) finish: vec4<f32>,
    /// x = half turn around the axis (0..1..0, seamless), y = metres along
    /// it, z = 1 on the swept side and 0 on caps and other shapes.
    @location(6) sweep: vec3<f32>,
};

@vertex
fn vs_main(input: VsIn) -> VsOut {
    var out: VsOut;
    let model = mat4x4<f32>(input.model_0, input.model_1, input.model_2, input.model_3);
    let world = model * vec4<f32>(input.position, 1.0);
    let normal_mat = mat3x3<f32>(model[0].xyz, model[1].xyz, model[2].xyz);
    out.clip_pos = camera.view_proj * world;
    if ((input.ids.z & 1u) == 0u) {
        out.clip_pos = vec4<f32>(0.0, 0.0, 2.0, 1.0);
    }
    out.world_pos = world.xyz;
    out.world_normal = normalize(normal_mat * input.normal);
    out.color = input.color;
    out.params = input.params;
    out.ids = input.ids;
    out.finish = input.finish;
    out.sweep = vec3<f32>(
        1.0 - abs(2.0 * input.sweep.x - 1.0),
        input.sweep.y,
        select(1.0, 0.0, input.sweep.x < 0.0),
    );
    return out;
}

fn hash3(cell: vec3<i32>, seed: u32) -> f32 {
    var h = bitcast<u32>(cell.x) * 374761393u + bitcast<u32>(cell.y) * 668265263u
        + bitcast<u32>(cell.z) * 2147483647u + seed * 1274126177u;
    h = (h ^ (h >> 13u)) * 1103515245u;
    h = h ^ (h >> 16u);
    return f32(h & 0xffffffu) / 16777215.0;
}

fn noise3(p: vec3<f32>, seed: u32) -> f32 {
    let base = floor(p);
    let c = vec3<i32>(base);
    let f = p - base;
    let u = f * f * (3.0 - 2.0 * f);
    let x00 = mix(hash3(c, seed), hash3(c + vec3<i32>(1, 0, 0), seed), u.x);
    let x10 = mix(hash3(c + vec3<i32>(0, 1, 0), seed), hash3(c + vec3<i32>(1, 1, 0), seed), u.x);
    let x01 = mix(hash3(c + vec3<i32>(0, 0, 1), seed), hash3(c + vec3<i32>(1, 0, 1), seed), u.x);
    let x11 = mix(hash3(c + vec3<i32>(0, 1, 1), seed), hash3(c + vec3<i32>(1, 1, 1), seed), u.x);
    return mix(mix(x00, x10, u.y), mix(x01, x11, u.y), u.z);
}

fn fbm(p: vec3<f32>, seed: u32) -> f32 {
    return noise3(p, seed) * 0.5 + noise3(p * 2.03, seed + 1u) * 0.27
        + noise3(p * 4.11, seed + 2u) * 0.15 + noise3(p * 8.3, seed + 3u) * 0.08;
}

/// Small open pores: 1 at the centre of a pore, 0 outside.
fn pore(p: vec3<f32>) -> f32 {
    let base = floor(p);
    let c = vec3<i32>(base);
    let chance = hash3(c, 11u);
    if (chance > 0.16) {
        return 0.0;
    }
    let centre = vec3<f32>(0.3) + 0.4 * vec3<f32>(hash3(c, 12u), hash3(c, 13u), hash3(c, 14u));
    let radius = 0.1 + 0.18 * hash3(c, 15u);
    return 1.0 - smoothstep(radius * 0.7, radius, length(p - base - centre));
}

struct Surface {
    albedo: vec3<f32>,
    normal: vec3<f32>,
    roughness: f32,
};

/// Fades a feature out before it gets smaller than two pixels.
fn seen(size: f32, pixel: f32) -> f32 {
    return clamp(size / max(pixel * 2.0, 1e-6) - 0.5, 0.0, 1.0);
}

/// Colour drift, pores and ribs. Must run before any discard: it uses
/// screen-space derivatives.
fn surface_of(input: VsOut) -> Surface {
    var s: Surface;
    let p = input.world_pos;
    let dx = dpdx(p);
    let dy = dpdy(p);
    let pixel = max(length(dx), length(dy));
    let n = normalize(input.world_normal);
    let grain = max(input.finish.x, 1e-4);
    let has_grain = select(0.0, 1.0, input.finish.x > 0.0);
    let relief = input.finish.z * has_grain;

    let stain = fbm(p / grain, 1u) - 0.5;
    let fine = noise3(p / (grain * 0.03), 7u) - 0.5;
    // Sand of the mortar: only seen from close by.
    let sand = (noise3(p / (grain * 0.007), 61u) - 0.5) * seen(grain * 0.007, pixel);
    let pit = max(
        pore(p / (grain * 0.11)) * seen(grain * 0.03, pixel),
        pore(p / (grain * 0.035) + vec3<f32>(7.3)) * seen(grain * 0.01, pixel) * 0.8,
    );
    let wash = fbm(vec3<f32>(p.x, p.y * 0.22, p.z) / (grain * 0.55), 51u) - 0.5;
    var tone = 1.0 + input.finish.y * has_grain * (stain * 1.5 + wash * 1.1 + fine * 0.35 * seen(grain * 0.03, pixel) + sand * 0.5);
    tone = tone * (1.0 - 0.55 * pit * input.finish.z);
    var height = relief * (stain * grain * 0.012 + fine * grain * 0.0025 * seen(grain * 0.03, pixel) + sand * grain * 0.0012 - pit * grain * 0.006);

    let pitch = max(input.finish.w, 1e-4);
    let has_ribs = select(0.0, 1.0, input.finish.w > 0.0) * input.sweep.z * seen(pitch * 0.5, pixel);
    let half_turn = input.sweep.x;
    let wave = abs(fract(input.sweep.y / pitch + half_turn * 0.9) - 0.5);
    let rib = (1.0 - smoothstep(0.10, 0.24, wave)) * smoothstep(0.03, 0.3, half_turn) * smoothstep(0.03, 0.3, 1.0 - half_turn);
    let seam = 1.0 - smoothstep(0.03, 0.09, min(half_turn, 1.0 - half_turn));
    let raised = max(rib, seam) * has_ribs;
    height = height + raised * pitch * 0.1;
    tone = tone * (1.0 + 0.22 * (raised - 0.35) * has_ribs);

    let r1 = cross(dy, n);
    let r2 = cross(n, dx);
    let det = dot(dx, r1);
    let slope = sign(det) * (dpdx(height) * r1 + dpdy(height) * r2);
    let bent = abs(det) * n - slope;
    s.normal = select(n, normalize(bent), dot(bent, bent) > 1e-24);
    // Never past the silhouette: a normal facing away would turn black.
    s.albedo = clamp(input.color.rgb * tone, vec3<f32>(0.0), vec3<f32>(1.0));
    s.roughness = clamp(input.params.y + input.finish.y * has_grain * stain * 0.5, 0.08, 1.0);
    return s;
}

fn environment(dir: vec3<f32>, blur: f32) -> vec3<f32> {
    let up = mix(studio.horizon.rgb, studio.zenith.rgb, smoothstep(0.0, 0.8, dir.y));
    let edge = 0.04 + blur * 0.6;
    return mix(studio.ground.rgb, up, smoothstep(-edge, edge, dir.y));
}

fn lit_by(map: texture_depth_2d, view_proj: mat4x4<f32>, p: vec3<f32>, spread: f32) -> f32 {
    let q = view_proj * vec4<f32>(p, 1.0);
    let uv = vec2<f32>(q.x * 0.5 + 0.5, 0.5 - q.y * 0.5);
    if (uv.x <= 0.0 || uv.x >= 1.0 || uv.y <= 0.0 || uv.y >= 1.0 || q.z >= 1.0) {
        return 1.0;
    }
    let step = studio.section_stone.w;
    var sum = 0.0;
    for (var i: i32 = 0; i < 4; i = i + 1) {
        let off = vec2<f32>(f32(i & 1) - 0.5, f32(i >> 1u) - 0.5) * step * spread;
        sum = sum + textureSampleCompareLevel(map, shadow_sampler, uv + off, q.z - 0.0004);
    }
    return sum * 0.25;
}

fn light_surface(p: vec3<f32>, face: vec3<f32>, s: Surface, metallic: f32) -> vec3<f32> {
    let n = s.normal;
    let v = normalize(camera.eye.xyz - p);
    let n_dot_v = max(dot(n, v), 0.02);
    let f0 = mix(vec3<f32>(0.04), s.albedo, metallic);
    let base = s.albedo * (1.0 - metallic);
    let away = p + face * studio.sun_dir.w;

    let l = studio.sun_dir.xyz;
    let n_dot_l = max(dot(n, l), 0.0) * select(0.0, 1.0, dot(face, l) > 0.0);
    let h = normalize(l + v);
    let fresnel = fresnel_schlick(max(dot(v, h), 0.0), f0);
    let spec = distribution_ggx(max(dot(n, h), 0.0), s.roughness)
        * geometry_smith(n_dot_v, n_dot_l, s.roughness) * fresnel
        / (4.0 * n_dot_v * n_dot_l + 0.001);
    let sun_seen = lit_by(sun_map, studio.sun_view_proj, away, 1.5);
    var out = (base * (1.0 - fresnel) / PI + spec) * studio.sun_color.rgb * n_dot_l * sun_seen;

    let d = studio.sky_dir.xyz;
    let n_dot_d = max(dot(n, d), 0.0) * select(0.0, 1.0, dot(face, d) > 0.0);
    let sky_seen = lit_by(sky_map, studio.sky_view_proj, away, 5.0);
    out = out + base * environment(d, 0.0) * studio.sky_dir.w * n_dot_d * sky_seen;

    let fill = studio.zenith.w;
    let around = environment(normalize(n + vec3<f32>(0.0, 0.0001, 0.0)), 1.0);
    out = out + base * around * fill * 0.55;
    // Reflections are not occluded, so they are kept low on rough surfaces.
    let gloss = fresnel_schlick(n_dot_v, f0) * mix(0.9, 0.35, s.roughness);
    return out + environment(reflect(-v, n), s.roughness) * gloss;
}

fn shade(input: VsOut) -> vec4<f32> {
    let s = surface_of(input);
    var lit = light_surface(input.world_pos, normalize(input.world_normal), s, input.params.x);
    lit = lit + s.albedo * input.params.z;
    if (input.ids.x == camera.selection.x && input.ids.y == camera.selection.y) {
        lit = mix(lit, vec3<f32>(0.10, 0.45, 1.10), 0.6) + vec3<f32>(0.05, 0.14, 0.30);
    }
    return vec4<f32>(lit, input.color.a);
}

@fragment
fn fs_main(input: VsOut) -> @location(0) vec4<f32> {
    let color = shade(input);
    if ((input.ids.z & 2u) != 0u || is_clipped(input.world_pos, input.ids.z)) {
        discard;
    }
    if ((input.ids.z & 4u) != 0u && input.color.a < input.params.w) {
        discard;
    }
    return vec4<f32>(color.rgb, 1.0);
}

@fragment
fn fs_blend(input: VsOut) -> @location(0) vec4<f32> {
    let color = shade(input);
    if ((input.ids.z & 2u) == 0u || is_clipped(input.world_pos, input.ids.z)) {
        discard;
    }
    return color;
}

struct FloorOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
};

@vertex
fn vs_floor(@builtin(vertex_index) index: u32) -> FloorOut {
    let corner = vec2<f32>(f32(index & 1u), f32((index >> 1u) & 1u)) * 2.0 - 1.0;
    var out: FloorOut;
    let disc = studio.floor_disc;
    out.world_pos = vec3<f32>(disc.x + corner.x * disc.w, disc.y, disc.z + corner.y * disc.w);
    out.clip_pos = camera.view_proj * vec4<f32>(out.world_pos, 1.0);
    return out;
}

/// A floor that melts into the page: only its shadow stays visible.
@fragment
fn fs_floor(input: FloorOut) -> @location(0) vec4<f32> {
    let up = vec3<f32>(0.0, 1.0, 0.0);
    let p = input.world_pos;
    var s: Surface;
    s.normal = up;
    s.roughness = 0.95;
    s.albedo = studio.floor_color.rgb * (0.94 + 0.12 * fbm(p * 2.5, 21u));
    if (studio.floor_color.w > 0.5) {
        s.albedo = vec3<f32>(1.0);
        let light = dot(light_surface(p, up, s, 0.0), vec3<f32>(0.2126, 0.7152, 0.0722));
        // May dip below zero in one frame: the average of many does not.
        let dark = (1.0 - light / studio.horizon.w) * 1.1;
        return vec4<f32>(vec3<f32>(0.012, 0.013, 0.018) * dark, dark);
    }
    let away = length(p.xz - studio.floor_disc.xz) / studio.floor_disc.w;
    let fade = 1.0 - smoothstep(0.0, 1.0, away);
    let cover = fade * fade;
    return vec4<f32>(light_surface(p, up, s, 0.0) * cover, cover);
}

struct CapPlane {
    plane: vec4<f32>,
};
@group(2) @binding(0) var<uniform> cap_plane: CapPlane;

struct CapOut {
    @location(0) color: vec4<f32>,
    @builtin(frag_depth) depth: f32,
};

@vertex
fn vs_cap(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let x = f32((index << 1u) & 2u);
    let y = f32(index & 2u);
    return vec4<f32>(x * 2.0 - 1.0, y * 2.0 - 1.0, 0.0, 1.0);
}

/// Cut face: stones of several sizes set in the matrix.
fn section_color(p: vec3<f32>) -> vec3<f32> {
    let size = studio.section.w;
    let matrix = studio.section.rgb * (0.86 + 0.28 * fbm(p / (size * 0.6), 31u));
    if (size <= 0.0) {
        return studio.section.rgb;
    }
    let q = p / size;
    let base = vec3<i32>(floor(q));
    var color = matrix;
    var closest = 0.0;
    for (var i: i32 = 0; i < 27; i = i + 1) {
        let cell = base + vec3<i32>(i % 3 - 1, (i / 3) % 3 - 1, i / 9 - 1);
        let centre = vec3<f32>(cell) + 0.25 + 0.5 * vec3<f32>(hash3(cell, 41u), hash3(cell, 42u), hash3(cell, 43u));
        let radius = 0.2 + 0.34 * hash3(cell, 44u);
        let d = q - centre;
        let bumpy = length(d) + 0.34 * (noise3(q * 2.3 + vec3<f32>(cell) * 7.0, 45u) - 0.5)
            + 0.08 * (noise3(q * 9.0, 48u) - 0.5);
        let inside = 1.0 - smoothstep(radius * 0.94, radius, bumpy);
        if (inside > closest) {
            closest = inside;
            let warm = mix(vec3<f32>(0.9, 0.95, 1.02), vec3<f32>(1.12, 1.0, 0.88), hash3(cell, 46u));
            color = mix(matrix, studio.section_stone.rgb * warm * (0.65 + 0.7 * hash3(cell, 47u)) * (0.85 + 0.3 * noise3(q * 7.0, 49u)), inside);
        }
    }
    return color;
}

@fragment
fn fs_cap(@builtin(position) frag: vec4<f32>) -> CapOut {
    var out: CapOut;
    let ndc = vec2<f32>(
        frag.x / camera.params.x * 2.0 - 1.0,
        1.0 - frag.y / camera.params.y * 2.0,
    );
    let a = camera.inv_view_proj * vec4<f32>(ndc, 0.0, 1.0);
    let b = camera.inv_view_proj * vec4<f32>(ndc, 1.0, 1.0);
    let near = a.xyz / a.w;
    let dir = normalize(b.xyz / b.w - near);
    let plane = cap_plane.plane;
    let denom = dot(plane.xyz, dir);
    if (abs(denom) < 1e-6) {
        discard;
    }
    let t = (plane.w - dot(plane.xyz, near)) / denom;
    let world = near + dir * t;
    let reach = studio.floor_disc.w;
    if (t < 0.0 || abs(world.x - studio.floor_disc.x) > reach || abs(world.z - studio.floor_disc.z) > reach) {
        discard;
    }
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
    let depth = clip.z / clip.w;
    if (clip.w <= 0.0 || depth < 0.0 || depth > 1.0) {
        discard;
    }
    var s: Surface;
    s.normal = plane.xyz;
    s.roughness = 0.9;
    s.albedo = section_color(world);
    out.color = vec4<f32>(light_surface(world, plane.xyz, s, 0.0), 1.0);
    out.depth = depth;
    return out;
}
