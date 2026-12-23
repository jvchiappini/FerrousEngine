// Procedural materials. Everything is computed from the position, so the detail
// never runs out of pixels and no image has to be downloaded.
const WOOD: u32 = 0u;
const PAN: u32 = 1u;
const STEEL: u32 = 2u;
const WIRE_STEEL: u32 = 3u;
const CONCRETE: u32 = 4u;
const MORTAR: u32 = 5u;
const FLOOR: u32 = 6u;
const FRACTURE: u32 = 7u;

struct Surface { color: vec3<f32>, rough: f32, metal: f32, n: vec3<f32>, spec: f32 };

fn height(kind: u32, p: vec3<f32>, seed: f32, axis: f32) -> f32 {
    switch (kind) {
        case WOOD: {
            let uv = select(vec2<f32>(p.x, p.y + p.z), vec2<f32>(p.y, p.x + p.z), axis > 0.5);
            return 0.6 * noise(vec3<f32>(uv.x * 26.0, uv.y * 900.0, seed)) + 0.8 * noise(vec3<f32>(uv.x * 6.0, uv.y * 150.0, seed));
        }
        case PAN: { return noise(p * 700.0); }
        case STEEL: { return noise(p * 1300.0); }
        case FRACTURE: { return 0.5 * noise(p * 260.0) + 0.3 * noise(p * 620.0); }
        default: { return 0.6 * noise(p * 420.0) + 1.6 * noise(p * 60.0); }
    }
}
fn bump(n: vec3<f32>, p: vec3<f32>, e: f32, amp: f32, kind: u32, seed: f32, axis: f32) -> vec3<f32> {
    if (footprint > e * 3.0) { return n; }
    let b = height(kind, p, seed, axis);
    let g = vec3<f32>(height(kind, p + vec3<f32>(e, 0.0, 0.0), seed, axis) - b,
                      height(kind, p + vec3<f32>(0.0, e, 0.0), seed, axis) - b,
                      height(kind, p + vec3<f32>(0.0, 0.0, e), seed, axis) - b) * (amp / e);
    return normalize(n - (g - n * dot(g, n)));
}

const RING: f32 = 0.0052; // growth ring width, metres

