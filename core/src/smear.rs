//! Blurs along a way: Motion, Radial, Zoom and Fragment lay many copies of the picture over each
//! other, each moved, turned or made larger a little more than the one before.

use crate::{geom::{Affine, Rect}, light::{Light, V4}, raster::{Raster, TILE}};
use rayon::prelude::*;

/// What is found past the picture's edge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Edge {
    #[default]
    Clamp,
    Wrap,
    Mirror,
    Transparent,
}

impl Edge {
    pub const ALL: [Edge; 4] = [Edge::Clamp, Edge::Wrap, Edge::Mirror, Edge::Transparent];

    pub fn label(self) -> &'static str {
        match self {
            Edge::Clamp => "Clamp",
            Edge::Wrap => "Wrap",
            Edge::Mirror => "Mirror",
            Edge::Transparent => "Transparent",
        }
    }

    fn at(self, v: i32, n: i32) -> Option<i32> {
        match self {
            _ if v >= 0 && v < n => Some(v),
            Edge::Clamp => Some(v.clamp(0, n - 1)),
            Edge::Wrap => Some(v.rem_euclid(n)),
            Edge::Mirror => {
                let m = v.rem_euclid(2 * n);
                Some(if m < n { m } else { 2 * n - 1 - m })
            }
            Edge::Transparent => None,
        }
    }

    /// The same for places between pixels.
    fn fold(self, v: f64, n: f64) -> Option<f64> {
        match self {
            _ if v >= 0.0 && v < n => Some(v),
            Edge::Clamp => Some(v.clamp(0.0, n)),
            Edge::Wrap => Some(v.rem_euclid(n)),
            Edge::Mirror => {
                let m = v.rem_euclid(2.0 * n);
                Some(if m < n { m } else { 2.0 * n - m })
            }
            Edge::Transparent => None,
        }
    }
}

/// A large part of a picture as light, in half the room `Field` takes.
pub struct Wide {
    area: Rect,
    v: Vec<[u16; 4]>,
    /// The picture it is from, and what comes after its edge.
    whole: Rect,
    edge: Edge,
    /// The same at half the size, at a quarter and so on.
    smaller: Vec<Wide>,
}

const FULL: f32 = 65535.0;

#[inline(always)]
fn v4(p: &[u16; 4]) -> V4 {
    // All four at once. The compiler doesn't find that by itself, and it is most of the work.
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::x86_64::*;
        let mut v = V4::default();
        // SAFETY: every x86-64 processor has these; they read 8 bytes of `p` and write 16 of `v`.
        unsafe { _mm_storeu_ps(v.0.as_mut_ptr(), _mm_cvtepi32_ps(_mm_unpacklo_epi16(_mm_loadl_epi64(p.as_ptr().cast()), _mm_setzero_si128()))) };
        v
    }
    #[cfg(not(target_arch = "x86_64"))]
    V4([p[0] as f32, p[1] as f32, p[2] as f32, p[3] as f32])
}

impl Wide {
    pub fn read(px: &Raster, area: Rect, light: &Light, edge: Edge) -> Wide {
        let whole = px.bounds();
        let area = if matches!(edge, Edge::Wrap | Edge::Mirror) { whole } else { area.and(whole) };
        let w = area.w().max(1) as usize;
        let mut v = vec![[0u16; 4]; w * area.h() as usize];
        v.par_chunks_mut(w).enumerate().for_each_init(
            || vec![[0u8; 4]; w],
            |row, (i, to)| {
                px.read_row(area.x0, area.y0 + i as i32, row);
                for (t, p) in to.iter_mut().zip(row) {
                    let q = light.load(*p) * FULL;
                    *t = std::array::from_fn(|k| (q.0[k] + 0.5) as u16);
                }
            },
        );
        Wide { area, v, whole, edge, smaller: vec![] }
    }

