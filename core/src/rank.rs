//! Blurs that go by the order of the values round a pixel and not by their sum: Median, Reduce
//! Noise, Sketch, and Surface, which leaves out what is too different.
//!
//! The values round a pixel are kept counted by brightness. From one pixel to the next only those
//! at the rim come and go, so a tile is walked through like a snake: right, down one, left.

use crate::{geom::Rect, raster::{Raster, TILE}, Px};

/// A tile's surroundings, color times alpha or as it is.
struct Near {
    w: usize,
    far: usize,
    px: Vec<Px>,
    solid: bool,
}

impl Near {
    fn read(px: &Raster, r: Rect, far: i32, times_alpha: bool) -> Near {
        let area = r.grow(far);
        let w = area.w() as usize;
        let mut v = vec![[0u8; 4]; w * area.h() as usize];
        let mut solid = true;
        for (y, row) in (area.y0..).zip(v.chunks_mut(w)) {
            px.read_row(area.x0, y, row);
            for p in row {
                if p[3] < 255 {
                    solid = false;
                    if times_alpha {
                        let a = p[3] as u32;
                        (0..3).for_each(|k| p[k] = ((p[k] as u32 * a + 127) / 255) as u8);
                    }
                }
            }
        }
        Near { w, far: far as usize, px: v, solid }
    }
}

/// Right, down one, left, down one, through all of a tile's part.
enum Step {
    Right,
    Left,
    Down,
}

fn snake(w: usize, h: usize, mut f: impl FnMut(usize, usize, Option<Step>)) {
    for y in 0..h {
        for i in 0..w {
            let (x, way) = if y % 2 == 0 { (i, Step::Right) } else { (w - 1 - i, Step::Left) };
            f(x, y, if i > 0 { Some(way) } else if y > 0 { Some(Step::Down) } else { None });
        }
    }
}

/// How many there are of each value, and where the one that is asked for lies.
struct Count {
    n: [u32; 256],
    at: usize,
    below: u32,
}

impl Count {
    #[inline(always)]
    fn add(&mut self, v: u8) {
        self.n[v as usize] += 1;
        self.below += ((v as usize) < self.at) as u32;
    }
    #[inline(always)]
    fn drop(&mut self, v: u8) {
        self.n[v as usize] -= 1;
        self.below -= ((v as usize) < self.at) as u32;
    }
    /// The value that has `rank` others before it.
    #[inline(always)]
    fn get(&mut self, rank: u32) -> u8 {
        while self.below > rank {
            self.at -= 1;
            self.below -= self.n[self.at];
        }
        while self.below + self.n[self.at] <= rank {
            self.below += self.n[self.at];
            self.at += 1;
        }
        self.at as u8
    }
}

/// For every pixel of `r` the value that `share` of those within `radius` are darker than, each
/// channel by itself. Half a pixel more than the radius counts too. With `all` so does what is
/// see-through, and color is times alpha; without it, that has no say and color is as it is.
pub fn percentile(px: &Raster, r: Rect, radius: i32, share: f32, all: bool) -> Vec<Px> {
    let near = Near::read(px, r, radius + 1, all);
    if all || near.solid { walk::<true>(&near, r, radius, share) } else { walk::<false>(&near, r, radius, share) }
}