fn wood(p: vec3<f32>, prim: Prim, n: vec3<f32>) -> Surface {
    if (footprint > RING * 3.0) {
        let k = i32(prim.seed * 97.0 * 31.0);
        return Surface(vec3<f32>(0.51, 0.345, 0.195) * (0.86 + 0.26 * hash3(k, 1, 1)), 0.6, 0.0, n, 0.035);
    }
    let along_y = prim.axis > 0.5;
    let q = p - (prim.a + prim.b) * 0.5;
    let e = prim.b - prim.a;
    let u = select(q.x, q.y, along_y);
    var v = select(q.y, q.x, along_y);
    var w = q.z;
    let wide = select(e.y, e.x, along_y);
    if (wide < e.z) { let k = v; v = w; w = k; }
    let half = max(wide, e.z) * 0.5;
    let s = prim.seed * 97.0;
    var dv = 0.012 * noise(vec3<f32>(u * 1.3, v * 3.0, s)) + 0.003 * noise(vec3<f32>(u * 6.0, v * 16.0, s + 4.0));
    var dw = 0.05 * noise(vec3<f32>(u * 0.75, s, 2.0)) + 0.03 * (prim.seed - 0.5) * u;
    var knot = 0.0;
    var kr = 0.0;
    let ks = i32(s * 13.0);
    for (var i = 0; i < 3; i++) {
        let x = u - (hash3(ks, i, 5) - 0.5) * 2.6;
        let y = v - (hash3(ks, i, 9) - 0.5) * 1.5 * half;
        let d = sqrt(x * x * 0.5625 + y * y) / (0.008 + 0.010 * hash3(ks, i, 2));
        let g = exp(-d * d * 0.16);
        dw -= 0.030 * g;
        dv += 0.010 * g * sign(y) * (1.0 - exp(-abs(y) / 0.004));
        let k = 1.0 - smoothstep(0.8, 1.12, d + 0.12 * noise(vec3<f32>(x * 220.0, y * 220.0, s)));
        if (k > knot) { knot = k; kr = d; }
    }
    let r = length(vec2<f32>(v + dv + (prim.seed - 0.5) * 0.05, w + 0.035 + dw));
    let f = fract(r / RING + 0.5 * noise(vec3<f32>(r * 90.0, u * 0.6, s)));
    let late = smoothstep(0.35, 0.88, f) * (1.0 - smoothstep(0.93, 1.0, f));
    let fib = detail(vec3<f32>(u * 26.0, v * 1500.0, w * 1500.0 + s), 1500.0);
    let fib2 = detail(vec3<f32>(u * 9.0, v * 420.0, w * 420.0 + s), 420.0);
    let pore = smoothstep(0.45, 0.8, detail(vec3<f32>(u * 60.0, v * 2300.0, s), 2300.0));
    let id = i32(s * 31.0);
    let warm = hash3(id, 2, 1);
    let early = mix(vec3<f32>(0.66, 0.45, 0.25), vec3<f32>(0.60, 0.42, 0.26), warm);
    let dark = mix(vec3<f32>(0.40, 0.205, 0.078), vec3<f32>(0.36, 0.20, 0.095), warm);
    var c = mix(early, dark, late * 0.78) * (0.86 + 0.26 * hash3(id, 1, 1)) * (1.0 + 0.13 * fib + 0.10 * fib2) * (1.0 - 0.22 * pore);
    c = mix(c, mix(vec3<f32>(0.20, 0.085, 0.030), vec3<f32>(0.30, 0.14, 0.055), 0.5 + 0.5 * sin(kr * 14.0)), knot * 0.92);
    // Site wear: damp stains and dried grout.
    let damp = smoothstep(0.02, 0.42, fbm(vec3<f32>(p.x * 3.1 + s, p.y * 3.1, p.z * 4.0), 4, 4.0));
    c = mix(c, c * vec3<f32>(0.72, 0.70, 0.68), damp * 0.55);
    let grout = smoothstep(0.24, 0.50, fbm(p * 9.0 + vec3<f32>(s, 0.0, 0.0), 6, 9.0)) * smoothstep(-0.25, 0.35, detail(p * 95.0, 95.0) + 0.6 * detail(p * 260.0, 260.0));
    c = mix(c, vec3<f32>(0.47, 0.455, 0.43), grout * 0.38);
    // Saw marks across the board and grime gathered along its edges.
    let saw = detail(vec3<f32>(u * 260.0 + 2.0 * noise(vec3<f32>(v * 9.0, s, 0.0)), v * 7.0, s), 260.0);
    c *= 1.0 + 0.05 * saw;
    c *= 1.0 - 0.38 * smoothstep(half - 0.007, half, abs(v) + 0.002 * detail(p * 170.0, 170.0));
    if (abs(select(n.x, n.y, along_y)) > 0.7) {
        c = mix(early, dark, smoothstep(0.4, 0.9, fract(r / RING))) * 0.74 * (1.0 + 0.1 * detail(p * 900.0, 900.0));
    }
    return Surface(c, 0.62 - 0.1 * late, 0.0, bump(n, p, 0.00045, 0.00013, WOOD, s, prim.axis), 0.035);
}

fn stone_color(id: f32) -> vec3<f32> {
    let k = i32(id * 5.0);
    if (k == 0) { return vec3<f32>(0.30, 0.285, 0.27); }
    if (k == 1) { return vec3<f32>(0.46, 0.42, 0.36); }
    if (k == 2) { return vec3<f32>(0.20, 0.20, 0.21); }
    if (k == 3) { return vec3<f32>(0.40, 0.31, 0.24); }
    return vec3<f32>(0.52, 0.50, 0.47);
}
fn fracture(p: vec3<f32>, n: vec3<f32>) -> Surface {
    if (footprint > 0.016) { return Surface(vec3<f32>(0.37, 0.35, 0.33), 0.8, 0.0, n, 0.04); }
    let big = stones(p * 62.0 + 0.35 * noise(p * 90.0));
    let small = stones(p * 210.0);
    let paste = vec3<f32>(0.34, 0.33, 0.315) * (1.0 + 0.22 * detail(p * 420.0, 420.0));
    let kb = select(0.0, smoothstep(0.10, 0.17, big.x), big.y < 0.66);
    let ks = select(0.0, smoothstep(0.12, 0.22, small.x), small.y < 0.4);
    let st = stone_color(big.y) * (0.88 + 0.25 * fbm(p * 130.0, 3, 130.0));
    let c = mix(mix(paste, stone_color(min(small.y * 2.4, 0.99)), ks * 0.8), st, kb);
    return Surface(c, 0.85 - 0.2 * kb, 0.0, bump(n, p, 0.0008, 0.0009, FRACTURE, 0.0, 0.0), 0.04);
}

