// thrivePaint's effects on the graphics card. Each entry does what the code on the processor does
// (warp.rs `moved`, smear.rs `over` and `smeared`), in 32-bit numbers instead of 64: the same to
// the eye, seldom to the bit. card.rs says what goes where.

struct P {
    // 0: the pixels made: x, y, width, height
    // 1: where `pic` lies in the picture: x, y, width, height
    // 2: the picture's width and height, what is past its edge, how many smaller ones there are
    // 3: which bend, whether it has breaks, the first row of this band (from 0) and its rows
    // 4: where `mid` lies in the picture: x, y, width, height
    // 5: where the copies of `pic` start in `extra`, how many, how many of `mid` after them, how many make `mid`
    i: array<vec4<i32>, 6>,
    // The numbers of the bend.
    f: array<vec4<f32>, 4>,
}

// The picture as it is stored, over a part of it, and as light.
@group(0) @binding(0) var pic: texture_2d<u32>;
@group(0) @binding(13) var lv0: texture_2d<u32>;
// The same as light, at half the size, at a quarter and so on.
@group(0) @binding(1) var lv1: texture_2d<u32>;
@group(0) @binding(2) var lv2: texture_2d<u32>;
@group(0) @binding(3) var lv3: texture_2d<u32>;
@group(0) @binding(4) var lv4: texture_2d<u32>;
@group(0) @binding(5) var lv5: texture_2d<u32>;
// Light made by a first round: copies over each other.
@group(0) @binding(6) var mid: texture_2d<u32>;
// What a stored number is as light, and the way back (by the fourth root of it, in 4096 steps).
@group(0) @binding(7) var<storage, read> to_light: array<f32>;
@group(0) @binding(8) var<storage, read> back: array<u32>;
@group(0) @binding(9) var<uniform> p: P;
// The copies' maps, or the slopes and rounds of the noise.
@group(0) @binding(10) var<storage, read> extra: array<vec4<f32>>;
@group(0) @binding(11) var<storage, read_write> out: array<u32>;
@group(0) @binding(12) var put: texture_storage_2d<rgba16uint, write>;

const TAU: f32 = 6.283185307179586;
const PI: f32 = 3.141592653589793;
const FULL: f32 = 65535.0;

// ---- reading ----

fn light(q: vec4<u32>) -> vec4<f32> {
    let a = f32(q.w) * (1.0 / 255.0);
    return floor(vec4<f32>(to_light[q.x] * a, to_light[q.y] * a, to_light[q.z] * a, a) * FULL + 0.5);
}

// A pixel of one of the sources, as light times 65535.
fn texel(s: i32, x: i32, y: i32) -> vec4<f32> {
    let at = vec2<i32>(x, y);
    switch s {
        case 0: { return vec4<f32>(textureLoad(lv0, at, 0)); }
        case 1: { return vec4<f32>(textureLoad(lv1, at, 0)); }
        case 2: { return vec4<f32>(textureLoad(lv2, at, 0)); }
        case 3: { return vec4<f32>(textureLoad(lv3, at, 0)); }
        case 4: { return vec4<f32>(textureLoad(lv4, at, 0)); }
        case 5: { return vec4<f32>(textureLoad(lv5, at, 0)); }
        default: { return vec4<f32>(textureLoad(mid, at, 0)); }
    }
}

struct Src {
    s: i32,
    x0: i32,
    y0: i32,
    w: i32,
    h: i32,
    // The picture's size and what is past its edge: clamp, wrap, mirror or nothing.
    ww: i32,
    wh: i32,
    edge: i32,
}

fn pic_src() -> Src {
    return Src(0, p.i[1].x, p.i[1].y, p.i[1].z, p.i[1].w, p.i[2].x, p.i[2].y, p.i[2].z);
}

fn mid_src() -> Src {
    return Src(6, p.i[4].x, p.i[4].y, p.i[4].z, p.i[4].w, p.i[2].x, p.i[2].y, p.i[2].z);
}

fn level_src(level: i32) -> Src {
    var d: vec2<u32>;
    switch level {
        case 1: { d = textureDimensions(lv1); }
        case 2: { d = textureDimensions(lv2); }
        case 3: { d = textureDimensions(lv3); }
        case 4: { d = textureDimensions(lv4); }
        default: { d = textureDimensions(lv5); }
    }
    return Src(level, 0, 0, i32(d.x), i32(d.y), i32(d.x), i32(d.y), 0);
}

