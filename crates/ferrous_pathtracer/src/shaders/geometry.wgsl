// Ray against the packed primitives. Each one is three texels:
//   0: a.xyz, kind   1: b.xyz, r   2: extra, material, seed, wood axis
const BOX: u32 = 0u;
const BAR_X: u32 = 1u;
const BAR_Y: u32 = 2u;
const WIRE: u32 = 3u;
const RIBBED: u32 = 4u;
const EPS: f32 = 1e-4;

struct Prim { a: vec3<f32>, kind: u32, b: vec3<f32>, r: f32, extra: f32, material: u32, seed: f32, axis: f32 };
struct Hit { t: f32, n: vec3<f32>, id: i32, cut: bool };
struct Local { t: f32, n: vec3<f32>, cut: bool };

fn load_prim(id: u32) -> Prim {
    let base = frame.counts.w + id * 3u;
    let p0 = texel(base);
    let p1 = texel(base + 1u);
    let p2 = texel(base + 2u);
    return Prim(p0.xyz, u32(p0.w), p1.xyz, p1.w, p2.x, u32(p2.y), p2.z, p2.w);
}

fn span(o: vec3<f32>, inv: vec3<f32>, lo: vec3<f32>, hi: vec3<f32>) -> vec2<f32> {
    let a = (lo - o) * inv;
    let b = (hi - o) * inv;
    let n = min(a, b);
    let f = max(a, b);
    return vec2<f32>(max(max(n.x, n.y), n.z), min(min(f.x, f.y), f.z));
}

// A flat gradient has no direction: face the ray instead of dividing by zero.
fn facing(g: vec3<f32>, d: vec3<f32>) -> vec3<f32> {
    let l = length(g);
    if (l < 1e-12) { return -d; }
    return g / l;
}

const MISS = Local(-1.0, vec3<f32>(0.0), false);

// Box whose normal bends near the edges, so every edge catches the light.
fn hit_box(p: Prim, o: vec3<f32>, d: vec3<f32>, t0: f32) -> Local {
    if (t0 < EPS) { return MISS; }
    let half = (p.b - p.a) * 0.5;
    let q = o + d * t0 - (p.a + p.b) * 0.5;
    let e = abs(q) - half;
    let k = clamp((e + p.r) / p.r, vec3<f32>(0.0), vec3<f32>(1.0));
    var n = k * k * sign(q);
    let m = max(max(e.x, e.y), e.z);
    if (m == e.x) { n.x = sign(q.x); } else if (m == e.y) { n.y = sign(q.y); } else { n.z = sign(q.z); }
    return Local(t0, normalize(n), false);
}

// Deformed bar: core plus slanted ribs on both sides and two lengthwise ribs.
fn bar_sdf(p: vec3<f32>, r: f32, len: f32) -> f32 {
    let rr = length(p.yz);
    let th = atan2(p.z, p.y);
    let side = sin(th);
    let pitch = 1.25 * r;
    let x = p.x + sign(side) * 0.55 * r * (abs(th) - 1.57);
    let k = x / pitch - floor(x / pitch) - 0.5;
    let rib = max(1.0 - (k / 0.17) * (k / 0.17), 0.0) * sqrt(abs(side)) * smoothstep(0.12, 0.4, abs(side));
    let lon = max(1.0 - abs(abs(cos(th)) - 1.0) / 0.02, 0.0);
    return max(max(rr - r * (0.95 + 0.10 * max(rib, lon * 0.8)), p.x - len), -p.x);
}

fn hit_bar(p: Prim, o: vec3<f32>, d: vec3<f32>, t0: f32, t1: f32) -> Local {
    let along_x = p.kind == BAR_X;
    let w = o - p.a;
    let o2 = select(w.yxz, w, along_x);
    let d2 = select(d.yxz, d, along_x);
    let r = p.r;
    let rb = r * 1.06;
    let qa = dot(d2.yz, d2.yz);
    let qb = dot(o2.yz, d2.yz);
    let qc = dot(o2.yz, o2.yz) - rb * rb;
    let disc = qb * qb - qa * qc;
    if (disc < 0.0) { return MISS; }
    let sq = sqrt(disc);
    var t = max(max(t0, (-qb - sq) / qa), EPS);
    let te = min(t1, (-qb + sq) / qa);
    for (var i = 0; i < 48; i++) {
        if (t > te) { return MISS; }
        let q = o2 + d2 * t;
        let s = bar_sdf(q, r, p.extra);
        if (s < r * 0.006) {
            let e = vec2<f32>(r * 0.02, 0.0);
            let n = facing(vec3<f32>(
                bar_sdf(q + e.xyy, r, p.extra) - bar_sdf(q - e.xyy, r, p.extra),
                bar_sdf(q + e.yxy, r, p.extra) - bar_sdf(q - e.yxy, r, p.extra),
                bar_sdf(q + e.yyx, r, p.extra) - bar_sdf(q - e.yyx, r, p.extra)), normalize(d2));
            if (dot(n, d2) <= 0.0) { return Local(t, select(n.yxz, n, along_x), false); }
            t += r * 0.05;
        } else {
            t += max(s * 0.7, r * 0.004);
        }
    }
    return MISS;
}