fn walk<const ALL: bool>(near: &Near, r: Rect, radius: i32, share: f32) -> Vec<Px> {
    let (w, far) = (near.w, near.far);
    let half: Vec<usize> = (-radius..=radius).map(|d| (((radius as f64 + 0.5).powi(2) - (d * d) as f64).sqrt()) as usize).collect();
    let share = share.clamp(0.0, 1.0) as f64;
    let all: usize = half.iter().map(|h| 2 * h + 1).sum();
    let full = (share * (all - 1) as f64).round() as u32;
    // How many have a say.
    let mut n = 0u32;
    // Every rim pixel, as steps through the rows from the middle of the circle.
    let side = |right: bool| -> Vec<isize> { half.iter().zip(-(radius as isize)..).map(|(h, d)| d * w as isize + if right { *h as isize } else { -(*h as isize) }).collect() };
    let ends = |down: bool| -> Vec<isize> { half.iter().zip(-(radius as isize)..).map(|(h, d)| d + if down { *h as isize } else { -(*h as isize) } * w as isize).collect() };
    let (right, left, down, up) = (side(true), side(false), ends(true), ends(false));
    let channels = if near.solid { 3 } else { 4 };
    let mut count: [Count; 4] = std::array::from_fn(|_| Count { n: [0; 256], at: 0, below: 0 });
    let mut out = vec![[0, 0, 0, 255]; (r.w() * r.h()) as usize];
    let p = &near.px[..];
    snake(r.w() as usize, r.h() as usize, |x, y, step| {
        let at = ((y + far) * w + x + far) as isize;
        // What comes in, from where it is now; what goes, from where it was.
        let (come, go, was) = match step {
            Some(Step::Right) => (&right, &left, at - 1),
            Some(Step::Left) => (&left, &right, at + 1),
            Some(Step::Down) => (&down, &up, at - w as isize),
            None => {
                for (h, d) in half.iter().zip(-(radius as isize)..) {
                    for q in &p[(at + d * w as isize) as usize - h..][..2 * h + 1] {
                        if ALL || q[3] > 0 {
                            (0..channels).for_each(|k| count[k].add(q[k]));
                            n += 1;
                        }
                    }
                }
                (&right, &left, -1)
            }
        };
        if was >= 0 {
            for (c, g) in come.iter().zip(go) {
                let (c, g) = (p[(at + c) as usize], p[(was + g) as usize]);
                if ALL {
                    for k in 0..channels {
                        count[k].add(c[k]);
                        count[k].drop(g[k]);
                    }
                    continue;
                }
                if c[3] > 0 {
                    (0..channels).for_each(|k| count[k].add(c[k]));
                    n += 1;
                }
                if g[3] > 0 {
                    (0..channels).for_each(|k| count[k].drop(g[k]));
                    n -= 1;
                }
            }
        }
        let o = &mut out[y * r.w() as usize + x];
        if ALL || n > 0 {
            let rank = if ALL { full } else { (share * (n - 1) as f64).round() as u32 };
            (0..channels).for_each(|k| o[k] = count[k].get(rank));
        } else {
            *o = [0; 4];
        }
    });
    out
}

/// The largest value of each channel, or the smallest, in exactly `w` by `h` pixels round each one;
/// of an even number of them one more lies before it. Color is times alpha. Past the picture's
/// edge there is nothing to be compared with.
pub fn extreme<const LARGEST: bool>(px: &Raster, r: Rect, w: i32, h: i32) -> Vec<Px> {
    let (w, h) = (w.max(1), h.max(1));
    let none = if LARGEST { [0u8; 4] } else { [255u8; 4] };
    let best = |a: Px, b: Px| -> Px { std::array::from_fn(|k| if LARGEST { a[k].max(b[k]) } else { a[k].min(b[k]) }) };
    let a = Rect::new(r.x0 - w / 2, r.y0 - h / 2, r.x1 + (w - 1) / 2, r.y1 + (h - 1) / 2);
    let (wide, inside) = (a.w() as usize, px.bounds());
    let mut v = vec![none; wide * a.h() as usize];
    let seen = a.and(inside);
    for y in seen.y0..seen.y1 {
        let row = &mut v[(y - a.y0) as usize * wide + (seen.x0 - a.x0) as usize..][..seen.w() as usize];
        px.read_row(seen.x0, y, row);
        for p in row.iter_mut().filter(|p| p[3] < 255) {
            let k = p[3] as u32;
            (0..3).for_each(|c| p[c] = ((p[c] as u32 * k + 127) / 255) as u8);
        }
    }
    // Of two that lie next to each other comes one for twice as many, and so on; the last two overlap.
    let steps = |n: usize| {
        let mut have = 1;
        std::iter::from_fn(move || (have < n).then(|| (n - have).min(have)).inspect(|d| have += d))
    };
    for row in v.chunks_mut(wide) {
        let mut n = wide;
        for d in steps(w as usize) {
            n -= d;
            for i in 0..n {
                row[i] = best(row[i], row[i + d]);
            }
        }
    }
    let mut rows = a.h() as usize;
    for d in steps(h as usize) {
        rows -= d;
        for y in 0..rows {
            let (up, down) = v.split_at_mut((y + d) * wide);
            let n = r.w() as usize;
            up[y * wide..][..n].iter_mut().zip(&down[..n]).for_each(|(a, b)| *a = best(*a, *b));
        }
    }
    v.chunks(wide).take(r.h() as usize).flat_map(|row| &row[..r.w() as usize]).copied().collect()
}