fn rem(v: i32, n: i32) -> i32 {
    let r = v % n;
    return select(r, r + n, r < 0);
}

// Where a place past the edge is found; .y is 0 where nothing is.
fn edge_at(e: i32, v: i32, n: i32) -> vec2<i32> {
    if v >= 0 && v < n {
        return vec2<i32>(v, 1);
    }
    switch e {
        case 0: { return vec2<i32>(clamp(v, 0, n - 1), 1); }
        case 1: { return vec2<i32>(rem(v, n), 1); }
        case 2: {
            let m = rem(v, 2 * n);
            return vec2<i32>(select(2 * n - 1 - m, m, m < n), 1);
        }
        default: { return vec2<i32>(0, 0); }
    }
}

fn remf(v: f32, n: f32) -> f32 {
    let r = v - n * floor(v / n);
    return select(r, 0.0, r >= n);
}

fn fold(e: i32, v: f32, n: f32) -> vec2<f32> {
    if v >= 0.0 && v < n {
        return vec2<f32>(v, 1.0);
    }
    switch e {
        case 0: { return vec2<f32>(clamp(v, 0.0, n), 1.0); }
        case 1: { return vec2<f32>(remf(v, n), 1.0); }
        case 2: {
            let m = remf(v, 2.0 * n);
            return vec2<f32>(select(2.0 * n - m, m, m < n), 1.0);
        }
        default: { return vec2<f32>(0.0, 0.0); }
    }
}

// Slow, for where the edge is near.
fn pixel(a: Src, x0: i32, y0: i32) -> vec4<f32> {
    var x = x0;
    var y = y0;
    if a.edge != 3 {
        x = edge_at(a.edge, x, a.ww).x;
        y = edge_at(a.edge, y, a.wh).x;
    }
    if x < a.x0 || y < a.y0 || x >= a.x0 + a.w || y >= a.y0 + a.h {
        return vec4<f32>(0.0);
    }
    return texel(a.s, x - a.x0, y - a.y0);
}

// The light at a place, between the four pixels round it. The middle of the first one is 0.5, 0.5.
fn look(a: Src, x: f32, y: f32) -> vec4<f32> {
    let px = x - 0.5 - f32(a.x0);
    let py = y - 0.5 - f32(a.y0);
    if px >= 0.0 && py >= 0.0 && px < f32(a.w - 1) && py < f32(a.h - 1) {
        let ix = i32(px);
        let iy = i32(py);
        let tx = px - f32(ix);
        let ty = py - f32(iy);
        let top = texel(a.s, ix, iy) * (1.0 - tx) + texel(a.s, ix + 1, iy) * tx;
        let low = texel(a.s, ix, iy + 1) * (1.0 - tx) + texel(a.s, ix + 1, iy + 1) * tx;
        return (top * (1.0 - ty) + low * ty) * (1.0 / FULL);
    }
    let qx = clamp(x - 0.5, -1e9, 1e9);
    let qy = clamp(y - 0.5, -1e9, 1e9);
    let fx = floor(qx);
    let fy = floor(qy);
    let tx = qx - fx;
    let ty = qy - fy;
    let ix = i32(fx);
    let iy = i32(fy);
    var sum = vec4<f32>(0.0);
    var k = array<f32, 4>((1.0 - tx) * (1.0 - ty), tx * (1.0 - ty), (1.0 - tx) * ty, tx * ty);
    for (var n = 0; n < 4; n++) {
        if k[n] > 0.0 {
            sum += pixel(a, ix + (n & 1), iy + (n >> 1u)) * k[n];
        }
    }
    return sum * (1.0 / FULL);
}

// The same of squares of 2 by 2 pixels at level 1, of 4 by 4 at level 2 and so on.
fn look_at(level: i32, x: f32, y: f32) -> vec4<f32> {
    let a = pic_src();
    if level == 0 {
        return look(a, x, y);
    }
    let u = fold(a.edge, x, f32(a.ww));
    let v = fold(a.edge, y, f32(a.wh));
    if u.y == 0.0 || v.y == 0.0 {
        return vec4<f32>(0.0);
    }
    let k = 1.0 / f32(1u << u32(level));
    return look(level_src(level), (u.x - f32(a.x0)) * k, (v.x - f32(a.y0)) * k);
}

