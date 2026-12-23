//! Chance that can be had again: numbers that look like it, and the smooth noise clouds are made of.
//!
//! The noise is Ken Perlin's (1985): every crossing of a grid has a slope of its own, and between
//! the crossings these pass smoothly into one another.

use std::sync::LazyLock;

/// The golden ratio's part after the point, in 64 bits.
pub const GOLDEN: u64 = 0x9e37_79b9_7f4a_7c15;

/// Numbers that look like chance, the same for the same start (splitmix64, public domain).
#[inline(always)]
pub fn scatter(v: u64) -> u64 {
    let v = v.wrapping_add(GOLDEN);
    let v = (v ^ v >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let v = (v ^ v >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
    v ^ v >> 31
}

/// One number for each place, others for another seed.
#[inline(always)]
pub fn place(seed: u64, x: i32, y: i32) -> u64 {
    scatter(((x as u32 as u64) << 32 | y as u32 as u64) ^ seed.wrapping_mul(GOLDEN))
}

/// The lower half of such a number, from 0 to 1.
#[inline(always)]
pub fn low(h: u64) -> f32 {
    (h as u32 >> 8) as f32 * (1.0 / (1 << 24) as f32)
}

#[inline(always)]
pub fn high(h: u64) -> f32 {
    (h >> 40) as f32 * (1.0 / (1 << 24) as f32)
}

/// All the directions a slope can have; all are as steep.
static SLOPES: LazyLock<[[f32; 2]; 256]> = LazyLock::new(|| {
    std::array::from_fn(|i| {
        let a = (i as f64 + 0.5) / 256.0 * std::f64::consts::TAU;
        [a.cos() as f32, a.sin() as f32]
    })
});

#[cfg(feature = "gpu")]
pub(crate) fn slopes() -> &'static [[f32; 2]; 256] {
    &SLOPES
}

/// How it passes from one crossing to the next: the softer way of 2002 or the one of 1985.
#[inline(always)]
fn ease<const SOFT: bool>(t: f32) -> f32 {
    if SOFT { t * t * t * (t * (t * 6.0 - 15.0) + 10.0) } else { t * t * (3.0 - 2.0 * t) }
}

/// The noise at one place. Between -0.71 and 0.71, and 0 at every crossing.
#[inline]
pub fn at(seed: u64, x: f64, y: f64) -> f32 {
    let (xi, yi) = (x.floor(), y.floor());
    let (fx, fy) = ((x - xi) as f32, (y - yi) as f32);
    let (xi, yi) = (xi as i32, yi as i32);
    let slopes = &*SLOPES;
    let dot = |i: i32, j: i32| {
        let s = slopes[(place(seed, xi.wrapping_add(i), yi.wrapping_add(j)) >> 56) as usize];
        s[0] * (fx - i as f32) + s[1] * (fy - j as f32)
    };
    let (u, v) = (ease::<true>(fx), ease::<true>(fy));
    let (a, b) = (dot(0, 0), dot(0, 1));
    let (a, b) = (a + (dot(1, 0) - a) * u, b + (dot(1, 1) - b) * u);
    a + (b - a) * v
}

/// The same along a row, from `x` on in equal steps: `put` is handed every place and what is there.
pub fn row<const SOFT: bool>(seed: u64, x: f64, y: f64, step: f64, to: &mut [f32], put: impl Fn(&mut f32, f32)) {
    let slopes = &*SLOPES;
    let yi = y.floor();
    let fy = (y - yi) as f32;
    let v = ease::<SOFT>(fy);
    let yi = yi as i32;
    // Between the two crossings above one another: how it rises to the right, and where it starts.
    let side = |xi: i32| {
        let [a, b] = [0, 1].map(|j| slopes[(place(seed, xi, yi.wrapping_add(j)) >> 56) as usize]);
        let (low, high) = (a[1] * fy, b[1] * (fy - 1.0));
        (a[0] + (b[0] - a[0]) * v, low + (high - low) * v)
    };
    let mut i = 0;
    let mut before: Option<(i32, (f32, f32))> = None;
    while i < to.len() {
        let px = x + i as f64 * step;
        let cell = px.floor();
        let n = (((cell + 1.0 - px) / step).ceil().max(1.0).min((to.len() - i) as f64)) as usize;
        let xi = cell as i32;
        let left = match before {
            Some((at, s)) if at == xi => s,
            _ => side(xi),
        };
        let right = side(xi.wrapping_add(1));
        before = Some((xi.wrapping_add(1), right));
        let (start, step) = ((px - cell) as f32, step as f32);
        for (k, t) in to[i..i + n].iter_mut().enumerate() {
            let fx = (start + k as f32 * step).min(1.0);
            let a = left.0 * fx + left.1;
            let b = right.0 * (fx - 1.0) + right.1;
            put(t, a + (b - a) * ease::<SOFT>(fx));
        }
        i += n;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_as_places() {
        for step in [0.004, 0.21, 1.0, 3.7] {
            let mut to = vec![0.0; 300];
            row::<true>(9, -2.3, 5.4, step, &mut to, |t, v| *t = v);
            for (i, v) in to.iter().enumerate() {
                assert!((v - at(9, -2.3 + i as f64 * step, 5.4)).abs() < 1e-4, "{step} {i}");
            }
        }
    }

    #[test]
    fn smooth_and_even() {
        let v: Vec<f32> = (0..90_000).map(|i| at(4, (i % 300) as f64 * 0.13, (i / 300) as f64 * 0.13)).collect();
        let mean = v.iter().sum::<f32>() / v.len() as f32;
        assert!(mean.abs() < 0.02 && v.iter().all(|v| v.abs() <= 0.71) && v.iter().any(|v| *v > 0.5) && v.iter().any(|v| *v < -0.5));
        assert!(v.chunks(300).all(|r| r.windows(2).all(|p| (p[0] - p[1]).abs() < 0.3)));
        assert_eq!((at(4, 3.0, 8.0), at(4, -3.0, 0.0)), (0.0, 0.0));
        assert!(at(4, 3.4, 8.1) != at(5, 3.4, 8.1));
    }
}
