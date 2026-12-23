//! Block compression as DirectDraw Surface files keep it, written from Microsoft's description of
//! each format: four by four pixels a block, BC1 to BC5 in 8 or 16 bytes, BC6H and BC7 in 16.
//! What is written here is read back by bcdec_rs (another's work) in the tests, so the two can't
//! share a mistake.
//!
//! BC7 is written in its one-subset modes (6, and 5 at Slow): a block with two colours on either
//! side of an edge comes out a little softer than with the modes that split a block in two.

/// Red, green, blue and alpha of a block's 16 pixels, row by row.
pub type Block = [[u8; 4]; 16];

/// How much an error in red, green and blue counts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metric(pub [f32; 3]);

impl Metric {
    /// As the eye weighs them.
    pub const PERCEPTUAL: Metric = Metric([0.2125, 0.7154, 0.0721]);
    pub const UNIFORM: Metric = Metric([1.0, 1.0, 1.0]);
}

/// The 16 interpolation weights of a 4-bit index, and those of 3 and 2 bits (BC6H, BC7), out of 64.
const W4: [i32; 16] = [0, 4, 9, 13, 17, 21, 26, 30, 34, 38, 43, 47, 51, 55, 60, 64];
const W2: [i32; 4] = [0, 21, 43, 64];

// ---- BC1, BC2, BC3: the colour half ----

fn expand565(c: u16) -> [f32; 3] {
    let (r, g, b) = ((c >> 11) & 31, (c >> 5) & 63, c & 31);
    [((r << 3) | (r >> 2)) as f32, ((g << 2) | (g >> 4)) as f32, ((b << 3) | (b >> 2)) as f32]
}

fn pack565(c: [f32; 3]) -> u16 {
    let q = |v: f32, top: f32| (v / 255.0 * top).round().clamp(0.0, top) as u16;
    (q(c[0], 31.0) << 11) | (q(c[1], 63.0) << 5) | q(c[2], 31.0)
}

/// The colours two endpoints give: four, or (`three`) three and a hole.
fn palette(c0: u16, c1: u16, three: bool) -> [[f32; 3]; 4] {
    let (a, b) = (expand565(c0), expand565(c1));
    let mix = |p: f32, q: f32, d: f32| std::array::from_fn(|k| (a[k] * p + b[k] * q) / d);
    if three { [a, b, mix(1.0, 1.0, 2.0), [0.0; 3]] } else { [a, b, mix(2.0, 1.0, 3.0), mix(1.0, 2.0, 3.0)] }
}

fn err3(a: [f32; 3], b: [f32; 3], m: Metric) -> f32 {
    (0..3).map(|k| m.0[k] * (a[k] - b[k]) * (a[k] - b[k])).sum()
}

/// Which of the colours each pixel takes. Dithering hands what one is off on to its neighbours in
/// the block, as error diffusion does across a picture. The error is against the pixels as they are.
fn pick(px: &[[f32; 3]; 16], holes: u16, pal: &[[f32; 3]], m: Metric, dither: bool) -> ([u8; 16], f32) {
    let mut out = [0u8; 16];
    let mut carry = [[0f32; 3]; 16];
    let mut total = 0.0;
    for i in 0..16 {
        if holes >> i & 1 == 1 {
            out[i] = 3;
            continue;
        }
        let want: [f32; 3] = std::array::from_fn(|k| px[i][k] + carry[i][k]);
        let (best, _) = pal.iter().enumerate().map(|(j, p)| (j, err3(want, *p, m))).fold((0, f32::MAX), |a, b| if b.1 < a.1 { b } else { a });
        out[i] = best as u8;
        total += err3(px[i], pal[best], m);
        if dither {
            let off: [f32; 3] = std::array::from_fn(|k| want[k] - pal[best][k]);
            let (x, y) = (i % 4, i / 4);
            for (dx, dy, f) in [(1i32, 0i32, 7.0 / 16.0), (-1, 1, 3.0 / 16.0), (0, 1, 5.0 / 16.0), (1, 1, 1.0 / 16.0)] {
                let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                if (0..4).contains(&nx) && ny < 4 {
                    let j = ny as usize * 4 + nx as usize;
                    (0..3).for_each(|k| carry[j][k] += off[k] * f);
                }
            }
        }
    }
    (out, total)
}

/// The two endpoints that best give these pixels their steps, by least squares, channel by channel.
fn fit(px: &[[f32; 3]; 16], idx: &[u8; 16], holes: u16, share: impl Fn(u8) -> Option<f32>) -> Option<([f32; 3], [f32; 3])> {
    let (mut aa, mut ab, mut bb) = (0f32, 0f32, 0f32);
    let (mut ax, mut bx) = ([0f32; 3], [0f32; 3]);
    for i in 0..16 {
        let Some(t) = share(idx[i]).filter(|_| holes >> i & 1 == 0) else { continue };
        let (a, b) = (t, 1.0 - t);
        aa += a * a;
        ab += a * b;
        bb += b * b;
        (0..3).for_each(|k| {
            ax[k] += a * px[i][k];
            bx[k] += b * px[i][k];
        });
    }
    let det = aa * bb - ab * ab;
    if det.abs() < 1e-6 {
        return None;
    }
    let e0 = std::array::from_fn(|k| ((ax[k] * bb - bx[k] * ab) / det).clamp(0.0, 255.0));
    let e1 = std::array::from_fn(|k| ((bx[k] * aa - ax[k] * ab) / det).clamp(0.0, 255.0));
    Some((e0, e1))
}