// ---- writing ----

fn byte(v: f32) -> u32 {
    let c = clamp(v, 0.0, 1.0);
    return back[u32(sqrt(sqrt(c)) * 4096.0 + 0.5)];
}

fn store(v: vec4<f32>) -> u32 {
    let a = u32(clamp(v.w, 0.0, 1.0) * 255.0 + 0.5);
    if a == 0u {
        return 0u;
    }
    let k = 1.0 / v.w;
    return byte(v.x * k) | byte(v.y * k) << 8u | byte(v.z * k) << 16u | a << 24u;
}

fn as_stored(q: vec4<u32>) -> u32 {
    return q.x | q.y << 8u | q.z << 16u | q.w << 24u;
}

// ---- chance (noise.rs), 64 bits at a time in two halves: low, high ----

fn mul32(a: u32, b: u32) -> vec2<u32> {
    let al = a & 0xffffu;
    let ah = a >> 16u;
    let bl = b & 0xffffu;
    let bh = b >> 16u;
    let ll = al * bl;
    let lh = al * bh;
    let hl = ah * bl;
    let mid = (ll >> 16u) + (lh & 0xffffu) + (hl & 0xffffu);
    return vec2<u32>((ll & 0xffffu) | (mid << 16u), ah * bh + (lh >> 16u) + (hl >> 16u) + (mid >> 16u));
}

fn mul64(a: vec2<u32>, b: vec2<u32>) -> vec2<u32> {
    let l = mul32(a.x, b.x);
    return vec2<u32>(l.x, l.y + a.x * b.y + a.y * b.x);
}

fn shr64(v: vec2<u32>, s: u32) -> vec2<u32> {
    return vec2<u32>((v.x >> s) | (v.y << (32u - s)), v.y >> s);
}

// splitmix64, its top 8 bits.
fn scatter_top(v0: vec2<u32>) -> u32 {
    let lo = v0.x + 0x7f4a7c15u;
    var v = vec2<u32>(lo, v0.y + 0x9e3779b9u + select(0u, 1u, lo < v0.x));
    v = mul64(v ^ shr64(v, 30u), vec2<u32>(0x1ce4e5b9u, 0xbf58476du));
    v = mul64(v ^ shr64(v, 27u), vec2<u32>(0x133111ebu, 0x94d049bbu));
    return (v.y ^ (v.y >> 31u)) >> 24u;
}

fn slope(n: u32) -> vec2<f32> {
    let s = extra[n >> 1u];
    return select(s.zw, s.xy, (n & 1u) == 0u);
}

fn ndot(seed: vec2<u32>, ix: i32, iy: i32, fx: f32, fy: f32, i: i32, j: i32) -> f32 {
    let s = slope(scatter_top(vec2<u32>(u32(iy + j), u32(ix + i)) ^ seed));
    return s.x * (fx - f32(i)) + s.y * (fy - f32(j));
}

fn ease(t: f32) -> f32 {
    return t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
}

fn noise_at(seed: vec2<u32>, x: f32, y: f32) -> f32 {
    let xi = floor(x);
    let yi = floor(y);
    let fx = x - xi;
    let fy = y - yi;
    let ix = i32(xi);
    let iy = i32(yi);
    let u = ease(fx);
    let v = ease(fy);
    let a0 = ndot(seed, ix, iy, fx, fy, 0, 0);
    let b0 = ndot(seed, ix, iy, fx, fy, 0, 1);
    let a = a0 + (ndot(seed, ix, iy, fx, fy, 1, 0) - a0) * u;
    let b = b0 + (ndot(seed, ix, iy, fx, fy, 1, 1) - b0) * u;
    return a + (b - a) * v;
}

// ---- the bends (warp.rs) ----

fn wave_at(form: i32, t: f32) -> f32 {
    let up = t - floor(t);
    switch form {
        case 0: { return sin(TAU * up); }
        case 1: { return 1.0 - 4.0 * abs(fract(up + 0.25) - 0.5); }
        case 2: { return select(-1.0, 1.0, up < 0.5); }
        case 3: { return 2.0 * fract(up + 0.5) - 1.0; }
        case 4: {
            let off = 2.0 * fract(up * 2.0) - 1.0;
            return sqrt(max(1.0 - off * off, 0.0)) * select(-1.0, 1.0, up < 0.5);
        }
        default: { return round(4.0 * sin(TAU * up)) / 4.0; }
    }
}

