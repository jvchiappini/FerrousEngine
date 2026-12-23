// Shared uniforms, random numbers and noise. Texture-only bindings (no storage
// buffers) so the same shader runs on WebGPU and on WebGL2.
struct Frame {
    eye: vec4<f32>,        // xyz, tan(fov/2)
    forward: vec4<f32>,    // xyz, aspect (height / width)
    right: vec4<f32>,      // xyz, width in pixels
    up: vec4<f32>,         // xyz, height in pixels
    sun_dir: vec4<f32>,    // xyz (unit), angular radius
    sun_color: vec4<f32>,  // rgb, background level
    sky: vec4<f32>,        // sky level, softbox level, light from below, unused
    lens: vec4<f32>,       // lens radius, distance in focus, unused
    counts: vec4<u32>,     // sample index, max bounces, node count, primitive base texel
};
@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var scene_tex: texture_2d<f32>;

const SCENE_WIDTH: u32 = 1024u;
const PI: f32 = 3.14159265;

fn texel(i: u32) -> vec4<f32> {
    return textureLoad(scene_tex, vec2<i32>(i32(i % SCENE_WIDTH), i32(i / SCENE_WIDTH)), 0);
}

var<private> rng: u32;
fn rand() -> f32 {
    rng = rng * 747796405u + 2891336453u;
    let w = ((rng >> ((rng >> 28u) + 4u)) ^ rng) * 277803737u;
    return f32(((w >> 22u) ^ w) >> 8u) / 16777216.0;
}
fn seed_rng(pixel: vec2<u32>, sample: u32) {
    var h = (pixel.x * 0x8da6b343u) ^ (pixel.y * 0xd8163841u) ^ (sample * 0xcb1ab31fu);
    h = (h ^ (h >> 15u)) * 0x2c1b3c6du;
    h = (h ^ (h >> 12u)) * 0x297a2d39u;
    rng = h ^ (h >> 15u);
}

fn hash3(x: i32, y: i32, z: i32) -> f32 {
    var h = (bitcast<u32>(x) * 0x8da6b343u) ^ (bitcast<u32>(y) * 0xd8163841u) ^ (bitcast<u32>(z) * 0xcb1ab31fu);
    h = (h ^ (h >> 15u)) * 0x2c1b3c6du;
    h = (h ^ (h >> 12u)) * 0x297a2d39u;
    h = h ^ (h >> 15u);
    return f32(h >> 8u) / 16777216.0;
}

fn noise(p: vec3<f32>) -> f32 {
    let i = floor(p);
    let q = p - i;
    let f = q * q * (3.0 - 2.0 * q);
    let c = vec3<i32>(i);
    let a = mix(vec2<f32>(hash3(c.x, c.y, c.z), hash3(c.x, c.y, c.z + 1)),
                vec2<f32>(hash3(c.x + 1, c.y, c.z), hash3(c.x + 1, c.y, c.z + 1)), f.x);
    let b = mix(vec2<f32>(hash3(c.x, c.y + 1, c.z), hash3(c.x, c.y + 1, c.z + 1)),
                vec2<f32>(hash3(c.x + 1, c.y + 1, c.z), hash3(c.x + 1, c.y + 1, c.z + 1)), f.x);
    let r = mix(a, b, f.y);
    return mix(r.x, r.y, f.z) * 2.0 - 1.0;
}

// Size in metres of what one ray covers. Detail finer than this would average
// out, so it is not computed: far pieces and bounced light cost much less.
var<private> footprint: f32;
const BOUNCE_FOOTPRINT: f32 = 0.03;

// Noise of `scale` cycles per metre, faded out when it is finer than the ray.
fn detail(p: vec3<f32>, scale: f32) -> f32 {
    let k = footprint * scale;
    if (k >= 1.0) { return 0.0; }
    return noise(p) * (1.0 - smoothstep(0.5, 1.0, k));
}

// `scale` is how many cycles per metre the first octave of `p` has.
fn fbm(p: vec3<f32>, octaves: i32, scale: f32) -> f32 {
    var amp = 0.5;
    var sum = 0.0;
    var q = p;
    var k = footprint * scale;
    for (var i = 0; i < octaves; i++) {
        if (k >= 1.0) { break; }
        k *= 2.03;
        sum += amp * noise(q);
        q = q * 2.03 + vec3<f32>(7.1, 3.7, 1.3);
        amp *= 0.5;
    }
    return sum;
}

// Cellular stones: distance to the cell border and the identity of the stone.
fn stones(p: vec3<f32>) -> vec2<f32> {
    let i = vec3<i32>(floor(p));
    var a = 9.0;
    var b = 9.0;
    var id = 0.0;
    for (var n = 0; n < 27; n++) {
        let c = i + vec3<i32>(n % 3 - 1, (n / 3) % 3 - 1, n / 9 - 1);
        let q = vec3<f32>(c) + vec3<f32>(hash3(c.x, c.y, c.z), hash3(c.x + 91, c.y, c.z), hash3(c.x, c.y + 57, c.z));
        let d = distance(q, p);
        if (d < a) {
            b = a;
            a = d;
            id = hash3(c.x, c.y, c.z + 33);
        } else if (d < b) {
            b = d;
        }
    }
    return vec2<f32>(b - a, id);
}

@vertex
fn vs_full(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}