/// The line the pixels lie along most: their mean and direction, each channel weighed.
fn axis<const N: usize>(px: &[[f32; N]], w: [f32; N]) -> ([f32; N], [f32; N]) {
    let n = px.len().max(1) as f32;
    let mean: [f32; N] = std::array::from_fn(|k| px.iter().map(|p| p[k] * w[k]).sum::<f32>() / n);
    let mut cov = [[0f32; N]; N];
    for p in px {
        let d: [f32; N] = std::array::from_fn(|k| p[k] * w[k] - mean[k]);
        for a in 0..N {
            for b in 0..N {
                cov[a][b] += d[a] * d[b];
            }
        }
    }
    let mut v = [1f32; N];
    // Start where the pixels spread most, so that two equal ways don't cancel.
    if let Some(k) = (0..N).max_by(|a, b| cov[*a][*a].total_cmp(&cov[*b][*b])) {
        v = std::array::from_fn(|j| if j == k { 1.0 } else { 0.1 });
    }
    for _ in 0..8 {
        let nv: [f32; N] = std::array::from_fn(|a| (0..N).map(|b| cov[a][b] * v[b]).sum());
        let len = nv.iter().map(|x| x * x).sum::<f32>().sqrt();
        if len < 1e-9 {
            break;
        }
        v = nv.map(|x| x / len);
    }
    (mean, v)
}

/// The two far ends of the pixels along their line, back in their own units.
fn ends<const N: usize>(px: &[[f32; N]], w: [f32; N]) -> ([f32; N], [f32; N]) {
    let (mean, v) = axis(px, w);
    let t = |p: &[f32; N]| (0..N).map(|k| (p[k] * w[k] - mean[k]) * v[k]).sum::<f32>();
    let (lo, hi) = px.iter().map(t).fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(x), b.max(x)));
    let at = |s: f32| std::array::from_fn(|k| if w[k] > 0.0 { (mean[k] + s * v[k]) / w[k] } else { 0.0 });
    (at(hi), at(lo))
}

/// BC1's 8 bytes, or the colour half of BC2's and BC3's. `holes`: pixels that are see-through (BC1
/// only). `three`: a block may use three colours and a hole even with none, where that fits better.
pub fn color(px: &[[f32; 3]; 16], holes: u16, three: bool, m: Metric, dither: bool) -> [u8; 8] {
    let seen: Vec<[f32; 3]> = (0..16).filter(|i| holes >> i & 1 == 0).map(|i| px[i]).collect();
    if seen.is_empty() {
        return [0, 0, 0, 0, 255, 255, 255, 255];
    }
    let w = m.0.map(f32::sqrt);
    let (a, b) = ends(&seen, w);
    let mut best: Option<(f32, u16, u16, [u8; 16])> = None;
    for three in [false, true].into_iter().filter(|t| *t || holes == 0).filter(|t| !*t || three || holes != 0) {
        let share = |i: u8| -> Option<f32> {
            match (three, i) {
                (_, 0) => Some(1.0),
                (_, 1) => Some(0.0),
                (false, 2) => Some(2.0 / 3.0),
                (false, _) => Some(1.0 / 3.0),
                (true, 2) => Some(0.5),
                _ => None,
            }
        };
        let (mut e0, mut e1) = (a, b);
        for _ in 0..3 {
            let (mut c0, mut c1) = (pack565(e0), pack565(e1));
            // Four colours: the first is the larger number; three: the smaller.
            if (c0 < c1) != three && c0 != c1 {
                std::mem::swap(&mut c0, &mut c1);
            }
            let pal = palette(c0, c1, three || c0 == c1);
            let (idx, e) = if c0 == c1 {
                // One colour, which the 4th step of a pair that isn't in order would make a hole.
                let (_, e) = pick(px, holes, &pal[..1], m, false);
                let mut idx = [0u8; 16];
                (0..16).filter(|i| holes >> i & 1 == 1).for_each(|i| idx[i] = 3);
                (idx, e)
            } else {
                pick(px, holes, if three { &pal[..3] } else { &pal }, m, dither)
            };
            if best.as_ref().is_none_or(|b| e < b.0) {
                best = Some((e, c0, c1, idx));
            }
            match fit(px, &idx, holes, share) {
                Some(f) => (e0, e1) = f,
                None => break,
            }
        }
    }
    let (_, c0, c1, idx) = best.expect("one try at least");
    let bits = idx.iter().enumerate().fold(0u32, |b, (i, v)| b | (*v as u32 & 3) << (2 * i));
    let mut out = [0u8; 8];
    out[..2].copy_from_slice(&c0.to_le_bytes());
    out[2..4].copy_from_slice(&c1.to_le_bytes());
    out[4..].copy_from_slice(&bits.to_le_bytes());
    out
}