// As Rust's signum: never 0.
fn sgn(v: f32) -> f32 {
    return select(-1.0, 1.0, v >= 0.0);
}

fn turned_back(c: vec2<f32>, d: vec2<f32>, s: f32, t: f32) -> vec2<f32> {
    return c + vec2<f32>(s * d.x - t * d.y, s * d.y + t * d.x);
}

fn waves(q: vec2<f32>) -> vec2<f32> {
    let c = p.f[0].xy;
    let d = p.f[0].zw;
    let high = p.f[1].x;
    let long = p.f[1].y;
    let lobes = p.f[1].z;
    let damping = p.f[1].w;
    let phase = p.f[2].x;
    let r = p.f[2].y;
    let pattern = i32(p.f[2].z);
    let form = i32(p.f[2].w);
    let v = q - c;
    let s = v.x * d.x + v.y * d.y;
    let t = v.y * d.x - v.x * d.y;
    let far = length(vec2<f32>(s, t));
    switch pattern {
        case 0: { return turned_back(c, d, s, t + high * wave_at(form, s / long + phase)); }
        case 1, 4: {
            var by: f32;
            if pattern == 1 {
                by = high * wave_at(form, far / long + phase) * exp(-damping * far / r);
            } else {
                by = high * wave_at(form, lobes * atan2(t, s) + far / long + phase) * exp(-damping * far / r);
            }
            if far < 1e-9 {
                return turned_back(c, d, s, t);
            }
            return turned_back(c, d, s * (1.0 + by / far), t * (1.0 + by / far));
        }
        case 2: {
            var by = 0.0;
            if far >= 1e-9 {
                by = high * wave_at(form, far / long + phase) * exp(-damping * far / r) / far;
            }
            return turned_back(c, d, s - t * by, t + s * by);
        }
        case 3: {
            if far < 1e-9 {
                return turned_back(c, d, s, t);
            }
            let by = high * wave_at(form, lobes * atan2(t, s) + phase);
            return turned_back(c, d, s * (1.0 + by / far), t * (1.0 + by / far));
        }
        case 5: {
            let f = max(abs(s), abs(t));
            let by = high * wave_at(form, f / long + phase) * exp(-damping * f / r);
            if abs(s) > abs(t) {
                return turned_back(c, d, s + by * sgn(s), t);
            }
            return turned_back(c, d, s, t + by * sgn(t));
        }
        case 6: {
            let f = (abs(s) + abs(t)) * 0.70710678;
            let by = high * wave_at(form, f / long + phase) * exp(-damping * f / r) * 0.70710678;
            return turned_back(c, d, s + by * sgn(s), t + by * sgn(t));
        }
        default: {
            let e = p.f[3];
            var dd = array<f32, 4>(q.x - e.x, q.y - e.y, e.z - q.x, e.w - q.y);
            var n = 0;
            for (var i = 1; i < 4; i++) {
                if dd[i] < dd[n] {
                    n = i;
                }
            }
            let by = high * wave_at(form, dd[n] / long + phase) * exp(-damping * dd[n] / r);
            switch n {
                case 0: { return vec2<f32>(q.x + by, q.y); }
                case 1: { return vec2<f32>(q.x, q.y + by); }
                case 2: { return vec2<f32>(q.x - by, q.y); }
                default: { return vec2<f32>(q.x, q.y - by); }
            }
        }
    }
}

fn dents(q: vec2<f32>) -> vec2<f32> {
    let c = p.f[0].xy;
    let d = p.f[0].zw;
    let cell = p.f[1].x;
    let far = p.f[1].y;
    let rounds = i32(p.f[1].z);
    let v = q - c;
    let s = (v.x * d.x + v.y * d.y) / cell;
    let t = (v.y * d.x - v.x * d.y) / cell;
    var a = 0.0;
    for (var n = 0; n < rounds; n++) {
        let r = extra[128 + n];
        a += r.x * noise_at(bitcast<vec2<u32>>(r.zw), s * r.y + 0.37, t * r.y + 0.71);
    }
    let ss = -far * sin(a);
    let tt = far * cos(a);
    return q + vec2<f32>(ss * d.x - tt * d.y, ss * d.y + tt * d.x);
}