    /// The same copies over each other, for every pixel of `area`: to make longer ways out of it.
    pub fn smeared(&self, area: Rect, maps: &[(Affine, f32)], go: &(dyn Fn() -> bool + Sync)) -> Wide {
        let area = if self.edge == Edge::Transparent { area } else { area.and(self.whole) };
        let (w, side) = (area.w().max(1) as usize, TILE as i32);
        let mut v = vec![[0u16; 4]; w * area.h() as usize];
        v.par_chunks_mut(w * TILE).enumerate().for_each(|(i, rows)| {
            let y0 = area.y0 + i as i32 * side;
            let h = (rows.len() / w) as i32;
            for x0 in (area.x0..area.x1).step_by(TILE) {
                if !go() {
                    return;
                }
                let r = Rect::new(x0, y0, (x0 + side).min(area.x1), y0 + h);
                let sum = over(&[(self, maps)], r);
                for (line, to) in sum.chunks(r.w() as usize).zip(rows.chunks_mut(w)) {
                    for (s, t) in line.iter().zip(&mut to[(x0 - area.x0) as usize..]) {
                        *t = std::array::from_fn(|k| (s.0[k] * FULL + 0.5) as u16);
                    }
                }
            }
        });
        // What it reaches past the edge has been looked at; past `area` nothing is left.
        Wide { area, v, whole: self.whole, edge: self.edge, smaller: vec![] }
    }

    /// The light at a place in the picture, between the four pixels round it. The middle of the first one is 0.5, 0.5.
    #[inline(always)]
    pub fn look(&self, x: f64, y: f64) -> V4 {
        let (px, py) = (x - 0.5 - self.area.x0 as f64, y - 0.5 - self.area.y0 as f64);
        let wide = self.area.w();
        if px >= 0.0 && py >= 0.0 && px < (wide - 1) as f64 && py < (self.area.h() - 1) as f64 {
            let (ix, iy) = (px as i32, py as i32);
            let (tx, ty) = ((px - ix as f64) as f32, (py - iy as f64) as f32);
            let at = iy as usize * wide as usize + ix as usize;
            let four = &self.v[at..at + wide as usize + 2];
            let a = v4(&four[0]) * (1.0 - tx) + v4(&four[1]) * tx;
            let b = v4(&four[wide as usize]) * (1.0 - tx) + v4(&four[wide as usize + 1]) * tx;
            return (a * (1.0 - ty) + b * ty) * (1.0 / FULL);
        }
        self.look_past(x, y)
    }

    /// For `look_at` as well.
    pub fn with_smaller(mut self, levels: usize) -> Wide {
        for _ in 0..levels {
            let from = self.smaller.last().unwrap_or(&self);
            let (w, h) = (from.area.w() as usize, from.area.h() as usize);
            let (wide, high) = (w.div_ceil(2), h.div_ceil(2));
            let mut v = vec![[0u16; 4]; wide * high];
            v.par_chunks_mut(wide.max(1)).enumerate().for_each(|(y, row)| {
                let up = &from.v[2 * y * w..][..w];
                let low = &from.v[(2 * y + 1).min(h - 1) * w..][..w];
                for ((a, b), t) in up.chunks(2).zip(low.chunks(2)).zip(row) {
                    let (c, d) = (a[a.len() - 1], b[b.len() - 1]);
                    *t = std::array::from_fn(|k| ((a[0][k] as u32 + b[0][k] as u32 + c[k] as u32 + d[k] as u32 + 2) / 4) as u16);
                }
            });
            let area = Rect::sized(wide as u32, high as u32);
            self.smaller.push(Wide { area, v, whole: area, edge: Edge::Clamp, smaller: vec![] });
        }
        self
    }

    /// The same as `look`, but of squares of 2 by 2 pixels at level 1, of 4 by 4 at level 2 and so on.
    #[inline]
    pub fn look_at(&self, level: usize, x: f64, y: f64) -> V4 {
        if level == 0 {
            return self.look(x, y);
        }
        let (Some(x), Some(y)) = (self.edge.fold(x, self.whole.x1 as f64), self.edge.fold(y, self.whole.y1 as f64)) else { return V4::default() };
        let k = 1.0 / (1u32 << level) as f64;
        self.smaller[level - 1].look((x - self.area.x0 as f64) * k, (y - self.area.y0 as f64) * k)
    }

