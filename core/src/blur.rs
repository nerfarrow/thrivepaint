//! The soft blur (Gaussian) and plain averages, for a grid of numbers. A narrow soft blur is worked
//! out as it is. For a wide one, three averages over a sliding window come close to the real curve
//! (an eighth lower at its very top, as wide) and take no longer however wide it is.

use crate::light::V4;
use rayon::prelude::*;

/// What can be blurred: a number, or a color.
pub trait Num: Copy + Default + Send + Sync + std::ops::Add<Output = Self> + std::ops::Mul<f32, Output = Self> {
    /// Sums that slide along are kept twice as fine: what rounding leaves behind would glow in the dark.
    type Sum: Copy + Default + Send;
    fn put(self, s: &mut Self::Sum);
    fn take(self, s: &mut Self::Sum);
    fn of(s: &Self::Sum, k: f64) -> Self;
}

impl Num for f32 {
    type Sum = f64;
    #[inline(always)]
    fn put(self, s: &mut f64) {
        *s += self as f64;
    }
    #[inline(always)]
    fn take(self, s: &mut f64) {
        *s -= self as f64;
    }
    #[inline(always)]
    fn of(s: &f64, k: f64) -> f32 {
        (s * k) as f32
    }
}

impl Num for V4 {
    type Sum = [f64; 4];
    #[inline(always)]
    fn put(self, s: &mut [f64; 4]) {
        (0..4).for_each(|i| s[i] += self.0[i] as f64);
    }
    #[inline(always)]
    fn take(self, s: &mut [f64; 4]) {
        (0..4).for_each(|i| s[i] -= self.0[i] as f64);
    }
    #[inline(always)]
    fn of(s: &[f64; 4], k: f64) -> V4 {
        V4([(s[0] * k) as f32, (s[1] * k) as f32, (s[2] * k) as f32, (s[3] * k) as f32])
    }
}

/// How far each average reaches, and how much the two values just past that count for.
fn reach(sigma: f32) -> (usize, f32) {
    let s = (sigma as f64).powi(2) / 3.0;
    let r = (((12.0 * s + 1.0).sqrt() - 1.0) / 2.0).floor();
    let a = (2.0 * r + 1.0) * (r * (r + 1.0) - 3.0 * s) / (6.0 * (s - (r + 1.0).powi(2)));
    (r as usize, a as f32)
}

/// How far from a value others still make a difference to it.
pub fn margin(sigma: f32) -> i32 {
    3 * (reach(sigma).0 as i32 + 1)
}

/// Rows of values that get blurred, `w` wide. Past the edges the last value goes on; `soften` does
/// that three times over, so whoever needs it exact there brings what lies beyond along.
pub struct Rows<T> {
    pub v: Vec<T>,
    pub w: usize,
    spare: Vec<T>,
    /// On all threads, or on this one alone.
    all: bool,
}

/// So many rows make one piece of work.
const ROWS: usize = 32;

impl<T: Num> Rows<T> {
    pub fn new(v: Vec<T>, w: usize, all: bool) -> Rows<T> {
        Rows { v, w, spare: vec![], all }
    }

    /// Another size, for values that are all still to come. The room it has is used again.
    pub fn sized(&mut self, w: usize, h: usize) {
        self.w = w;
        self.v.resize(w * h, T::default());
    }

    fn pieces(v: &mut [T], n: usize, all: bool, f: impl Fn(usize, &mut [T]) + Sync) {
        if all { v.par_chunks_mut(n).enumerate().for_each(|(i, c)| f(i, c)) } else { v.chunks_mut(n).enumerate().for_each(|(i, c)| f(i, c)) }
    }

    fn none(&self) -> bool {
        self.v.is_empty() || self.w == 0
    }

    /// The soft blur as three averages.
    pub fn soften(&mut self, sigma: f32) {
        if !self.none() && sigma >= 0.01 {
            let (r, a) = reach(sigma);
            self.averages(r, a, 3);
        }
    }

