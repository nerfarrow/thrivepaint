// A 3D model on the graphics card, for the screen: what see.rs works out place by place,
// triangle by triangle. The same corners, the same light (see.rs's `light`, the same numbers), the
// same colours, so that it looks as the picture will.

struct View {
    // Right, up and towards the one who looks, as the model is seen, and as the lamp sees it.
    right: vec4<f32>,
    up: vec4<f32>,
    near: vec4<f32>,
    lamp_right: vec4<f32>,
    lamp_up: vec4<f32>,
    lamp_near: vec4<f32>,
    // Its middle, and 1 over its radius.
    centre: vec4<f32>,
    // Half the shorter side over each side, twice; how large; 1 where what is near is larger.
    screen: vec4<f32>,
    // Where its middle is, as `Eye::shift`; 1 for smooth; 1 where its corners have colours.
    shift: vec4<f32>,
    // How many pixels across one of the screen's is drawn in, each way; how many places each has.
    over: vec4<u32>,
}

@group(0) @binding(0) var<uniform> v: View;
@group(0) @binding(1) var<storage, read> points: array<f32>;
// The three corners and the look.
@group(0) @binding(2) var<storage, read> faces: array<vec4<u32>>;
// Which way each corner faces, as nine 16-bit numbers in five words.
@group(0) @binding(3) var<storage, read> normals: array<u32>;
// The colours of the corners, three to a face.
@group(0) @binding(4) var<storage, read> tints: array<u32>;
// Each look's colour, as light.
@group(0) @binding(5) var<storage, read> colors: array<vec4<f32>>;
// What was drawn, place by place, for the last pass.
@group(0) @binding(6) var drawn: texture_multisampled_2d<f32>;

const FAR: f32 = 4.5;
// How near the nearest and the farthest point can be, as 1 over how far: depth goes evenly with that
// across the screen.
const NEAREST: f32 = 1.0 / 3.4;
const FARTHEST: f32 = 1.0 / 5.6;

struct Corner {
    @builtin(position) at: vec4<f32>,
    @location(0) round: vec3<f32>,
    @location(1) @interpolate(flat) flat: vec3<f32>,
    @location(2) tint: vec3<f32>,
    // The fourth: 0 where it only hides what is behind it.
    @location(3) @interpolate(flat) color: vec4<f32>,
}

fn point(i: u32) -> vec3<f32> {
    return vec3<f32>(points[3u * i], points[3u * i + 1u], points[3u * i + 2u]);
}

fn small(f: u32, j: u32) -> f32 {
    let w = normals[f * 5u + j / 2u];
    let v = select(bitcast<i32>(w) >> 16u, bitcast<i32>(w << 16u) >> 16u, j % 2u == 0u);
    return f32(v) / 32767.0;
}

// From what is stored to light (sRGB).
fn bright(v: f32) -> f32 {
    return select(pow((v + 0.055) / 1.055, 2.4), v / 12.92, v <= 0.04045);
}

fn unit(a: vec3<f32>) -> vec3<f32> {
    let n = length(a);
    return select(vec3<f32>(0.0), a / n, n > 0.0);
}

@vertex
fn corner(@builtin(vertex_index) n: u32) -> Corner {
    let f = n / 3u;
    let k = n % 3u;
    let face = faces[f];
    let a = point(face.x);
    let b = point(face.y);
    let c = point(face.z);
    let p = select(select(c, b, k == 1u), a, k == 0u);
    let d = (p - v.centre.xyz) * v.centre.w;
    let x = dot(d, v.right.xyz);
    let y = dot(d, v.up.xyz);
    let z = dot(d, v.near.xyz);
    let s = v.screen;
    var out: Corner;
    if s.w > 0.5 {
        // 1 over how much larger it is there: what the card divides by.
        let far = max(FAR - z, 0.1);
        let w = far / FAR;
        let deep = (NEAREST - 1.0 / far) / (NEAREST - FARTHEST);
        out.at = vec4<f32>(s.x * (s.z * x + v.shift.x * w), s.y * (s.z * y + v.shift.y * w), deep * w, w);
    } else {
        out.at = vec4<f32>(s.x * (s.z * x + v.shift.x), s.y * (s.z * y + v.shift.y), 0.05 + 0.45 * (1.0 - z), 1.0);
    }
    out.round = vec3<f32>(small(f, 3u * k), small(f, 3u * k + 1u), small(f, 3u * k + 2u));
    out.flat = unit(cross(b - a, c - a));
    out.tint = vec3<f32>(1.0);
    if v.shift.w > 0.5 {
        let t = unpack4x8unorm(tints[3u * f + k]);
        out.tint = vec3<f32>(bright(t.x), bright(t.y), bright(t.z));
    }
    out.color = colors[face.w];
    return out;
}

fn seen(n: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(dot(n, v.lamp_right.xyz), dot(n, v.lamp_up.xyz), dot(n, v.lamp_near.xyz));
}

// see.rs's `light`: what comes back of a colour, and what does so from any.
fn light(n: vec3<f32>) -> vec2<f32> {
    let key = vec3<f32>(-0.352, 0.553, 0.755);
    let side = vec3<f32>(0.808, 0.115, 0.577);
    let half = vec3<f32>(-0.188, 0.295, 0.937);
    let k = 0.15 + 0.09 * n.y + 0.72 * max(dot(n, key), 0.0) + 0.16 * max(dot(n, side), 0.0);
    let h = max(dot(n, half), 0.0);
    let h2 = h * h;
    let h4 = h2 * h2;
    let h16 = h4 * h4 * h4 * h4;
    let r = 1.0 - clamp(n.z, 0.0, 1.0);
    return vec2<f32>(max(k, 0.02), 0.07 * h16 * h4 * h2 + 0.06 * r * r * r);
}

@fragment
fn surface(c: Corner) -> @location(0) vec4<f32> {
    let soft = v.shift.z > 0.5;
    let flat = seen(c.flat);
    var n = flat;
    if soft {
        n = seen(unit(c.round));
    }
    // Both sides of a surface look the same: files don't agree on which is the outer one.
    if n.z < 0.0 && (!soft || flat.z * n.z > 0.0 || n.z < -0.3) {
        n = -n;
    }
    let l = light(n);
    return vec4<f32>(min(c.color.xyz * c.tint * l.x + l.y, vec3<f32>(1.0)), c.color.w);
}

@vertex
fn whole(@builtin(vertex_index) n: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((n << 1u) & 2u), f32(n & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}

// A pixel of the screen: the places of it where the model is, in light, and how many of them there
// are, as how opaque it is (as see.rs has it).
@fragment
fn finish(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let o = v.over.x;
    let first = vec2<i32>(at.xy) * i32(o);
    var sum = vec3<f32>(0.0);
    var on = 0.0;
    for (var y = 0u; y < o; y++) {
        for (var x = 0u; x < o; x++) {
            for (var s = 0u; s < v.over.y; s++) {
                let c = textureLoad(drawn, first + vec2<i32>(i32(x), i32(y)), i32(s));
                if c.a > 0.5 {
                    sum += c.rgb;
                    on += 1.0;
                }
            }
        }
    }
    if on == 0.0 {
        return vec4<f32>(0.0);
    }
    return vec4<f32>(sum / on, on / f32(o * o * v.over.y));
}