    #[cold]
    fn look_past(&self, x: f64, y: f64) -> V4 {
        // However far it is, and even if it is nowhere.
        let (x, y) = ((x - 0.5).clamp(-1e9, 1e9), (y - 0.5).clamp(-1e9, 1e9));
        let (ix, iy) = (x.floor(), y.floor());
        let (tx, ty) = ((x - ix) as f32, (y - iy) as f32);
        let (ix, iy) = (ix as i32, iy as i32);
        let one = |i: i32, j: i32, k: f32| if k > 0.0 { self.pixel(ix + i, iy + j) * k } else { V4::default() };
        (one(0, 0, (1.0 - tx) * (1.0 - ty)) + one(1, 0, tx * (1.0 - ty)) + one(0, 1, (1.0 - tx) * ty) + one(1, 1, tx * ty)) * (1.0 / FULL)
    }

    /// Slow, for where the edge is near.
    fn pixel(&self, x: i32, y: i32) -> V4 {
        let (x, y) = if self.edge == Edge::Transparent {
            (x, y)
        } else {
            let (Some(x), Some(y)) = (self.edge.at(x, self.whole.x1), self.edge.at(y, self.whole.y1)) else { return V4::default() };
            (x, y)
        };
        if !self.area.contains(x, y) {
            return V4::default();
        }
        v4(&self.v[(y - self.area.y0) as usize * self.area.w() as usize + (x - self.area.x0) as usize])
    }
}