    /// The same, closer to the real curve where that shows.
    pub fn gauss(&mut self, sigma: f32) {
        if sigma > NARROW {
            return self.soften(sigma);
        }
        if self.none() || sigma < 0.01 {
            return;
        }
        let k = &bell(sigma)[..];
        let (r, w) = (k.len() - 1, self.w);
        Self::pieces(&mut self.v, w * ROWS, self.all, |_, rows| {
            let mut wide = vec![T::default(); w + 2 * r];
            for row in rows.chunks_mut(w) {
                wide[..r].fill(row[0]);
                wide[r..][..w].copy_from_slice(row);
                wide[w + r..].fill(row[w - 1]);
                for (x, p) in row.iter_mut().enumerate() {
                    let near = &wide[x..][..2 * r + 1];
                    let mut sum = near[r] * k[0];
                    for i in 1..=r {
                        sum = sum + (near[r - i] + near[r + i]) * k[i];
                    }
                    *p = sum;
                }
            }
        });
        self.spare.resize(self.v.len(), T::default());
        let (from, h) = (&self.v[..], self.v.len() / w);
        Self::pieces(&mut self.spare, w * ROWS, self.all, |i, rows| {
            // A narrow part at a time, so that the rows round one are still at hand for the next.
            for x0 in (0..w).step_by(128) {
                let x1 = (x0 + 128).min(w);
                let part = |y: isize| &from[y.clamp(0, h as isize - 1) as usize * w..][x0..x1];
                for (y, line) in ((i * ROWS) as isize..).zip(rows.chunks_mut(w)) {
                    let line = &mut line[x0..x1];
                    line.iter_mut().zip(part(y)).for_each(|(t, v)| *t = *v * k[0]);
                    for (i, k) in (1..).zip(&k[1..]) {
                        for ((t, a), b) in line.iter_mut().zip(part(y - i)).zip(part(y + i)) {
                            *t = *t + (*a + *b) * *k;
                        }
                    }
                }
            }
        });
        std::mem::swap(&mut self.v, &mut self.spare);
    }

    /// Everything within `r` across and down, on average. It may reach a part of a pixel.
    pub fn square(&mut self, r: f32) {
        if !self.none() && r > 0.0 {
            self.averages(r as usize, r.fract(), 1);
        }
    }

    /// Averages of the `r` values on either side, and of `a` of the one after those, one after the other.
    fn averages(&mut self, r: usize, a: f32, times: usize) {
        let norm = 1.0 / (2.0 * r as f64 + 1.0 + 2.0 * a as f64);
        let a = (a as f64 * norm) as f32;
        let w = self.w;
        Self::pieces(&mut self.v, w * ROWS, self.all, |_, rows| {
            let mut wide = vec![T::default(); w + 2 * r + 2];
            for row in rows.chunks_mut(w) {
                for _ in 0..times {
                    wide[..r + 1].fill(row[0]);
                    wide[r + 1..][..w].copy_from_slice(row);
                    wide[w + r + 1..].fill(row[w - 1]);
                    // wide[x + r + 1] is row[x].
                    let mut sum = T::Sum::default();
                    wide[1..2 * r + 2].iter().for_each(|v| v.put(&mut sum));
                    let (gone, next) = (&wide[..w + 1], &wide[2 * r + 2..][..w]);
                    for (x, p) in row.iter_mut().enumerate() {
                        *p = T::of(&sum, norm) + (gone[x] + next[x]) * a;
                        next[x].put(&mut sum);
                        gone[x + 1].take(&mut sum);
                    }
                }
            }
        });
        let h = self.v.len() / w;
        let band = if self.all { h.div_ceil(rayon::current_num_threads() * 2).max(4 * r + 16) } else { h };
        self.spare.resize(self.v.len(), T::default());
        for _ in 0..times {
            let from = &self.v[..];
            Self::pieces(&mut self.spare, w * band, self.all, |i, rows| {
                let (y0, r) = ((i * band) as isize, r as isize);
                for x0 in (0..w).step_by(256) {
                    let x1 = (x0 + 256).min(w);
                    let part = |y: isize| &from[y.clamp(0, h as isize - 1) as usize * w..][x0..x1];
                    let mut sum = [T::Sum::default(); 256];
                    for y in y0 - r..=y0 + r {
                        sum.iter_mut().zip(part(y)).for_each(|(s, v)| v.put(s));
                    }
                    for (y, line) in (y0..).zip(rows.chunks_mut(w)) {
                        let (out, gone, next) = (part(y - r - 1), part(y - r), part(y + r + 1));
                        for ((((t, s), out), gone), next) in line[x0..x1].iter_mut().zip(&mut sum).zip(out).zip(gone).zip(next) {
                            *t = T::of(s, norm) + (*out + *next) * a;
                            next.put(s);
                            gone.take(s);
                        }
                    }
                }
            });
            std::mem::swap(&mut self.v, &mut self.spare);
        }
    }
}