/// BC2's alpha: four bits a pixel.
pub fn alpha4(a: &[f32; 16], dither: bool) -> [u8; 8] {
    let mut carry = [0f32; 16];
    let mut bits = 0u64;
    for i in 0..16 {
        let want = a[i] + carry[i];
        let q = (want / 17.0).round().clamp(0.0, 15.0);
        bits |= (q as u64) << (4 * i);
        if dither {
            let off = want - q * 17.0;
            let (x, y) = (i % 4, i / 4);
            for (dx, dy, f) in [(1i32, 0i32, 7.0 / 16.0), (-1, 1, 3.0 / 16.0), (0, 1, 5.0 / 16.0), (1, 1, 1.0 / 16.0)] {
                let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                if (0..4).contains(&nx) && ny < 4 {
                    carry[ny as usize * 4 + nx as usize] += off * f;
                }
            }
        }
    }
    bits.to_le_bytes()
}

// ---- BC3's alpha, BC4 and BC5: one channel ----

/// One channel in 8 bytes: eight steps between two ends, or six and the channel's two extremes.
/// `signed`: the values run from -127 to 127 (snorm), else 0 to 255.
pub fn channel(v: &[f32; 16], signed: bool) -> [u8; 8] {
    let (lo_end, hi_end) = if signed { (-127.0f32, 127.0f32) } else { (0.0, 255.0) };
    let v = v.map(|x| x.clamp(lo_end, hi_end));
    let steps = |e0: f32, e1: f32, eight: bool| -> [f32; 8] {
        if eight {
            std::array::from_fn(|i| match i {
                0 => e0,
                1 => e1,
                _ => ((8 - i) as f32 * e0 + (i - 1) as f32 * e1) / 7.0,
            })
        } else {
            std::array::from_fn(|i| match i {
                0 => e0,
                1 => e1,
                6 => lo_end,
                7 => hi_end,
                _ => ((6 - i) as f32 * e0 + (i - 1) as f32 * e1) / 5.0,
            })
        }
    };
    let assign = |pal: &[f32; 8]| -> ([u8; 16], f32) {
        let mut idx = [0u8; 16];
        let mut e = 0.0;
        for i in 0..16 {
            let (j, d) = pal.iter().enumerate().map(|(j, p)| (j, (v[i] - p).abs())).fold((0, f32::MAX), |a, b| if b.1 < a.1 { b } else { a });
            idx[i] = j as u8;
            e += d * d;
        }
        (idx, e)
    };
    let q = |x: f32| x.round().clamp(lo_end, hi_end);
    let (lo, hi) = v.iter().fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(*x), b.max(*x)));
    let mut tries = vec![];
    // Eight steps: the first end is the larger.
    let (mut e0, mut e1) = (hi, lo);
    for _ in 0..3 {
        let (a, b) = (q(e0), q(e1));
        if a > b {
            let pal = steps(a, b, true);
            let (idx, e) = assign(&pal);
            tries.push((e, a, b, idx));
            // Least squares for the two ends, from the steps the pixels took.
            let (mut aa, mut ab, mut bb, mut ax, mut bx) = (0f32, 0f32, 0f32, 0f32, 0f32);
            for i in 0..16 {
                let t = match idx[i] {
                    0 => 1.0,
                    1 => 0.0,
                    k => (8 - k) as f32 / 7.0,
                };
                aa += t * t;
                ab += t * (1.0 - t);
                bb += (1.0 - t) * (1.0 - t);
                ax += t * v[i];
                bx += (1.0 - t) * v[i];
            }
            let det = aa * bb - ab * ab;
            if det.abs() < 1e-6 {
                break;
            }
            (e0, e1) = ((ax * bb - bx * ab) / det, (bx * aa - ax * ab) / det);
        } else {
            // All one value: either way gives it.
            let pal = steps(a, a, false);
            let (idx, e) = assign(&pal);
            tries.push((e, a, a, idx));
            break;
        }
    }
    // Six steps and the two extremes: the ends are what lies between.
    let inner: Vec<f32> = v.iter().copied().filter(|x| *x != lo_end && *x != hi_end).collect();
    if !inner.is_empty() {
        let (a, b) = inner.iter().fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(*x), b.max(*x)));
        let (a, b) = (q(a), q(b));
        let pal = steps(a, b, false);
        let (idx, e) = assign(&pal);
        tries.push((e, a, b, idx));
    }
    let (_, a, b, idx) = tries.into_iter().fold(None::<(f32, f32, f32, [u8; 16])>, |best, t| if best.as_ref().is_none_or(|b| t.0 < b.0) { Some(t) } else { best }).expect("one try at least");
    let byte = |x: f32| if signed { (x as i8) as u8 } else { x as u8 };
    let bits = idx.iter().enumerate().fold(0u64, |b, (i, v)| b | (*v as u64) << (3 * i));
    let mut out = [0u8; 8];
    out[0] = byte(a);
    out[1] = byte(b);
    out[2..].copy_from_slice(&bits.to_le_bytes()[..6]);
    out
}