/// Surface Blur: each channel the average of those values in the square round it that are not too
/// different, the less the more they are. What is see-through has no say and stays that way.
pub fn surface(px: &Raster, r: Rect, radius: i32, threshold: f32) -> Vec<Px> {
    let near = Near::read(px, r, radius + 1, false);
    let (w, far, p) = (near.w, near.far, &near.px[..]);
    let reach = 2.5 * threshold;
    // By how far above or below; never more than the whole scale.
    let far_off = (reach.ceil() as usize).min(256) - 1;
    let weight: Vec<f32> = (0..2 * far_off + 1).map(|i| 1.0 - (i as f32 - far_off as f32).abs() / reach).collect();
    let mut n = Box::new([[0.0f32; 256]; 3]);
    let add = |n: &mut [[f32; 256]; 3], q: Px, k: f32| (0..3).for_each(|c| n[c][q[c] as usize] += q[3] as f32 * k);
    let mut out = vec![[0; 4]; (r.w() * r.h()) as usize];
    let (rad, wide) = (radius as isize, w as isize);
    snake(r.w() as usize, r.h() as usize, |x, y, step| {
        let at = ((y + far) * w + x + far) as isize;
        match step {
            None => {
                for d in -rad..=rad {
                    p[(at + d * wide - rad) as usize..][..2 * radius as usize + 1].iter().for_each(|q| add(&mut n, *q, 1.0));
                }
            }
            Some(way) => {
                let (come, gone, along) = match way {
                    Step::Right => (at + rad, at - 1 - rad, wide),
                    Step::Left => (at - rad, at + 1 + rad, wide),
                    Step::Down => (at + rad * wide, at - (rad + 1) * wide, 1),
                };
                for d in -rad..=rad {
                    add(&mut n, p[(come + d * along) as usize], 1.0);
                    add(&mut n, p[(gone + d * along) as usize], -1.0);
                }
            }
        }
        let here = p[at as usize];
        let o = &mut out[y * r.w() as usize + x];
        *o = here;
        if here[3] == 0 {
            return;
        }
        for c in 0..3 {
            let v = here[c] as usize;
            let (lo, hi) = (v.saturating_sub(far_off), (v + far_off).min(255));
            let k = &weight[lo + far_off - v..][..hi - lo + 1];
            let n = &n[c][lo..=hi];
            let (mut sum, mut all, mut at) = ([0.0f32; 4], [0.0f32; 4], [0.0f32, 1.0, 2.0, 3.0]);
            let (n4, k4) = (n.chunks_exact(4), k.chunks_exact(4));
            let rest = n4.remainder().iter().zip(k4.remainder());
            for (n, k) in n4.zip(k4) {
                for j in 0..4 {
                    let m = n[j] * k[j];
                    all[j] += m;
                    sum[j] += m * at[j];
                    at[j] += 4.0;
                }
            }
            let (mut all, mut sum): (f32, f32) = (all.iter().sum(), sum.iter().sum());
            for ((n, k), i) in rest.zip(at) {
                all += n * k;
                sum += n * k * i;
            }
            if all > 0.0 {
                o[c] = (lo as f32 + sum / all + 0.5) as u8;
            }
        }
    });
    out
}

/// The P² way (Jain and Chlamtac, 1985) to say about which value has `p` of a row of numbers
/// below it, looking at each of them once and keeping five. For many rows of numbers side by side.
struct Quantiles<const N: usize> {
    p: f32,
    q: [[f32; N]; 5],
    /// How many are up to the middle three of them; the first and the last speak for themselves.
    n: [[f32; N]; 3],
    seen: usize,
}