impl Rows<V4> {
    /// The average within a circle, each row of it in one go. The outermost `far` values on every side
    /// are only looked at.
    pub fn circle(&mut self, radius: f32, far: usize) {
        let (w, h) = (self.w, self.v.len() / self.w.max(1));
        if w <= 2 * far || h <= 2 * far {
            return;
        }
        let r2 = (radius as f64).powi(2);
        let n = far - 2;
        // Half the width of each row of it, on average over the row's height.
        let half: Vec<f32> = (0..=2 * n).map(|d| ((0..16).map(|i| (r2 - (d as f64 - n as f64 - 0.5 + (i as f64 + 0.5) / 16.0).powi(2)).max(0.0).sqrt()).sum::<f64>() / 16.0) as f32).collect();
        let norm = 1.0 / (2.0 * half.iter().sum::<f32>());
        self.spare.resize(self.v.len(), V4::default());
        let from = &self.v[..];
        Self::pieces(&mut self.spare[w * far..w * (h - far)], w * ROWS, self.all, |i, rows| {
            let y0 = i * ROWS + far;
            let mut sums = vec![V4::default(); 0];
            for x0 in (far..w - far).step_by(128) {
                let x1 = (x0 + 128).min(w - far);
                // What each row of this part adds up to, up to each place in it.
                let (wide, high) = (x1 - x0 + 2 * far, rows.len() / w + 2 * n);
                sums.resize(wide * high, V4::default());
                for (line, y) in sums.chunks_mut(wide).zip(y0 - n..) {
                    let mut sum = V4::default();
                    for (s, v) in line.iter_mut().zip(&from[y * w + x0 - far..]) {
                        *s = sum;
                        sum = sum + *v;
                    }
                }
                for (j, line) in rows.chunks_mut(w).enumerate() {
                    let line = &mut line[x0..x1];
                    line.fill(V4::default());
                    for (row, half) in sums.chunks(wide).skip(j).zip(&half).filter(|r| *r.1 > 0.0) {
                        // From `a` to `b` of this row, for the first pixel; the others are beside it.
                        let (a, b) = (far as f32 + 0.5 - half, far as f32 + 0.5 + half);
                        let (ta, tb) = (a.fract(), b.fract());
                        let (p, q) = (&row[a as usize..][..line.len() + 1], &row[b as usize..][..line.len() + 1]);
                        for (x, s) in line.iter_mut().enumerate() {
                            *s = *s + (q[x] * (1.0 - tb) + q[x + 1] * tb) - (p[x] * (1.0 - ta) + p[x + 1] * ta);
                        }
                    }
                    line.iter_mut().for_each(|s| *s = *s * norm);
                }
            }
        });
        std::mem::swap(&mut self.v, &mut self.spare);
    }
}

/// Up to here a soft blur is worked out as it is.
const NARROW: f32 = 3.0;

/// The curve from its middle outwards, as far as it makes a difference even to black.
fn bell(sigma: f32) -> Vec<f32> {
    let far = (4.5 * sigma as f64).ceil().max(1.0) as usize;
    let k: Vec<f64> = (0..=far).map(|i| (-((i * i) as f64) / (2.0 * (sigma as f64).powi(2))).exp()).collect();
    let all = k[0] + 2.0 * k[1..].iter().sum::<f64>();
    k.iter().map(|k| (k / all) as f32).collect()
}