fn mirror_bend(s: f32) -> f32 {
    return s + p.f[1].w * tan(PI * s / p.f[1].z);
}

// Where a pixel is taken from.
fn bend(q: vec2<f32>) -> vec2<f32> {
    let c = p.f[0].xy;
    let v = q - c;
    switch p.i[3].x {
        case 0: {
            let t = 1.0 - length(v) / p.f[0].z;
            if t <= 0.0 {
                return q;
            }
            return c + v * (1.0 - p.f[0].w * t * t);
        }
        case 1: {
            let t = 1.0 - length(v) / p.f[0].z;
            if t <= 0.0 {
                return q;
            }
            let an = -p.f[0].w * t * t * t;
            let sn = sin(an);
            let cs = cos(an);
            return c + vec2<f32>(v.x * cs - v.y * sn, v.x * sn + v.y * cs);
        }
        case 2: {
            let d = length(v) / p.f[0].z;
            if d >= 1.0 || d < 1e-9 {
                return q;
            }
            let a = p.f[0].w;
            let goes = select(sin(PI / 2.0 * d), 2.0 / PI * asin(d), a > 0.0);
            return c + v * (1.0 + abs(a) * (goes / d - 1.0));
        }
        case 3: {
            let r = p.f[0].z;
            let a = p.f[0].w;
            return c + v * (1.0 - a + a * r * r / max(dot(v, v), 1e-9));
        }
        case 4: {
            let d = p.f[1].xy;
            return turned_back(c, d, mirror_bend(v.x * d.x + v.y * d.y), mirror_bend(v.y * d.x - v.x * d.y));
        }
        case 5: { return waves(q); }
        default: { return dents(q); }
    }
}

fn places(far: f32) -> f32 {
    if far < 1.4 {
        return 1.0;
    }
    return min(floor(far + 0.6), 16.0);
}

// Every pixel from where `bend` says it comes from (warp.rs `moved`).
@compute @workgroup_size(16, 16)
fn moved(@builtin(global_invocation_id) g: vec3<u32>) {
    let w = p.i[0].z;
    let row = i32(g.y);
    if i32(g.x) >= w || row >= p.i[3].w {
        return;
    }
    let x = p.i[0].x + i32(g.x);
    let y = p.i[0].y + p.i[3].z + row;
    let at = u32(row) * u32(w) + g.x;
    let fx = f32(x);
    let fy = f32(y);
    let a = bend(vec2<f32>(fx, fy));
    let b = bend(vec2<f32>(fx + 1.0, fy));
    let c = bend(vec2<f32>(fx, fy + 1.0));
    let d = bend(vec2<f32>(fx + 1.0, fy + 1.0));
    let across = max(distance(a, b), distance(c, d));
    let down = max(distance(a, c), distance(b, d));
    let long = max(across, down);
    let middle = (a + b + c + d) * 0.25;
    if long < 1.4 {
        if abs(middle.x - fx - 0.5) > 1e-9 || abs(middle.y - fy - 0.5) > 1e-9 {
            out[at] = store(look(pic_src(), middle.x, middle.y));
        } else {
            out[at] = as_stored(textureLoad(pic, vec2<i32>(x - p.i[1].x, y - p.i[1].y), 0));
        }
        return;
    }
    if p.i[3].y != 0 && long > 4.0 && distance(bend(vec2<f32>(fx + 0.5, fy + 0.5)), middle) > 0.2 * long {
        var sum = vec4<f32>(0.0);
        for (var i = 0; i < 16; i++) {
            let q = bend(vec2<f32>(fx + (f32(i % 4) + 0.5) / 4.0, fy + (f32(i / 4) + 0.5) / 4.0));
            sum += look(pic_src(), q.x, q.y);
        }
        out[at] = store(sum * (1.0 / 16.0));
        return;
    }
    let levels = p.i[2].w;
    var level = 0;
    var size = 1.0;
    let s = b - a + d - c;
    let t = c - a + d - b;
    let thin = abs(s.x * t.y - s.y * t.x) / (4.0 * long);
    while level < levels && thin >= 4.0 * size {
        level += 1;
        size *= 2.0;
    }
    let most = select(16.0, 4.0, levels > 0 && level == levels);
    var n = places(across / size);
    if across < long {
        n = max(places(thin / size), min(n, 2.0));
    }
    var m = places(down / size);
    if down < long {
        m = max(places(thin / size), min(m, 2.0));
    }
    n = min(n, most);
    m = min(m, most);
    var sum = vec4<f32>(0.0);
    for (var j = 0; j < i32(m); j++) {
        let v = (f32(j) + 0.5) / m;
        let start = a + (c - a) * v;
        let by = (b + (d - b) * v - start) / n;
        for (var i = 0; i < i32(n); i++) {
            let q = start + by * (f32(i) + 0.5);
            sum += look_at(level, q.x, q.y);
        }
    }
    out[at] = store(sum * (1.0 / (n * m)));
}