// ---- BC7 ----

/// Bits written from the lowest up.
struct Bits(u128, u32);

impl Bits {
    fn put(&mut self, v: u32, n: u32) {
        self.0 |= ((v as u128) & ((1u128 << n) - 1)) << self.1;
        self.1 += n;
    }
}

fn mix(a: i32, b: i32, w: i32) -> i32 {
    ((64 - w) * a + w * b + 32) >> 6
}

/// Mode 6: red, green, blue and alpha between two ends of 7 bits and a shared lowest bit each,
/// in 16 steps.
fn bc7_mode6(px: &[[f32; 4]; 16], rounds: usize) -> (f32, u128) {
    let w = [1.0f32; 4];
    let (mut a, mut b) = ends(px, w);
    let mut best: Option<(f32, [i32; 4], [i32; 4], [u8; 16], u32, u32)> = None;
    for round in 0..=rounds {
        for (p0, p1) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
            let q = |c: [f32; 4], p: i32| c.map(|v| (((v - p as f32) / 2.0).round().clamp(0.0, 127.0) as i32) << 1 | p);
            let (e0, e1) = (q(a, p0), q(b, p1));
            let pal: [[i32; 4]; 16] = std::array::from_fn(|i| std::array::from_fn(|k| mix(e0[k], e1[k], W4[i])));
            let mut idx = [0u8; 16];
            let mut e = 0.0;
            for i in 0..16 {
                let (j, d) = pal.iter().enumerate().map(|(j, c)| (j, (0..4).map(|k| (px[i][k] - c[k] as f32).powi(2)).sum::<f32>())).fold((0, f32::MAX), |x, y| if y.1 < x.1 { y } else { x });
                idx[i] = j as u8;
                e += d;
            }
            if best.as_ref().is_none_or(|b| e < b.0) {
                best = Some((e, e0, e1, idx, p0 as u32, p1 as u32));
            }
        }
        if round == rounds {
            break;
        }
        // Least squares from the best steps so far.
        let idx = best.as_ref().expect("tried").3;
        let (mut aa, mut ab, mut bb) = (0f32, 0f32, 0f32);
        let (mut ax, mut bx) = ([0f32; 4], [0f32; 4]);
        for i in 0..16 {
            let t = 1.0 - W4[idx[i] as usize] as f32 / 64.0;
            aa += t * t;
            ab += t * (1.0 - t);
            bb += (1.0 - t) * (1.0 - t);
            (0..4).for_each(|k| {
                ax[k] += t * px[i][k];
                bx[k] += (1.0 - t) * px[i][k];
            });
        }
        let det = aa * bb - ab * ab;
        if det.abs() < 1e-6 {
            break;
        }
        a = std::array::from_fn(|k| ((ax[k] * bb - bx[k] * ab) / det).clamp(0.0, 255.0));
        b = std::array::from_fn(|k| ((bx[k] * aa - ax[k] * ab) / det).clamp(0.0, 255.0));
    }
    let (e, mut e0, mut e1, mut idx, mut p0, mut p1) = best.expect("tried");
    // The first pixel's step has no top bit: where it would, the ends change places.
    if idx[0] >= 8 {
        std::mem::swap(&mut e0, &mut e1);
        std::mem::swap(&mut p0, &mut p1);
        idx = idx.map(|i| 15 - i);
    }
    let mut out = Bits(0, 0);
    out.put(1 << 6, 7);
    for k in 0..4 {
        out.put((e0[k] >> 1) as u32, 7);
        out.put((e1[k] >> 1) as u32, 7);
    }
    out.put(p0, 1);
    out.put(p1, 1);
    for (i, v) in idx.iter().enumerate() {
        out.put(*v as u32, if i == 0 { 3 } else { 4 });
    }
    debug_assert_eq!(out.1, 128);
    (e, out.0)
}

