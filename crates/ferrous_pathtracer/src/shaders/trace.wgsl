// One light path per pixel and per call, averaged with the previous ones.
@group(1) @binding(0) var prev_color: texture_2d<f32>;
@group(1) @binding(1) var prev_albedo: texture_2d<f32>;
@group(1) @binding(2) var prev_guide: texture_2d<f32>;

struct Sample { color: vec3<f32>, albedo: vec3<f32>, normal: vec3<f32>, depth: f32 };
struct Out { @location(0) color: vec4<f32>, @location(1) albedo: vec4<f32>, @location(2) guide: vec4<f32> };

const MAX_RADIANCE: f32 = 5.0;

fn sky(d: vec3<f32>) -> vec3<f32> {
    let base = mix(vec3<f32>(0.93, 0.96, 1.0), vec3<f32>(0.62, 0.74, 0.95), sqrt(max(d.z, 0.0)));
    let soft = pow(max(dot(d, vec3<f32>(-0.75, -0.15, 0.64)), 0.0), 6.0);
    return (base * frame.sky.x + vec3<f32>(1.0, 0.98, 0.95) * soft * frame.sky.y) * (1.0 - frame.sky.z * smoothstep(0.0, 0.5, -d.z));
}
fn basis(n: vec3<f32>) -> mat3x3<f32> {
    let a = select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), abs(n.x) > 0.6);
    let t = normalize(cross(n, a));
    return mat3x3<f32>(t, cross(n, t), n);
}
fn max3(v: vec3<f32>) -> f32 { return max(max(v.x, v.y), v.z); }
fn fresnel(f0: vec3<f32>, c: f32, rough: f32) -> vec3<f32> {
    return f0 + (1.0 - f0) * pow(1.0 - max(c, 0.0), 5.0) * (1.0 - rough * 0.7);
}

fn sunlight(s: Surface, f0: vec3<f32>, a: f32, n: vec3<f32>, ng: vec3<f32>, v: vec3<f32>, po: vec3<f32>) -> vec3<f32> {
    let r = frame.sun_dir.w * sqrt(rand());
    let ph = 2.0 * PI * rand();
    let l = normalize(basis(frame.sun_dir.xyz) * vec3<f32>(r * cos(ph), r * sin(ph), 1.0));
    let nl = dot(n, l);
    if (nl <= 0.0 || dot(ng, l) <= 0.0) { return vec3<f32>(0.0); }
    if (trace(po, l, true).id >= 0) { return vec3<f32>(0.0); }
    let h = normalize(l + v);
    let nh = max(dot(n, h), 1e-4);
    let nv = max(dot(n, v), 1e-3);
    let a2 = a * a;
    let dd = nh * nh * (a2 - 1.0) + 1.0;
    let k = a * 0.5;
    let spec = a2 / (PI * dd * dd) / (4.0 * (nl * (1.0 - k) + k) * (nv * (1.0 - k) + k));
    return (s.color * (1.0 - s.metal) / PI + fresnel(f0, dot(h, v), s.rough) * spec) * frame.sun_color.rgb * nl;
}