/// One of the middle three moves by one place if it stands a whole one from where it should:
/// along the curve through it and its neighbours, or straight if that would lead past one.
#[inline(always)]
fn moved(want: f32, n: (f32, f32, f32), q: (f32, f32, f32)) -> (f32, f32) {
    let (before, after) = (n.1 - n.0, n.2 - n.1);
    let d = want - n.1;
    let up = (d >= 1.0) & (after > 1.0);
    let down = (d <= -1.0) & (before > 1.0);
    let s = if up { 1.0 } else if down { -1.0 } else { 0.0 };
    let (rise, fall) = ((q.2 - q.1) / after, (q.1 - q.0) / before);
    let bent = q.1 + s / (after + before) * ((before + s) * rise + (after - s) * fall);
    let line = if up { q.1 + rise } else { q.1 - fall };
    let to = if (q.0 < bent) & (bent < q.2) { bent } else { line };
    (n.1 + s, if up | down { to } else { q.1 })
}

impl<const N: usize> Quantiles<N> {
    fn new(p: f32) -> Quantiles<N> {
        Quantiles { p, q: [[0.0; N]; 5], n: [[2.0; N], [3.0; N], [4.0; N]], seen: 0 }
    }

    fn add(&mut self, x: &[f32; N]) {
        if self.seen < 5 {
            self.q[self.seen] = *x;
            for i in (0..self.seen).rev() {
                let (low, high) = self.q.split_at_mut(i + 1);
                for (a, b) in low[i].iter_mut().zip(&mut high[0]) {
                    (*a, *b) = (a.min(*b), a.max(*b));
                }
            }
            self.seen += 1;
            return;
        }
        self.seen += 1;
        let last = self.seen as f32;
        let want = [self.p / 2.0, self.p, (1.0 + self.p) / 2.0].map(|s| 1.0 + (last - 1.0) * s);
        let ([q0, q1, q2, q3, q4], [n1, n2, n3]) = (&mut self.q, &mut self.n);
        for i in 0..N {
            let x = x[i];
            let one = |q: f32| if x < q { 1.0 } else { 0.0 };
            let (a, e) = (q0[i].min(x), q4[i].max(x));
            let (m1, m2, m3) = (n1[i] + one(q1[i]), n2[i] + one(q2[i]), n3[i] + one(q3[i]));
            let (m1, b) = moved(want[0], (1.0, m1, m2), (a, q1[i], q2[i]));
            let (m2, c) = moved(want[1], (m1, m2, m3), (b, q2[i], q3[i]));
            let (m3, d) = moved(want[2], (m2, m3, last), (c, q3[i], e));
            (q0[i], q1[i], q2[i], q3[i], q4[i]) = (a, b, c, d, e);
            (n1[i], n2[i], n3[i]) = (m1, m2, m3);
        }
    }

    /// After five of them at least.
    fn get(&self) -> &[f32; N] {
        &self.q[2]
    }
}