/// For every pixel of `r`, all these copies of these pictures over each other, each as much as it counts.
/// The maps lead from a pixel to the place it is taken from.
pub fn over(from: &[(&Wide, &[(Affine, f32)])], r: Rect) -> Vec<V4> {
    let w = r.w() as usize;
    let mut sum = vec![V4::default(); w * r.h() as usize];
    for (s, maps) in from {
        let wide = s.area.w() as usize;
        for (m, k) in *maps {
            let k = k / FULL;
            for (y, line) in (r.y0..).zip(sum.chunks_mut(w)) {
                // Where the first pixel's middle is taken from, among the middles of the others.
                let p = m.apply(crate::geom::pt(r.x0 as f64 + 0.5, y as f64 + 0.5));
                let (px, py) = (p.x - 0.5 - s.area.x0 as f64, p.y - 0.5 - s.area.y0 as f64);
                let (dx, dy) = (m.a, m.b);
                // From where to where all four pixels around it are in there.
                let (mut lo, mut hi) = (0.0f64, w as f64 - 1.0);
                for (p, d, n) in [(px, dx, s.area.w()), (py, dy, s.area.h())] {
                    let top = n as f64 - 1.001;
                    if top < 0.0 || d.abs() < 1e-12 && (p < 0.0 || p > top) {
                        hi = -1.0;
                    } else if d.abs() >= 1e-12 {
                        let (a, b) = (-p / d, (top - p) / d);
                        (lo, hi) = (lo.max(a.min(b)), hi.min(a.max(b)));
                    }
                }
                let (lo, hi) = (lo.ceil().min(w as f64) as usize, (hi.floor() + 1.0).max(0.0) as usize);
                let slow = |line: &mut [V4], range: std::ops::Range<usize>| {
                    for x in range {
                        let (fx, fy) = (px + dx * x as f64, py + dy * x as f64);
                        let (ix, iy) = (fx.floor(), fy.floor());
                        let (tx, ty) = ((fx - ix) as f32, (fy - iy) as f32);
                        let (ix, iy) = (ix as i32 + s.area.x0, iy as i32 + s.area.y0);
                        let a = s.pixel(ix, iy) * (1.0 - tx) + s.pixel(ix + 1, iy) * tx;
                        let b = s.pixel(ix, iy + 1) * (1.0 - tx) + s.pixel(ix + 1, iy + 1) * tx;
                        line[x] = line[x] + (a * (1.0 - ty) + b * ty) * k;
                    }
                };
                if lo >= hi {
                    slow(line, 0..w);
                    continue;
                }
                slow(line, 0..lo);
                slow(line, hi..w);
                if dy == 0.0 && dx == 1.0 {
                    // Only moved: every pixel lies between its four in the same way.
                    let (ix, iy) = (px.floor(), py.floor());
                    let (tx, ty) = ((px - ix) as f32, (py - iy) as f32);
                    let at = (iy as i64 * wide as i64 + ix as i64 + lo as i64) as usize;
                    let n = hi - lo;
                    let (a, b) = (&s.v[at..][..n + 1], &s.v[at + wide..][..n + 1]);
                    let (k00, k01, k10, k11) = ((1.0 - tx) * (1.0 - ty) * k, tx * (1.0 - ty) * k, (1.0 - tx) * ty * k, tx * ty * k);
                    for (i, t) in line[lo..hi].iter_mut().enumerate() {
                        *t = *t + v4(&a[i]) * k00 + v4(&a[i + 1]) * k01 + v4(&b[i]) * k10 + v4(&b[i + 1]) * k11;
                    }
                    continue;
                }
                // In whole numbers with 32 bits after the point: that is the quickest to step through.
                let fine = |v: f64| (v * (1u64 << 32) as f64) as i64;
                let (dx, dy) = (fine(dx), fine(dy));
                let (mut fx, mut fy) = (fine(px) + dx * lo as i64, fine(py) + dy * lo as i64);
                let part = |v: i64| (v as u32 >> 8) as i32 as f32 * (1.0 / (1 << 24) as f32);
                for t in &mut line[lo..hi] {
                    let (ix, iy) = ((fx.max(0) >> 32) as usize, (fy.max(0) >> 32) as usize);
                    let (tx, ty) = (part(fx.max(0)), part(fy.max(0)));
                    (fx, fy) = (fx + dx, fy + dy);
                    let at = iy * wide + ix;
                    let four = &s.v[at..at + wide + 2];
                    let a = v4(&four[0]) * (1.0 - tx) + v4(&four[1]) * tx;
                    let b = v4(&four[wide]) * (1.0 - tx) + v4(&four[wide + 1]) * tx;
                    *t = *t + (a * (1.0 - ty) + b * ty) * k;
                }
            }
        }
    }
    sum
}

/// How a blur along a way is put together from copies. A long way is gone in two rounds: first
/// short stretches, then those one after the other. That takes the root of the number of copies.
pub struct Plan {
    /// Copies of the picture itself.
    pub near: Vec<(f64, f32)>,
    /// Of the picture after the first round.
    pub far: Vec<(f64, f32)>,
    /// The first round.
    pub round: Vec<(f64, f32)>,
}