/// How far `gauss` looks.
pub fn gauss_margin(sigma: f32) -> i32 {
    if sigma > NARROW { margin(sigma) } else { (4.5 * sigma).ceil() as i32 + 1 }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Way = fn(&mut Rows<f32>, f32);

    fn done(v: Vec<f32>, w: usize, way: Way, by: f32) -> Vec<f32> {
        let [a, b] = [true, false].map(|all| {
            let mut r = Rows::new(v.clone(), w, all);
            way(&mut r, by);
            r.v
        });
        assert!(a.iter().zip(&b).all(|(a, b)| (a - b).abs() < 1e-6));
        a
    }

    #[test]
    fn as_the_real_curve() {
        for (way, off) in [(Rows::soften as Way, 0.13), (Rows::gauss, 0.13)] {
            for sigma in [0.4f32, 1.0, 1.25, 3.0, 4.85, 12.0, 40.0] {
                // A single dot spreads out as the bell curve, across and down alike.
                let n = (sigma * 10.0) as usize * 2 + 41;
                let mut v = vec![0.0; n * n];
                v[n / 2 * n + n / 2] = 1.0;
                let v = done(v, n, way, sigma);
                let total: f32 = v.iter().sum();
                assert!((total - 1.0).abs() < 1e-3, "{sigma}: {total}");
                let spread: f64 = (0..n * n).map(|i| v[i] as f64 * ((i % n) as f64 - (n / 2) as f64).powi(2)).sum();
                // Narrower than a pixel there is no curve left to speak of.
                let near = if sigma < 1.0 { 0.3 } else { 0.02 };
                assert!((spread.sqrt() - sigma as f64).abs() < near * sigma as f64, "{sigma}: {}", spread.sqrt());
                for i in 0..n {
                    assert!((v[n / 2 * n + i] - v[i * n + n / 2]).abs() < 1e-6);
                }
                if sigma > 2.0 {
                    let top = 1.0 / (2.0 * std::f32::consts::PI * sigma * sigma);
                    for d in 0..(3.0 * sigma) as usize {
                        let real = top * (-((d * d) as f32) / (2.0 * sigma * sigma)).exp();
                        assert!((v[n / 2 * n + n / 2 + d] - real).abs() < off * top, "{sigma} at {d}");
                    }
                }
            }
        }
        // Even stays even, up to the edges, also in a strip narrower than the blur.
        for (w, h) in [(1, 1), (3, 50), (50, 3), (300, 190)] {
            for way in [Rows::soften as Way, Rows::gauss, Rows::square] {
                for sigma in [2.5, 30.0] {
                    assert!(done(vec![0.7; w * h], w, way, sigma).iter().all(|x| (x - 0.7).abs() < 1e-4), "{w} x {h}");
                }
            }
        }
    }

    #[test]
    fn a_square() {
        let mut v = vec![0.0; 21 * 21];
        v[10 * 21 + 10] = 1.0;
        let v = done(v, 21, Rows::square, 2.5);
        let at = |x: usize, y: usize| v[y * 21 + x] * 36.0;
        assert!((at(10, 10) - 1.0).abs() < 1e-5 && (at(12, 8) - 1.0).abs() < 1e-5);
        assert!((at(13, 10) - 0.5).abs() < 1e-5 && (at(7, 7) - 0.25).abs() < 1e-5 && at(14, 10).abs() < 1e-6);
    }

    /// Next to something bright, black stays black.
    #[test]
    fn nothing_is_left_behind() {
        let w = 4000;
        let mut v = vec![V4([1.0; 4]); w * 3];
        v.chunks_mut(w).for_each(|r| r[1000..].fill(V4::default()));
        let mut v = Rows::new(v, w, false);
        v.soften(60.0);
        assert!(v.v[w + 1300..2 * w].iter().all(|v| v.0[0].abs() < 1e-9));
    }
}