// ---- copies over each other (smear.rs) ----

fn copy_of(a: Src, i: i32, x: f32, y: f32) -> vec4<f32> {
    let m = extra[2 * i];
    let e = extra[2 * i + 1];
    return look(a, m.x * x + m.z * y + e.x, m.y * x + m.w * y + e.y) * e.z;
}

// The pixels made: those of `pic` and then those of `mid`.
@compute @workgroup_size(16, 16)
fn over(@builtin(global_invocation_id) g: vec3<u32>) {
    let w = p.i[0].z;
    let row = i32(g.y);
    if i32(g.x) >= w || row >= p.i[3].w {
        return;
    }
    let x = f32(p.i[0].x + i32(g.x)) + 0.5;
    let y = f32(p.i[0].y + p.i[3].z + row) + 0.5;
    var sum = vec4<f32>(0.0);
    let first = p.i[5].x;
    let near = first + p.i[5].y;
    for (var i = first; i < near; i++) {
        sum += copy_of(pic_src(), i, x, y);
    }
    for (var i = near; i < near + p.i[5].z; i++) {
        sum += copy_of(mid_src(), i, x, y);
    }
    out[u32(row) * u32(w) + g.x] = store(sum);
}

// `mid`: the first round, kept as light.
@compute @workgroup_size(16, 16)
fn smear(@builtin(global_invocation_id) g: vec3<u32>) {
    let row = p.i[3].z + i32(g.y);
    if i32(g.x) >= p.i[4].z || i32(g.y) >= p.i[3].w {
        return;
    }
    let x = f32(p.i[4].x + i32(g.x)) + 0.5;
    let y = f32(p.i[4].y + row) + 0.5;
    var sum = vec4<f32>(0.0);
    for (var i = 0; i < p.i[5].w; i++) {
        sum += copy_of(pic_src(), i, x, y);
    }
    textureStore(put, vec2<i32>(i32(g.x), row), vec4<u32>(min(floor(sum * FULL + 0.5), vec4<f32>(FULL))));
}

// ---- smaller ----

fn halved(g: vec3<u32>, from_size: vec2<u32>) -> array<vec2<i32>, 4> {
    let x0 = i32(2u * g.x);
    let y0 = i32(2u * g.y);
    let x1 = min(x0 + 1, i32(from_size.x) - 1);
    let y1 = min(y0 + 1, i32(from_size.y) - 1);
    return array<vec2<i32>, 4>(vec2<i32>(x0, y0), vec2<i32>(x0, y1), vec2<i32>(x1, y0), vec2<i32>(x1, y1));
}

// The picture as light, as the processor keeps it.
@compute @workgroup_size(16, 16)
fn lit(@builtin(global_invocation_id) g: vec3<u32>) {
    let d = textureDimensions(put);
    if g.x >= d.x || g.y >= d.y {
        return;
    }
    textureStore(put, vec2<i32>(g.xy), vec4<u32>(light(textureLoad(pic, vec2<i32>(g.xy), 0))));
}

@compute @workgroup_size(16, 16)
fn halve(@builtin(global_invocation_id) g: vec3<u32>) {
    let d = textureDimensions(put);
    if g.x >= d.x || g.y >= d.y {
        return;
    }
    var q = halved(g, textureDimensions(mid));
    var sum = vec4<u32>(2u);
    for (var i = 0; i < 4; i++) {
        sum += textureLoad(mid, q[i], 0);
    }
    textureStore(put, vec2<i32>(g.xy), sum / 4u);
}