/// Sketch Blur: of a few pixels round about, the same few for every pixel, about the value that
/// `share` of them are darker than. Five `spots` at least.
pub fn sketch(px: &Raster, r: Rect, spots: &[(i32, i32)], share: f32) -> Vec<Px> {
    let w = r.w() as usize;
    let mut out = vec![[0; 4]; w * r.h() as usize];
    let mut row = [[0u8; 4]; TILE];
    for (y, line) in (r.y0..).zip(out.chunks_mut(w)) {
        let mut q = Quantiles::<{ 4 * TILE }>::new(share);
        let mut x = [0.0f32; 4 * TILE];
        for (dx, dy) in spots {
            px.read_row(r.x0 + dx, y + dy, &mut row[..w]);
            for (i, p) in row.iter().enumerate() {
                let a = p[3] as f32;
                (0..3).for_each(|k| x[k * TILE + i] = p[k] as f32 * a / 255.0);
                x[3 * TILE + i] = a;
            }
            q.add(&x);
        }
        let v = q.get();
        for (i, o) in line.iter_mut().enumerate() {
            let a = v[3 * TILE + i];
            let one = |k: usize| (v[k * TILE + i] * 255.0 / a + 0.5) as u8;
            *o = if a < 0.5 { [0; 4] } else { [one(0), one(1), one(2), (a + 0.5) as u8] };
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noisy(w: u32, h: u32, seed: u32) -> Raster {
        let mut s = seed;
        let mut next = || {
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            (s >> 24) as u8
        };
        let px: Vec<Px> = (0..w * h).map(|i| [next(), next(), next(), if i % 7 == 0 { next() } else { 255 }]).collect();
        Raster::from_pixels(w, h, &px)
    }

    /// Against counting all of them afresh for every pixel.
    #[test]
    fn counted_as_it_slides() {
        let p = noisy(60, 50, 5);
        let r = Rect::new(3, 2, 41, 33);
        for (radius, share) in [(1, 0.5), (4, 0.0), (6, 0.25), (9, 1.0)] {
            let got = [true, false].map(|all| percentile(&p, r, radius, share, all));
            for (i, (g, f)) in got[0].iter().zip(&got[1]).enumerate() {
                let (x, y) = (r.x0 + i as i32 % r.w(), r.y0 + i as i32 / r.w());
                for k in 0..4 {
                    let (mut all, mut there) = (vec![], vec![]);
                    for dy in -radius..=radius {
                        for dx in -radius..=radius {
                            if ((dx * dx + dy * dy) as f64) < (radius as f64 + 0.5).powi(2) {
                                let q = p.get(x + dx, y + dy);
                                all.push(if k == 3 { q[3] } else { ((q[k] as u32 * q[3] as u32 + 127) / 255) as u8 });
                                there.extend((q[3] > 0).then_some(q[k]));
                            }
                        }
                    }
                    for (got, of) in [(g[k], &mut all), (f[k], &mut there)] {
                        of.sort();
                        assert_eq!(got, of[(share as f64 * (of.len() - 1) as f64).round() as usize], "{radius} at {x}, {y}");
                    }
                }
            }
        }
    }

    #[test]
    fn surface_as_it_slides() {
        let p = noisy(60, 50, 9);
        let r = Rect::new(0, 0, 37, 30);
        for (radius, t) in [(1, 100.0), (5, 15.0), (3, 1.0)] {
            let got = surface(&p, r, radius, t);
            for (i, g) in got.iter().enumerate() {
                let (x, y) = (i as i32 % r.w(), i as i32 / r.w());
                let here = p.get(x, y);
                assert_eq!(g[3], here[3]);
                for k in 0..3 {
                    let (mut sum, mut all) = (0.0f64, 0.0f64);
                    for dy in -radius..=radius {
                        for dx in -radius..=radius {
                            let q = p.get(x + dx, y + dy);
                            let m = q[3] as f64 * (1.0 - (q[k] as f64 - here[k] as f64).abs() / (2.5 * t as f64)).max(0.0);
                            (sum, all) = (sum + m * q[k] as f64, all + m);
                        }
                    }
                    let want = if here[3] == 0 { here[k] as f64 } else { sum / all };
                    assert!((g[k] as f64 - want).abs() < 0.52, "{radius} at {x}, {y}: {} {want}", g[k]);
                }
            }
        }
    }

    #[test]
    fn about_the_right_value() {
        // Every number from 0 to 999 once, shuffled, in two orders at once.
        for p in [0.1f32, 0.5, 0.9] {
            let mut q = Quantiles::<2>::new(p);
            (0..1000).for_each(|i| q.add(&[(i * 617 % 1000) as f32, (i * 383 % 1000) as f32]));
            assert!(q.get().iter().all(|v| (v - p * 1000.0).abs() < 15.0), "{p}: {:?}", q.get());
        }
        let mut q = Quantiles::<1>::new(0.5);
        (0..40).for_each(|_| q.add(&[7.0]));
        assert_eq!(q.get(), &[7.0]);
        // The first five are simply put in order.
        let mut q = Quantiles::<1>::new(0.5);
        [5.0, 1.0, 4.0, 2.0, 3.0].map(|v| q.add(&[v]));
        assert_eq!(q.q, [[1.0], [2.0], [3.0], [4.0], [5.0]]);
    }
}
