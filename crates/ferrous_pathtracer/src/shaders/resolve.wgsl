// From the noisy average to the final picture: split the material colour from
// the light, clean only the light, put the colour back and grade it.
struct Resolve { step: i32, strength: f32, exposure: f32, encode_srgb: f32 };
@group(0) @binding(0) var<uniform> params: Resolve;
@group(0) @binding(1) var source: texture_2d<f32>;
@group(0) @binding(2) var albedo_tex: texture_2d<f32>;
@group(0) @binding(3) var guide_tex: texture_2d<f32>;

@vertex
fn vs_full(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}
fn light_at(p: vec2<i32>) -> vec3<f32> {
    return textureLoad(source, p, 0).rgb / max(textureLoad(albedo_tex, p, 0).rgb, vec3<f32>(0.02));
}
fn max3(v: vec3<f32>) -> f32 { return max(max(v.x, v.y), v.z); }

// Removes lone sparks: nothing may shine more than its brightest neighbours.
@fragment
fn fs_split(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let at = vec2<i32>(pos.xy);
    let size = vec2<i32>(textureDimensions(source)) - 1;
    let c = light_at(at);
    var top = vec3<f32>(0.0); // three brightest neighbours
    for (var i = 0; i < 9; i++) {
        if (i == 4) { continue; }
        let m = max3(light_at(clamp(at + vec2<i32>(i % 3 - 1, i / 3 - 1), vec2<i32>(0), size)));
        if (m > top.x) { top = vec3<f32>(m, top.xy); } else if (m > top.y) { top = vec3<f32>(top.x, m, top.y); } else if (m > top.z) { top.z = m; }
    }
    let m = max3(c);
    return vec4<f32>(c * select(1.0, top.z / m, m > top.z * 1.15), 1.0);
}

@fragment
fn fs_clean(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let at = vec2<i32>(pos.xy);
    let size = vec2<i32>(textureDimensions(source)) - 1;
    let c = textureLoad(source, at, 0).rgb;
    let g = textureLoad(guide_tex, at, 0);
    let sigma = max(params.strength / f32(params.step), 1e-4);
    var sum = vec3<f32>(0.0);
    var weight = 0.0;
    let kernel = vec3<f32>(0.375, 0.25, 0.0625);
    for (var i = 0; i < 25; i++) {
        let o = vec2<i32>(i % 5 - 2, i / 5 - 2);
        let q = at + o * params.step;
        if (any(q < vec2<i32>(0)) || any(q > size)) { continue; }
        let c2 = textureLoad(source, q, 0).rgb;
        let g2 = textureLoad(guide_tex, q, 0);
        let w = kernel[abs(o.x)] * kernel[abs(o.y)]
            * exp(-distance(g.xyz, g2.xyz) * 14.0 - abs(g.w - g2.w) * 22.0 / f32(params.step) - distance(c, c2) / sigma);
        sum += c2 * w;
        weight += w;
    }
    return vec4<f32>(sum / max(weight, 1e-9), 1.0);
}

@fragment
fn fs_grade(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let at = vec2<i32>(pos.xy);
    let x = textureLoad(source, at, 0).rgb * max(textureLoad(albedo_tex, at, 0).rgb, vec3<f32>(0.02)) * params.exposure;
    let c = clamp(x * (2.51 * x + 0.03) / (x * (2.43 * x + 0.59) + 0.14), vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(select(c, pow(c, vec3<f32>(1.0 / 2.2)), params.encode_srgb > 0.5), 1.0);
}