fn light_path(eye: vec3<f32>, dir: vec3<f32>) -> Sample {
    var o = eye;
    var d = dir;
    var th = vec3<f32>(1.0);
    footprint = 0.0;
    var out = Sample(vec3<f32>(0.0), vec3<f32>(1.0), vec3<f32>(0.0), 50.0);
    for (var b = 0u; b < frame.counts.y; b++) {
        let h = trace(o, d, false);
        if (h.id < 0) {
            if (b == 0u) { out.color = vec3<f32>(frame.sun_color.w); return out; }
            out.color += th * sky(d);
            break;
        }
        let p = o + d * h.t;
        // One pixel seen at this distance and angle.
        footprint = select(BOUNCE_FOOTPRINT, h.t * 2.0 * frame.eye.w / frame.right.w / max(-dot(h.n, d), 0.25), b == 0u);
        let s = surface(load_prim(u32(h.id)), h, p);
        let v = -d;
        var n = s.n;
        if (dot(n, v) < 0.02) { n = normalize(n + v * (0.03 - dot(n, v))); }
        if (b == 0u) { out.albedo = max(s.color, vec3<f32>(0.02)); out.normal = h.n; out.depth = h.t; }
        let f0 = mix(vec3<f32>(s.spec), s.color, s.metal);
        let a = max(s.rough * s.rough, 0.02);
        let po = p + h.n * 0.0004;
        out.color += th * sunlight(s, f0, a, n, h.n, v, po);
        let fv = fresnel(f0, dot(n, v), s.rough);
        var ps = clamp(max3(fv), 0.05, 0.8);
        if (s.metal > 0.5) { ps = 0.9; } else if (s.spec == 0.0) { ps = 0.0; }
        let pick = rand();
        let r1 = rand();
        let ph = 2.0 * PI * rand();
        if (pick < ps) {
            let ct = min(sqrt((1.0 - r1) / (1.0 + (a * a - 1.0) * r1)), 1.0);
            let st = sqrt(max(1.0 - ct * ct, 0.0));
            let hv = basis(n) * vec3<f32>(st * cos(ph), st * sin(ph), ct);
            let l = hv * (2.0 * dot(v, hv)) - v;
            if (dot(l, h.n) <= 0.0) { break; }
            let k = a * 0.5;
            let nl = max(dot(n, l), 1e-3);
            let nv = max(dot(n, v), 1e-3);
            let g = nl * nv / ((nl * (1.0 - k) + k) * (nv * (1.0 - k) + k));
            let w = g * max(dot(v, hv), 0.0) / (nv * max(dot(n, hv), 1e-3));
            th *= fv * (min(w, 2.0) / ps);
            d = normalize(l);
        } else {
            let r = sqrt(r1);
            d = normalize(basis(n) * vec3<f32>(r * cos(ph), r * sin(ph), sqrt(1.0 - r1)));
            if (dot(d, h.n) <= 0.0) { break; }
            th *= s.color * ((1.0 - s.metal) / (1.0 - ps));
        }
        o = po;
        if (b > 2u) {
            let q = min(max3(th), 0.95);
            if (rand() > q) { break; }
            th /= q;
        }
        if (max3(th) < 0.004) { break; }
    }
    let m = max3(out.color);
    // One invalid pixel would stay in the average and spread when cleaning.
    if (!(m >= 0.0 && m < 1e9)) { out.color = vec3<f32>(0.0); return out; }
    if (m > MAX_RADIANCE) { out.color *= MAX_RADIANCE / m; }
    return out;
}

@fragment
fn fs_trace(@builtin(position) pos: vec4<f32>) -> Out {
    let pixel = vec2<u32>(pos.xy);
    seed_rng(pixel, frame.counts.x);
    let jitter = vec2<f32>(rand(), rand());
    let ndc = (vec2<f32>(pixel) + jitter) / vec2<f32>(frame.right.w, frame.up.w) * 2.0 - 1.0;
    let d = normalize(frame.forward.xyz + frame.right.xyz * (ndc.x * frame.eye.w) - frame.up.xyz * (ndc.y * frame.eye.w * frame.forward.w));
    // Real lenses are not points: what is far from the focus softens a little.
    let r = frame.lens.x * sqrt(rand());
    let turn = 2.0 * PI * rand();
    let shift = frame.right.xyz * (r * cos(turn)) + frame.up.xyz * (r * sin(turn));
    let focus = d * (frame.lens.y / max(dot(d, frame.forward.xyz), 1e-3));
    let s = light_path(frame.eye.xyz + shift, normalize(focus - shift));
    let at = vec2<i32>(pixel);
    let k = 1.0 / f32(frame.counts.x + 1u);
    var o: Out;
    o.color = vec4<f32>(s.color, 1.0);
    o.albedo = vec4<f32>(s.albedo, 1.0);
    o.guide = vec4<f32>(s.normal, s.depth);
    if (frame.counts.x > 0u) {
        o.color = mix(textureLoad(prev_color, at, 0), o.color, k);
        o.albedo = mix(textureLoad(prev_albedo, at, 0), o.albedo, k);
        o.guide = mix(textureLoad(prev_guide, at, 0), o.guide, k);
    }
    return o;
}