fn hit_wire(p: Prim, o: vec3<f32>, d: vec3<f32>, t0: f32, t1: f32) -> Local {
    let ba = p.b - p.a;
    let bb = dot(ba, ba);
    var t = max(t0, EPS);
    for (var i = 0; i < 40; i++) {
        if (t > t1) { return MISS; }
        let w = o + d * t - p.a;
        let q = w - ba * clamp(dot(w, ba) / bb, 0.0, 1.0);
        let s = length(q) - p.r;
        if (s < p.r * 0.02) {
            let n = normalize(q);
            if (dot(n, d) > 0.0) { return MISS; }
            return Local(t, n, false);
        }
        t += max(s, p.r * 0.02);
    }
    return MISS;
}

fn round_box(p: vec3<f32>, c: vec3<f32>, h: vec3<f32>) -> f32 {
    let q = abs(p - c) - h + 0.003;
    return length(max(q, vec3<f32>(0.0))) + min(max(max(q.x, q.y), q.z), 0.0) - 0.003;
}
fn broken(p: vec3<f32>, cut: f32, s: f32) -> f32 {
    let d = cut - p.x;
    if (abs(d) > 0.09) { return d; }
    return d + 0.035 * noise(vec3<f32>(p.y * 7.0 + s, p.z * 5.0, s))
        + 0.016 * noise(p * 34.0 + vec3<f32>(s, 0.0, 0.0)) + 0.0055 * noise(p * 110.0);
}
// Ribbed slab with its front broken away. a = (rib cut, top cut, length),
// b = (rib spacing, rib width, rib height), r = total height, extra = ribs.
fn ribbed_sdf(p: vec3<f32>, s: Prim) -> vec2<f32> {
    let total = (s.extra - 1.0) * s.b.x + s.b.y;
    let i = clamp(round((p.y - s.b.y * 0.5) / s.b.x), 0.0, s.extra - 1.0);
    let half_x = s.a.z * 0.5 + 1.0;
    let rib_h = (s.b.z + 0.02) * 0.5;
    let rib = round_box(p, vec3<f32>(s.a.z * 0.5, i * s.b.x + s.b.y * 0.5, rib_h), vec3<f32>(half_x, s.b.y * 0.5, rib_h));
    let top = round_box(p, vec3<f32>(s.a.z * 0.5, total * 0.5, (s.b.z + s.r) * 0.5), vec3<f32>(half_x, total * 0.5, (s.r - s.b.z) * 0.5));
    let kr = broken(p, s.a.x, 1.7);
    let kt = broken(p, s.a.y, 8.3);
    let a = max(rib, kr);
    let b = max(top, kt);
    let cut = select(kt > top - 0.0015, kr > rib - 0.0015, a < b);
    return vec2<f32>(max(p.x - s.a.z, min(a, b)), select(0.0, 1.0, cut));
}
fn hit_ribbed(p: Prim, o: vec3<f32>, d: vec3<f32>, t0: f32, t1: f32) -> Local {
    var t = max(t0, EPS);
    for (var i = 0; i < 220; i++) {
        if (t > t1) { return MISS; }
        let q = o + d * t;
        let s = ribbed_sdf(q, p);
        if (s.x < 0.00035) {
            let e = vec2<f32>(select(0.0006, 0.0012, s.y > 0.5), 0.0);
            let n = facing(vec3<f32>(
                ribbed_sdf(q + e.xyy, p).x - ribbed_sdf(q - e.xyy, p).x,
                ribbed_sdf(q + e.yxy, p).x - ribbed_sdf(q - e.yxy, p).x,
                ribbed_sdf(q + e.yyx, p).x - ribbed_sdf(q - e.yyx, p).x), d);
            if (dot(n, d) <= 0.0) { return Local(t, n, s.y > 0.5); }
            t += 0.001;
        } else {
            t += max(s.x * 0.62, 0.0003);
        }
    }
    return MISS;
}

// Preorder tree with skip links: no stack, two texels per node
// (lo.xyz, next node on a miss) and (hi.xyz, primitive or -1).
fn trace(o: vec3<f32>, d: vec3<f32>, any_hit: bool) -> Hit {
    let safe = select(d, vec3<f32>(1e-9), abs(d) < vec3<f32>(1e-9));
    let inv = 1.0 / safe;
    var best = Hit(1e6, vec3<f32>(0.0, 0.0, 1.0), -1, false);
    var i = 0u;
    let end = frame.counts.z;
    while (i < end) {
        let lo = texel(i * 2u);
        let hi = texel(i * 2u + 1u);
        let s = span(o, inv, lo.xyz, hi.xyz);
        if (s.x > s.y || s.y < EPS || s.x > best.t) {
            i = u32(lo.w);
            continue;
        }
        if (hi.w >= 0.0) {
            let p = load_prim(u32(hi.w));
            let te = min(s.y, best.t);
            var h = MISS;
            switch (p.kind) {
                case BOX: { h = hit_box(p, o, d, s.x); }
                case BAR_X, BAR_Y: { h = hit_bar(p, o, d, s.x, te); }
                case WIRE: { h = hit_wire(p, o, d, s.x, te); }
                default: { h = hit_ribbed(p, o, d, s.x, te); }
            }
            if (h.t > 0.0 && h.t < best.t) {
                best = Hit(h.t, h.n, i32(hi.w), h.cut);
                if (any_hit) { return best; }
            }
        }
        i++;
    }
    return best;
}