/// Mode 5: red, green and blue between two ends of 7 bits, alpha apart between two of 8, each in
/// four steps; `turn` swaps alpha with one of the others first, which then goes on its own.
fn bc7_mode5(px: &[[f32; 4]; 16], turn: usize) -> (f32, u128) {
    let swap = |p: [f32; 4]| {
        let mut p = p;
        if turn > 0 {
            p.swap(3, turn - 1);
        }
        p
    };
    let q: Vec<[f32; 4]> = px.iter().map(|p| swap(*p)).collect();
    let rgb: Vec<[f32; 3]> = q.iter().map(|p| [p[0], p[1], p[2]]).collect();
    let (a, b) = ends(&rgb, [1.0; 3]);
    let c7 = |c: [f32; 3]| c.map(|v| ((v / 255.0 * 127.0).round().clamp(0.0, 127.0)) as i32);
    let (mut c0, mut c1) = (c7(a), c7(b));
    let to8 = |v: i32| (v << 1) | (v >> 6);
    let (lo, hi) = q.iter().fold((f32::MAX, f32::MIN), |(l, h), p| (l.min(p[3]), h.max(p[3])));
    let (mut a0, mut a1) = (lo.round() as i32, hi.round() as i32);
    let pick_steps = |pal: &[[f32; 3]; 4], i: usize| (0..4).map(|j| (j, (0..3).map(|k| (rgb[i][k] - pal[j][k]).powi(2)).sum::<f32>())).fold((0, f32::MAX), |x, y| if y.1 < x.1 { y } else { x });
    let pal: [[f32; 3]; 4] = std::array::from_fn(|j| std::array::from_fn(|k| mix(to8(c0[k]), to8(c1[k]), W2[j]) as f32));
    let apal: [f32; 4] = std::array::from_fn(|j| mix(a0, a1, W2[j]) as f32);
    let mut ci = [0u8; 16];
    let mut ai = [0u8; 16];
    let mut e = 0.0;
    for i in 0..16 {
        let (j, d) = pick_steps(&pal, i);
        ci[i] = j as u8;
        let (k, da) = (0..4).map(|k| (k, (q[i][3] - apal[k]).powi(2))).fold((0, f32::MAX), |x, y| if y.1 < x.1 { y } else { x });
        ai[i] = k as u8;
        e += d + da;
    }
    if ci[0] >= 2 {
        std::mem::swap(&mut c0, &mut c1);
        ci = ci.map(|i| 3 - i);
    }
    if ai[0] >= 2 {
        std::mem::swap(&mut a0, &mut a1);
        ai = ai.map(|i| 3 - i);
    }
    let mut out = Bits(0, 0);
    out.put(1 << 5, 6);
    out.put(turn as u32, 2);
    for k in 0..3 {
        out.put(c0[k] as u32, 7);
        out.put(c1[k] as u32, 7);
    }
    out.put(a0 as u32, 8);
    out.put(a1 as u32, 8);
    for (i, v) in ci.iter().enumerate() {
        out.put(*v as u32, if i == 0 { 1 } else { 2 });
    }
    for (i, v) in ai.iter().enumerate() {
        out.put(*v as u32, if i == 0 { 1 } else { 2 });
    }
    debug_assert_eq!(out.1, 128);
    (e, out.0)
}

/// How long BC6H and BC7 may take: 0 Fast, 1 Medium, 2 Slow.
pub fn bc7(px: &Block, speed: u8) -> [u8; 16] {
    let f: [[f32; 4]; 16] = px.map(|p| p.map(|v| v as f32));
    let mut best = bc7_mode6(&f, [0, 2, 4][speed.min(2) as usize]);
    if speed >= 1 {
        for turn in if speed >= 2 { 0..4 } else { 0..1 } {
            let t = bc7_mode5(&f, turn);
            if t.0 < best.0 {
                best = t;
            }
        }
    }
    best.1.to_le_bytes()
}

// ---- BC6H ----

/// A float's 16-bit form, rounded to nearest; 0 to 1 only, which is all a picture here holds.
pub fn half(v: f32) -> u16 {
    let v = v.clamp(0.0, 65504.0);
    if v < 6.1035e-5 {
        return (v / 5.9604645e-8).round() as u16;
    }
    let b = v.to_bits();
    let e = ((b >> 23) & 255) as i32 - 127 + 15;
    let m = b & 0x7f_ffff;
    let h = ((e as u32) << 10) + (m >> 13) + ((m >> 12) & 1);
    h.min(0x7bff) as u16
}

fn half_value(h: u16) -> f32 {
    let (e, m) = ((h >> 10) & 31, (h & 1023) as f32);
    if e == 0 { m * 5.9604645e-8 } else { (1.0 + m / 1024.0) * 2f32.powi(e as i32 - 15) }
}