// Air bubbles left against the formwork.
fn bubbles(p: vec3<f32>, n: vec3<f32>, scale: f32, th: f32) -> f32 {
    if (footprint * scale > 0.5) { return 0.0; }
    let q = p * scale;
    let i = floor(q);
    let c = vec3<i32>(i);
    let id = hash3(c.x, c.y, c.z);
    if (id >= 0.20) { return 0.0; }
    let w = q - i - 0.3 - 0.4 * vec3<f32>(hash3(c.x + 7, c.y, c.z), hash3(c.x, c.y + 7, c.z), hash3(c.x, c.y, c.z + 7));
    return 1.0 - smoothstep(th * 0.5 * (0.3 + id * 4.0), th * (0.35 + id * 4.0), length(w - n * dot(w, n)));
}
fn concrete(p: vec3<f32>, n: vec3<f32>) -> Surface {
    var c = vec3<f32>(0.475, 0.465, 0.445) * (1.0 + 0.26 * fbm(p * 2.2, 5, 2.2) + 0.13 * fbm(p * 17.0, 4, 17.0) + 0.06 * detail(p * 520.0, 520.0));
    let side = 1.0 - abs(n.z);
    c *= 1.0 + 0.045 * side * detail(vec3<f32>(p.x * 3.0, p.y * 3.0, p.z * 95.0), 95.0) - 0.05 * smoothstep(0.1, 0.5, fbm(p * vec3<f32>(5.0, 5.0, 1.2), 4, 5.0));
    c *= 1.0 - 0.55 * min(bubbles(p, n, 46.0, 0.17) + bubbles(p, n, 120.0, 0.20), 1.0);
    return Surface(c, 0.74, 0.0, bump(n, p, 0.0006, 0.00012, CONCRETE, 0.0, 0.0), 0.035);
}

fn surface(prim: Prim, h: Hit, p: vec3<f32>) -> Surface {
    let n = h.n;
    if (h.cut) { return fracture(p, n); }
    switch (prim.material) {
        case WOOD: { return wood(p, prim, n); }
        case PAN: {
            let d = 0.55 * fbm(p * 3.3, 7, 3.3) + 0.75 * fbm(p * vec3<f32>(9.0, 31.0, 31.0), 5, 31.0) + 0.10 * detail(p * 160.0, 160.0);
            let scratch = smoothstep(0.55, 0.72, detail(p * vec3<f32>(18.0, 420.0, 300.0), 420.0)) * smoothstep(0.0, 0.4, noise(p * 4.0));
            let dust = smoothstep(-0.12, 0.45, d) * (0.35 + 0.65 * max(n.z, 0.0));
            let speck = smoothstep(0.35, 0.60, detail(p * 330.0, 330.0)) * smoothstep(0.0, 0.35, d);
            let c = mix(vec3<f32>(0.165, 0.175, 0.185), vec3<f32>(0.46, 0.445, 0.42), dust * 0.20 + scratch * 0.13 + speck * 0.18);
            return Surface(c, 0.38 + 0.26 * dust, 0.0, bump(n, p, 0.0006, 0.00006, PAN, 0.0, 0.0), 0.045);
        }
        case STEEL: {
            let r = smoothstep(-0.10, 0.42, fbm(p * 16.0, 4, 16.0) + 0.25 * detail(p * 240.0, 240.0));
            let flake = 0.5 + 0.5 * detail(p * 900.0, 900.0);
            let rust = mix(vec3<f32>(0.21, 0.085, 0.035), vec3<f32>(0.40, 0.185, 0.075), flake);
            let c = mix(vec3<f32>(0.30, 0.29, 0.285), rust, r * 0.80);
            return Surface(c, 0.40 + 0.35 * r, 1.0 - r * 0.85, bump(n, p, 0.0004, 0.00005, STEEL, 0.0, 0.0), 0.04);
        }
        case WIRE_STEEL: { return Surface(vec3<f32>(0.16, 0.15, 0.145), 0.45, 0.8, n, 0.04); }
        case FLOOR: { return Surface(vec3<f32>(0.90), 0.9, 0.0, n, 0.0); }
        default: { return concrete(p, n); }
    }
}