/// From `t0` to `t1`, by how much each place counts; `long` is that in pixels, where it is longest.
/// `one_way`: nothing before `t0` may be looked at.
pub fn plan(t0: f64, t1: f64, long: f64, one_way: bool, weight: impl Fn(f64) -> f64) -> Plan {
    let mut p = Plan { near: vec![], far: vec![], round: vec![] };
    if long <= 48.0 {
        let n = (long.ceil() as usize).max(8);
        let step = (t1 - t0) / n as f64;
        p.near = (0..n).map(|i| t0 + (i as f64 + 0.5) * step).map(|t| (t, weight(t) as f32)).collect();
    } else {
        // So many pixels between two of the second round.
        let gap = (long / 2.0).sqrt().max(long / 160.0);
        let n = (long / gap).ceil() as usize;
        let step = (t1 - t0) / n as f64;
        let m = (gap.ceil() as i32).min(64);
        // Each stretch fades in and out, so that where two meet nothing shows.
        let tent = |j: i32| 1.0 - j.abs() as f64 / m as f64;
        p.round = (1 - m..m).map(|j| (j as f64 * step / m as f64, tent(j) as f32 / m as f32)).collect();
        for i in 0..=n {
            let t = t0 + i as f64 * step;
            let k = weight(t) * if i == 0 || i == n { 0.5 } else { 1.0 };
            if one_way && i == 0 {
                // The first one only has its second half.
                let all: f64 = (0..m).map(tent).sum();
                p.near = (0..m).map(|j| (t0 + j as f64 * step / m as f64, (k * tent(j) / all) as f32)).collect();
            } else {
                p.far.push((t, k as f32));
            }
        }
    }
    let all: f32 = p.near.iter().chain(&p.far).map(|k| k.1).sum();
    p.near.iter_mut().chain(&mut p.far).for_each(|k| k.1 /= all);
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_two_rounds_as_in_one() {
        // A bell along a line, put together from the two rounds, against itself.
        for (one_way, t0) in [(false, -300.0), (true, 0.0)] {
            let w = |t: f64| (-(t * t) / (2.0 * 100.0 * 100.0)).exp();
            let p = plan(t0, 300.0, 300.0 - t0, one_way, w);
            assert!(p.far.len() + p.round.len() < 90);
            let mut at = vec![0.0f64; 1200];
            let mut put = |t: f64, k: f64| {
                let x = t + 500.0;
                let i = x.floor();
                at[i as usize] += k * (1.0 - (x - i));
                at[i as usize + 1] += k * (x - i);
            };
            for (t, k) in &p.near {
                put(*t, *k as f64);
            }
            for (t, k) in &p.far {
                p.round.iter().for_each(|(u, l)| put(t + u, *k as f64 * *l as f64));
            }
            let all: f64 = (t0 as i32..=300).map(|t| w(t as f64)).sum();
            for t in (t0 as i32 + 20)..280 {
                let (a, b) = (at[(t + 500) as usize], w(t as f64) / all);
                assert!((a - b).abs() < 0.07 / all, "{one_way} {t}: {a} {b}");
            }
            if one_way {
                assert!(at[..499].iter().all(|v| *v == 0.0));
            }
        }
    }

    #[test]
    fn edges() {
        let of = |e: Edge| [-3, -1, 0, 3, 4, 6].map(|v| e.at(v, 4));
        assert_eq!(of(Edge::Clamp), [0, 0, 0, 3, 3, 3].map(Some));
        assert_eq!(of(Edge::Wrap), [1, 3, 0, 3, 0, 2].map(Some));
        assert_eq!(of(Edge::Mirror), [2, 0, 0, 3, 3, 1].map(Some));
        assert_eq!(of(Edge::Transparent), [None, None, Some(0), Some(3), None, None]);
        for e in Edge::ALL {
            assert!((-30..40).all(|v| e.at(v, 7) == e.fold(v as f64 + 0.5, 7.0).map(|v| v.min(6.5) as i32)), "{e:?}");
        }
    }

    #[test]
    fn smaller_and_smaller() {
        // An even slope is as bright at every size, wherever one looks.
        let (w, h) = (203, 77);
        let px: Vec<[u8; 4]> = (0..w * h).map(|i| [(i % w) as u8, (i / w) as u8, 0, 255]).collect();
        let all = Wide::read(&Raster::from_pixels(w, h, &px), Rect::sized(w, h), &Light::plain(), Edge::Mirror).with_smaller(4);
        for level in 0..=4 {
            for (x, y) in [(50.0, 40.0), (101.3, 33.7), (20.0, 60.1), (-50.0, 40.0), (356.0, 94.0)] {
                let v = all.look_at(level, x, y).0.map(|v| v * 255.0);
                let want = [if x < 0.0 { -x } else if x > 203.0 { 406.0 - x } else { x }, if y > 77.0 { 154.0 - y } else { y }].map(|v| v as f32 - 0.5);
                assert!((v[0] - want[0]).abs() < 0.6 && (v[1] - want[1]).abs() < 0.6 && v[3] > 254.9, "{level} {x} {y} {v:?}");
            }
        }
    }
}