/// Mode 11: red, green and blue between two ends of 10 bits, in 16 steps, unsigned. The steps are
/// taken between the halves' bit patterns as numbers, as BC6H does, which is nearly the logarithm
/// of the light: so the ends are fitted there with each pixel weighed by how much a step there
/// changes its light, and each pixel takes the step nearest its light.
pub fn bc6h(px: &[[f32; 3]; 16], speed: u8) -> [u8; 16] {
    // What the decoder gives for an end, and for a step between two.
    let unq = |e: i32| match e {
        0 => 0,
        1023 => 0xffff,
        _ => ((e << 16) + 0x8000) >> 10,
    };
    let finish = |v: i32| ((v * 31) >> 6) as u16;
    let v = px.map(|p| p.map(|x| x.clamp(0.0, 1.0)));
    // The numbers the steps are taken between, and how much light a step of them is worth.
    let u: [[f32; 3]; 16] = v.map(|p| p.map(|x| half(x) as f32 * 64.0 / 31.0));
    let wt: [[f32; 3]; 16] = v.map(|p| p.map(|x| x.max(1.0 / 255.0).powi(2)));
    let pw: [f32; 16] = wt.map(|w| (w[0] + w[1] + w[2]) / 3.0);
    let total: f32 = pw.iter().sum();
    let mean: [f32; 3] = std::array::from_fn(|k| (0..16).map(|i| pw[i] * u[i][k]).sum::<f32>() / total);
    let mut cov = [[0f32; 3]; 3];
    for i in 0..16 {
        let d: [f32; 3] = std::array::from_fn(|k| u[i][k] - mean[k]);
        (0..3).for_each(|a| (0..3).for_each(|b| cov[a][b] += pw[i] * d[a] * d[b]));
    }
    let mut dir = [0.1f32; 3];
    if let Some(k) = (0..3).max_by(|a, b| cov[*a][*a].total_cmp(&cov[*b][*b])) {
        dir[k] = 1.0;
    }
    for _ in 0..8 {
        let n: [f32; 3] = std::array::from_fn(|a| (0..3).map(|b| cov[a][b] * dir[b]).sum());
        let len = n.iter().map(|x| x * x).sum::<f32>().sqrt();
        if len < 1e-9 {
            break;
        }
        dir = n.map(|x| x / len);
    }
    // Where to start: where the pixels that count reach along that line; where all of them reach
    // along the line through them as they are; and each channel's lowest and highest. The first misses
    // what is nearly black beside what is bright, which the others catch.
    let t = |p: &[f32; 3], c: &[f32; 3], d: &[f32; 3]| (0..3).map(|k| (p[k] - c[k]) * d[k]).sum::<f32>();
    let reach = |c: [f32; 3], d: [f32; 3], all: bool| -> ([f32; 3], [f32; 3]) {
        let (lo, hi) = (0..16).filter(|i| all || pw[*i] >= total / 16.0 * 0.05).map(|i| t(&u[i], &c, &d)).fold((f32::MAX, f32::MIN), |(l, h), x| (l.min(x), h.max(x)));
        (std::array::from_fn(|k| c[k] + hi * d[k]), std::array::from_fn(|k| c[k] + lo * d[k]))
    };
    let plain: [f32; 3] = std::array::from_fn(|k| u.iter().map(|p| p[k]).sum::<f32>() / 16.0);
    let mut cov = [[0f32; 3]; 3];
    for p in &u {
        (0..3).for_each(|a| (0..3).for_each(|b| cov[a][b] += (p[a] - plain[a]) * (p[b] - plain[b])));
    }
    let mut line = dir;
    for _ in 0..8 {
        let n: [f32; 3] = std::array::from_fn(|a| (0..3).map(|b| cov[a][b] * line[b]).sum());
        let len = n.iter().map(|x| x * x).sum::<f32>().sqrt();
        if len < 1e-9 {
            break;
        }
        line = n.map(|x| x / len);
    }
    let low: [f32; 3] = std::array::from_fn(|k| u.iter().map(|p| p[k]).fold(f32::MAX, f32::min));
    let high: [f32; 3] = std::array::from_fn(|k| u.iter().map(|p| p[k]).fold(f32::MIN, f32::max));
    let starts = [reach(mean, dir, false), reach(plain, line, true), (high, low)];
    let q = |c: [f32; 3]| c.map(|x| ((x - 32.0) / 64.0).round().clamp(0.0, 1023.0) as i32);
    let mut best: Option<(f32, [i32; 3], [i32; 3], [u8; 16])> = None;
    let rounds = [0, 2, 4][speed.min(2) as usize];
    for (mut a, mut b) in starts {
        let mut mine: Option<(f32, [u8; 16])> = None;
        for round in 0..=rounds {
            let (e0, e1) = (q(a), q(b));
            let pal: [[f32; 3]; 16] = std::array::from_fn(|i| std::array::from_fn(|k| half_value(finish(mix(unq(e0[k]), unq(e1[k]), W4[i])))));
            let mut idx = [0u8; 16];
            let mut e = 0.0;
            for i in 0..16 {
                let (j, d) = pal.iter().enumerate().map(|(j, c)| (j, (0..3).map(|k| (v[i][k] - c[k]).powi(2)).sum::<f32>())).fold((0, f32::MAX), |x, y| if y.1 < x.1 { y } else { x });
                idx[i] = j as u8;
                e += d;
            }
            if best.as_ref().is_none_or(|b| e < b.0) {
                best = Some((e, e0, e1, idx));
            }
            if mine.as_ref().is_none_or(|m| e < m.0) {
                mine = Some((e, idx));
            }
            if round == rounds {
                break;
            }
            // Least squares for each channel's two ends, each pixel weighed as above.
            let idx = mine.as_ref().expect("tried").1;
            for k in 0..3 {
                let (mut aa, mut ab, mut bb, mut ax, mut bx) = (0f32, 0f32, 0f32, 0f32, 0f32);
                for i in 0..16 {
                    let (s, w) = (1.0 - W4[idx[i] as usize] as f32 / 64.0, wt[i][k]);
                    aa += w * s * s;
                    ab += w * s * (1.0 - s);
                    bb += w * (1.0 - s) * (1.0 - s);
                    ax += w * s * u[i][k];
                    bx += w * (1.0 - s) * u[i][k];
                }
                let det = aa * bb - ab * ab;
                if det.abs() > 1e-12 {
                    a[k] = (ax * bb - bx * ab) / det;
                    b[k] = (bx * aa - ax * ab) / det;
                }
            }
        }
    }
    let (_, mut e0, mut e1, mut idx) = best.expect("tried");
    if idx[0] >= 8 {
        std::mem::swap(&mut e0, &mut e1);
        idx = idx.map(|i| 15 - i);
    }
    let mut out = Bits(0, 0);
    out.put(0b00011, 5);
    for e in [e0, e1] {
        for v in e {
            out.put(v as u32, 10);
        }
    }
    for (i, v) in idx.iter().enumerate() {
        out.put(*v as u32, if i == 0 { 3 } else { 4 });
    }
    debug_assert_eq!(out.1, 128);
    out.0.to_le_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Blocks of every kind: flat, a ramp, noise, two colours, see-through parts.
    fn blocks() -> Vec<Block> {
        let mut seed = 7u32;
        let mut rnd = || {
            seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
            (seed >> 16) as u8
        };
        let mut out = vec![[[90, 140, 200, 255]; 16]];
        out.push(std::array::from_fn(|i| [(i * 16) as u8, 255 - (i * 12) as u8, 60, 255]));
        out.push(std::array::from_fn(|i| [(i * 16) as u8, (i * 16) as u8, (i * 16) as u8, (255 - i * 16) as u8]));
        out.push(std::array::from_fn(|i| if i % 4 < 2 { [250, 20, 20, 255] } else { [20, 20, 250, 255] }));
        out.push(std::array::from_fn(|i| if i < 8 { [200, 180, 40, 0] } else { [200, 180, 40, 255] }));
        // Bright beside nearly black.
        out.push(std::array::from_fn(|i| if i % 4 == 0 { [255, 160, 170, 255] } else { [(i % 4 * 3) as u8, (i % 4 * 3) as u8, (i % 4 * 3) as u8, 255] }));
        for _ in 0..40 {
            let base = [rnd(), rnd(), rnd()];
            out.push(std::array::from_fn(|_| {
                let j = rnd() as i32 / 8 - 16;
                [base[0].saturating_add_signed(j as i8), base[1].saturating_add_signed(j as i8), base[2].saturating_add_signed((j / 2) as i8), 255]
            }));
            out.push(std::array::from_fn(|_| [rnd(), rnd(), rnd(), rnd()]));
        }
        out
    }

    fn psnr(a: &[u8], b: &[u8]) -> f64 {
        let mse = a.iter().zip(b).map(|(x, y)| (*x as f64 - *y as f64).powi(2)).sum::<f64>() / a.len() as f64;
        if mse == 0.0 { 99.0 } else { 10.0 * (255.0f64 * 255.0 / mse).log10() }
    }

    /// Each kind of block as another's decoder reads it: no worse than such blocks should be.
    #[test]
    fn read_back_by_another() {
        // Noise is no picture: the blocks a picture has are the rest.
        let all: Vec<Block> = blocks().into_iter().enumerate().filter(|(i, _)| *i < 6 || i % 2 == 0).map(|(_, b)| b).collect();
        let (mut want, mut got1, mut got3, mut got4, mut got7a, mut got7b, mut got6) = (vec![], vec![], vec![], vec![], vec![], vec![], vec![]);
        for b in &all {
            let opaque = b.iter().all(|p| p[3] == 255);
            let rgb = b.map(|p| [p[0] as f32, p[1] as f32, p[2] as f32]);
            let mut out = [0u8; 64];
            if opaque {
                bcdec_rs::bc1(&color(&rgb, 0, true, Metric::UNIFORM, false), &mut out, 16);
                got1.extend(out.chunks(4).flat_map(|p| p[..3].to_vec()));
                want.extend(b.iter().flat_map(|p| p[..3].to_vec()));
                let mut h = [0u16; 48];
                bcdec_rs::bc6h_half(&bc6h(&b.map(|p| [p[0] as f32 / 255.0, p[1] as f32 / 255.0, p[2] as f32 / 255.0]), 1), &mut h, 12, false);
                got6.extend(h.iter().map(|v| ((half_back(*v) * 255.0).round().clamp(0.0, 255.0)) as u8));
            }
            let mut blk = [0u8; 16];
            blk[..8].copy_from_slice(&channel(&b.map(|p| p[3] as f32), false));
            blk[8..].copy_from_slice(&color(&rgb, 0, false, Metric::UNIFORM, false));
            bcdec_rs::bc3(&blk, &mut out, 16);
            got3.extend(out.iter().copied());
            let mut one = [0u8; 16];
            bcdec_rs::bc4(&channel(&b.map(|p| p[0] as f32), false), &mut one, 4, false);
            got4.extend(one.iter().copied());
            bcdec_rs::bc7(&bc7(b, 0), &mut out, 16);
            got7a.extend(out.iter().copied());
            bcdec_rs::bc7(&bc7(b, 2), &mut out, 16);
            got7b.extend(out.iter().copied());
        }
        let every: Vec<u8> = all.iter().flat_map(|b| b.iter().flatten().copied().collect::<Vec<_>>()).collect();
        let reds: Vec<u8> = all.iter().flat_map(|b| b.iter().map(|p| p[0]).collect::<Vec<_>>()).collect();
        let (p1, p3, p4, p7a, p7b, p6) = (psnr(&want, &got1), psnr(&every, &got3), psnr(&reds, &got4), psnr(&every, &got7a), psnr(&every, &got7b), psnr(&want, &got6));
        println!("BC1 {p1:.1} dB, BC3 {p3:.1}, BC4 {p4:.1}, BC7 fast {p7a:.1}, slow {p7b:.1}, BC6H {p6:.1}");
        assert!(p1 > 36.0 && p3 > 36.0 && p4 > 40.0 && p7a > 40.0 && p7b >= p7a && p6 > 36.0, "BC1 {p1} BC3 {p3} BC4 {p4} BC7 {p7a} {p7b} BC6H {p6}");
        // Bright beside nearly black, where BC6H's steps are far apart.
        let edge = &all[5];
        let mut h = [0u16; 48];
        bcdec_rs::bc6h_half(&bc6h(&edge.map(|p| [p[0] as f32 / 255.0, p[1] as f32 / 255.0, p[2] as f32 / 255.0]), 0), &mut h, 12, false);
        let off = (0..48).map(|i| ((half_back(h[i]) * 255.0).round() - edge[i / 3][i % 3] as f32).abs()).fold(0f32, f32::max);
        assert!(off <= 6.0, "BC6H off by {off}");
        // A flat block is given back as it was, or within a step of 5:6:5.
        let flat = &all[0];
        let mut out = [0u8; 64];
        bcdec_rs::bc7(&bc7(flat, 1), &mut out, 16);
        assert!(out.chunks(4).all(|p| p.iter().zip(flat[0]).all(|(a, b)| a.abs_diff(b) <= 1)), "{:?}", &out[..4]);
        bcdec_rs::bc1(&color(&flat.map(|p| [p[0] as f32, p[1] as f32, p[2] as f32]), 0, true, Metric::PERCEPTUAL, true), &mut out, 16);
        assert!(out.chunks(4).all(|p| p[..3].iter().zip(flat[0]).all(|(a, b)| a.abs_diff(b) <= 4)), "{:?}", &out[..4]);
    }

    fn half_back(h: u16) -> f32 {
        half_value(h)
    }

    #[test]
    fn holes_and_signs() {
        // BC1 with see-through pixels: those are the hole, the rest their colour.
        let b: [[f32; 3]; 16] = std::array::from_fn(|i| [(i * 10) as f32, 100.0, 50.0]);
        let mut out = [0u8; 64];
        bcdec_rs::bc1(&color(&b, 0b1010_0000_0000_0101, false, Metric::PERCEPTUAL, true), &mut out, 16);
        for i in 0..16 {
            let hole = 0b1010_0000_0000_0101u16 >> i & 1 == 1;
            assert_eq!(out[i * 4 + 3] == 0, hole, "pixel {i}");
        }
        // Signed: -127 to 127 back as they were, near enough.
        let v: [f32; 16] = std::array::from_fn(|i| i as f32 * 16.0 - 127.0);
        let mut one = [0u8; 16];
        bcdec_rs::bc4(&channel(&v, true), &mut one, 4, true);
        for i in 0..16 {
            assert!((one[i] as i8 as f32 - v[i]).abs() <= 10.0, "{i}: {} {}", one[i] as i8, v[i]);
        }
        // BC2's alpha in four bits.
        let a: [f32; 16] = std::array::from_fn(|i| i as f32 * 17.0);
        let mut blk = [0u8; 16];
        blk[..8].copy_from_slice(&alpha4(&a, false));
        blk[8..].copy_from_slice(&color(&b, 0, false, Metric::UNIFORM, false));
        bcdec_rs::bc2(&blk, &mut out, 16);
        assert!((0..16).all(|i| out[i * 4 + 3] == (i * 17) as u8));
    }
}
