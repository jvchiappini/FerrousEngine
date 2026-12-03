// Per-pixel finishing passes for a Pure2D layer texture.
//
// One full-target triangle, one mode switch.  The pass reads the layer image
// (premultiplied, in the frame's blend space) and writes the transformed image
// with the same alpha.  Colour passes unpremultiply, decode to linear in the
// sRGB blend space, compute, then re-encode and premultiply; spatial passes
// (chromatic aberration, radial blur) sample the premultiplied image directly.
//
// Uniform layout (80 bytes, 16-byte aligned):
//   mode:     f32  pass id (see FinishingMode2d)
//   space:    f32  0 = linear, 1 = sRGB
//   seed:     f32  grain/noise seed as raw bits
//   reserved: f32
//   p0:       vec4<f32>
//   p1:       vec4<f32>
//   p2:       vec4<f32>
//   p3:       vec4<f32>
//
// Group 0:
//   binding 0  source texture
//   binding 1  source sampler
//   binding 2  finishing uniform
//   binding 3  4x256 Rgba16Float curve table (r=master, g=r, b=g, a=b)
//   binding 4  NxNxN Rgba16Float 3-D LUT

struct FinishingParams {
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
@group(0) @binding(2) var<uniform> params: FinishingParams;
@group(0) @binding(3) var curve_tex: texture_2d<f32>;
@group(0) @binding(4) var lut_tex: texture_3d<f32>;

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

fn f2d_srgb_to_linear(channel: f32) -> f32 {
    let c = clamp(channel, 0.0, 1.0);
    if (c <= 0.04045) {
        return c / 12.92;
    }
    return pow((c + 0.055) / 1.055, 2.4);
}

fn f2d_linear_to_srgb(channel: f32) -> f32 {
    let c = clamp(channel, 0.0, 1.0);
    if (c <= 0.0031308) {
        return c * 12.92;
    }
    return 1.055 * pow(c, 1.0 / 2.4) - 0.055;
}

fn f2d_encode(rgb: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(
        f2d_linear_to_srgb(rgb.r),
        f2d_linear_to_srgb(rgb.g),
        f2d_linear_to_srgb(rgb.b),
    );
}

// Decodes the stored premultiplied value to straight linear RGB.
fn f2d_to_linear(stored: vec4<f32>) -> vec3<f32> {
    let straight = stored.rgb / max(stored.a, 1e-6);
    if (params.space > 0.5) {
        return vec3<f32>(
            f2d_srgb_to_linear(straight.r),
            f2d_srgb_to_linear(straight.g),
            f2d_srgb_to_linear(straight.b),
        );
    }
    return straight;
}

// Re-encodes straight linear RGB and reapplies the alpha.
fn f2d_from_linear(rgb: vec3<f32>, alpha: f32) -> vec4<f32> {
    var out = rgb;
    if (params.space > 0.5) {
        out = f2d_encode(out);
    }
    return vec4<f32>(out * alpha, alpha);
}

// The pure integer hash, byte-identical to `ferrous_2d::render::grain_hash`.
fn finish_hash(x: u32, y: u32, seed: u32) -> u32 {
    var h = (x * 0x9E3779B1u) + (y * 0x85EBCA77u) + seed;
    h = h ^ (h >> 16u);
    h = h * 0x7FEB352Du;
    h = h ^ (h >> 15u);
    h = h * 0x846CA68Bu;
    h = h ^ (h >> 16u);
    return h;
}

fn finish_unit(x: u32, y: u32, seed: u32) -> f32 {
    return f32(finish_hash(x, y, seed) >> 8u) * (1.0 / 16777216.0);
}

fn curve_sample(x: f32, channel: u32) -> f32 {
    let t = clamp(x, 0.0, 1.0) * 255.0;
    let i0 = u32(floor(t));
    let i1 = min(i0 + 1u, 255u);
    let f = t - f32(i0);
    let c0 = textureLoad(curve_tex, vec2<i32>(i32(i0), 0), 0);
    let c1 = textureLoad(curve_tex, vec2<i32>(i32(i1), 0), 0);
    var a: f32 = 0.0;
    var b: f32 = 0.0;
    switch channel {
        case 0u: { a = c0.r; b = c1.r; }
        case 1u: { a = c0.g; b = c1.g; }
        case 2u: { a = c0.b; b = c1.b; }
        default: { a = c0.a; b = c1.a; }
    }
    return mix(a, b, f);
}

fn apply_channel_curve(c: f32, channel: u32) -> f32 {
    let master = curve_sample(c, 0u);
    return curve_sample(master, channel);
}

fn lut_load(coord: vec3<i32>, n: i32) -> vec3<f32> {
    let lo = vec3<i32>(0);
    let hi = vec3<i32>(n - 1);
    let c = clamp(coord, lo, hi);
    return textureLoad(lut_tex, c, 0).rgb;
}

fn lut_sample(rgb: vec3<f32>) -> vec3<f32> {
    var n = i32(params.p2.x + 0.5);
    if (n < 2) {
        n = 2;
    }
    let domain_min = params.p0.xyz;
    let domain_max = params.p1.xyz;
    let span = max(domain_max - domain_min, vec3<f32>(1e-6));
    let t = clamp((rgb - domain_min) / span, vec3<f32>(0.0), vec3<f32>(1.0));
    let f = t * f32(n - 1);
    let base = vec3<i32>(floor(f));
    let frac = f - vec3<f32>(f32(base.x), f32(base.y), f32(base.z));
    let b = base;
    let c000 = lut_load(b, n);
    let c100 = lut_load(b + vec3<i32>(1, 0, 0), n);
    let c010 = lut_load(b + vec3<i32>(0, 1, 0), n);
    let c001 = lut_load(b + vec3<i32>(0, 0, 1), n);
    let c110 = lut_load(b + vec3<i32>(1, 1, 0), n);
    let c101 = lut_load(b + vec3<i32>(1, 0, 1), n);
    let c011 = lut_load(b + vec3<i32>(0, 1, 1), n);
    let c111 = lut_load(b + vec3<i32>(1, 1, 1), n);

    // Tetrahedral interpolation, selecting the simplex by the ordering of the
    // fractional coordinates.
    if (frac.x > frac.y) {
        if (frac.y > frac.z) {
            return c000
                + frac.x * (c100 - c000)
                + frac.y * (c110 - c100)
                + frac.z * (c111 - c110);
        } else if (frac.x > frac.z) {
            return c000
                + frac.x * (c100 - c000)
                + frac.z * (c101 - c100)
                + frac.y * (c111 - c101);
        }
        return c000
            + frac.z * (c001 - c000)
            + frac.x * (c101 - c001)
            + frac.y * (c111 - c101);
    }
    if (frac.x > frac.z) {
        return c000
            + frac.y * (c010 - c000)
            + frac.x * (c110 - c010)
            + frac.z * (c111 - c110);
    } else if (frac.y > frac.z) {
        return c000
            + frac.y * (c010 - c000)
            + frac.z * (c011 - c010)
            + frac.x * (c111 - c011);
    }
    return c000
        + frac.z * (c001 - c000)
        + frac.y * (c011 - c001)
        + frac.x * (c111 - c011);
}

fn hue_rotate(rgb: vec3<f32>, degrees: f32) -> vec3<f32> {
    let angle = radians(degrees);
    let c = cos(angle);
    let s = sin(angle);
    let m = mat3x3<f32>(
        vec3<f32>(0.213 + 0.787 * c - 0.213 * s, 0.715 - 0.715 * c - 0.715 * s, 0.072 - 0.072 * c + 0.928 * s),
        vec3<f32>(0.213 - 0.213 * c + 0.143 * s, 0.715 + 0.285 * c + 0.140 * s, 0.072 - 0.072 * c - 0.283 * s),
        vec3<f32>(0.213 - 0.213 * c - 0.787 * s, 0.715 - 0.715 * c + 0.715 * s, 0.072 + 0.928 * c + 0.072 * s),
    );
    // The three literals above are the rows of the canonical hue-rotate
    // matrix; WGSL constructs matrices from columns, so transpose it back.
    return transpose(m) * rgb;
}

fn apply_levels(rgb: vec3<f32>) -> vec3<f32> {
    // p0.xyz = input black, p1.xyz = input white, p2.xyz = gamma,
    // p3.xyz = output black; output white rides in p0.w/p1.w/p2.w.
    let input_black = params.p0.xyz;
    let input_white = params.p1.xyz;
    let gamma = max(params.p2.xyz, vec3<f32>(1e-4));
    let output_black = params.p3.xyz;
    let output_white = vec3<f32>(params.p0.w, params.p1.w, params.p2.w);
    let span = max(input_white - input_black, vec3<f32>(1e-6));
    let t = clamp((rgb - input_black) / span, vec3<f32>(0.0), vec3<f32>(1.0));
    let curved = pow(t, vec3<f32>(1.0) / gamma);
    return output_black + curved * (output_white - output_black);
}

fn value_noise(p: vec2<f32>, seed: u32) -> f32 {
    let i = vec2<i32>(floor(p));
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let x0 = u32(i.x);
    let y0 = u32(i.y);
    let x1 = x0 + 1u;
    let y1 = y0 + 1u;
    let a = finish_unit(x0, y0, seed);
    let b = finish_unit(x1, y0, seed);
    let c = finish_unit(x0, y1, seed);
    let d = finish_unit(x1, y1, seed);
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let mode = u32(params.mode + 0.5);
    let source = textureSample(source_tex, source_sampler, in.uv);

    if (mode == 9u) {
        // Chromatic aberration: radial red/blue split, centre exact.
        let size = vec2<f32>(textureDimensions(source_tex));
        let centre = size * 0.5;
        let delta = in.clip_position.xy - centre;
        let max_distance = max(length(centre), 1e-6);
        let weight = length(delta) / max_distance;
        let offset = delta / max(length(delta), 1e-6) * (params.p0.x * params.p0.y * weight);
        let uv_r = (in.clip_position.xy + offset) / size;
        let uv_b = (in.clip_position.xy - offset) / size;
        let red = textureSample(source_tex, source_sampler, uv_r);
        let blue = textureSample(source_tex, source_sampler, uv_b);
        // The layer is premultiplied.  Unpremultiply the offset samples by
        // their own alpha, take only the red/blue of each, then premultiply
        // the result against the source coverage so rgb <= a still holds.
        let alpha = source.a;
        let source_rgb = source.rgb / max(alpha, 1e-6);
        let red_rgb = red.rgb / max(red.a, 1e-6);
        let blue_rgb = blue.rgb / max(blue.a, 1e-6);
        return vec4<f32>(
            vec3<f32>(red_rgb.r, source_rgb.g, blue_rgb.b) * alpha,
            alpha,
        );
    }
    if (mode == 10u) {
        // Fixed-sample zoom blur.  At the centre every sample is the same uv.
        let centre = params.p0.xy;
        let strength = clamp(params.p0.z, 0.0, 1.0);
        let delta = in.uv - centre;
        var sum = vec4<f32>(0.0);
        let samples = 12u;
        for (var i: u32 = 0u; i < samples; i = i + 1u) {
            let t = 1.0 - strength * (f32(i) / f32(samples - 1u));
            sum = sum + textureSample(source_tex, source_sampler, centre + delta * t);
        }
        return sum / f32(samples);
    }

    let alpha = source.a;
    var rgb = f2d_to_linear(source);

    switch mode {
        case 0u: {
            rgb = apply_levels(rgb);
        }
        case 1u: {
            rgb = vec3<f32>(
                apply_channel_curve(rgb.r, 1u),
                apply_channel_curve(rgb.g, 2u),
                apply_channel_curve(rgb.b, 3u),
            );
        }
        case 2u: {
            rgb = hue_rotate(rgb, params.p0.x);
            let luma = dot(rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
            rgb = mix(vec3<f32>(luma), rgb, max(params.p0.y, 0.0)) + vec3<f32>(params.p0.z);
        }
        case 3u: {
            rgb = rgb * exp2(params.p0.x);
        }
        case 4u: {
            let t = clamp((params.p0.x - 6500.0) / 6500.0, -1.0, 1.0);
            let tint = clamp(params.p0.y, -1.0, 1.0);
            rgb = rgb * vec3<f32>(
                1.0 + 0.35 * t + 0.05 * tint,
                1.0 - 0.10 * tint,
                1.0 - 0.35 * t + 0.05 * tint,
            );
        }
        case 5u: {
            let mapped = lut_sample(rgb);
            rgb = mix(rgb, mapped, clamp(params.p2.y, 0.0, 1.0));
        }
        case 6u: {
            let cell = max(params.p0.x, 1.0);
            let cell_pos = floor(in.clip_position.xy / cell);
            let seed = bitcast<u32>(params.seed);
            let n = finish_unit(u32(cell_pos.x), u32(cell_pos.y), seed) * 2.0 - 1.0;
            let luma = clamp(dot(rgb, vec3<f32>(0.2126, 0.7152, 0.0722)), 0.0, 1.0);
            let weight = 0.25 + 0.75 * luma;
            rgb = rgb + vec3<f32>(n * params.p0.y * weight);
        }
        case 7u: {
            let cell = max(params.p0.x, 1.0);
            let seed = bitcast<u32>(params.seed);
            let p = in.clip_position.xy / cell;
            if (params.p0.z > 0.5) {
                let n = value_noise(p, seed) * 2.0 - 1.0;
                rgb = rgb + vec3<f32>(n * params.p0.y);
            } else {
                rgb = rgb + vec3<f32>(
                    (value_noise(p, seed) * 2.0 - 1.0) * params.p0.y,
                    (value_noise(p, seed + 1u) * 2.0 - 1.0) * params.p0.y,
                    (value_noise(p, seed + 2u) * 2.0 - 1.0) * params.p0.y,
                );
            }
        }
        case 8u: {
            let size = vec2<f32>(textureDimensions(source_tex));
            let uv = in.clip_position.xy / max(size, vec2<f32>(1.0));
            let aspect = size.x / max(size.y, 1.0);
            let radial = length((uv - vec2<f32>(0.5)) * vec2<f32>(aspect, 1.0));
            let half_diagonal = 0.5 * length(vec2<f32>(aspect, 1.0));
            let d = radial / max(half_diagonal, 1e-6);
            let softness = max(params.p0.z, 1e-4);
            let edge = smoothstep(params.p0.y, params.p0.y + softness, d);
            let v = clamp(params.p0.x * edge, 0.0, 1.0);
            var tint = vec3<f32>(0.0);
            if (params.p0.w > 0.5) {
                tint = params.p1.xyz;
            }
            rgb = mix(rgb, rgb * tint, v);
        }
        default: {}
    }

    return f2d_from_linear(rgb, alpha);
}
