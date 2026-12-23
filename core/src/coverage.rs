//! How much of each pixel a shape covers, worked out exactly from its outline (no sampling grid),
//! so edges are as smooth as 256 steps allow.

use crate::geom::{pt, Pt, Rect};
use rayon::prelude::*;

/// Coverage for the pixels of `area`, 0 to 255, nothing outside it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mask {
    pub area: Rect,
    cov: Vec<u8>,
}

impl Mask {
    /// Coverage worked out some other way, row by row.
    pub fn of(area: Rect, cov: Vec<u8>) -> Mask {
        assert_eq!(cov.len(), (area.w() * area.h()) as usize);
        Mask { area, cov }
    }

    pub fn get(&self, x: i32, y: i32) -> u8 {
        if !self.area.contains(x, y) {
            return 0;
        }
        self.cov[(y - self.area.y0) as usize * self.area.w() as usize + (x - self.area.x0) as usize]
    }

    /// The coverage from `x`, `y` rightwards.
    pub fn read_row(&self, x: i32, y: i32, out: &mut [u8]) {
        out.fill(0);
        let a = self.area;
        let (from, to) = (x.max(a.x0), (x + out.len() as i32).min(a.x1));
        if y < a.y0 || y >= a.y1 || from >= to {
            return;
        }
        let at = (y - a.y0) as usize * a.w() as usize + (from - a.x0) as usize;
        let n = (to - from) as usize;
        out[(from - x) as usize..][..n].copy_from_slice(&self.cov[at..][..n]);
    }

    /// Fills closed outlines, kept inside `clip`. Holes run the other way round from what they are in.
    /// Outlines must not cross themselves or each other (`Selection` sees to that).
    pub fn fill(contours: &[Vec<Pt>], clip: Rect, smooth: bool) -> Mask {
        let area = Rect::around(contours.iter().flatten().copied()).and(clip);
        if area.is_empty() {
            return Mask::default();
        }
        let (w, h) = (area.w() as usize, area.h() as usize);
        // Two spare columns: an edge on the right border still writes to the cells after it.
        let mut acc = Accumulator { w: w + 2, h, width: w as f64, a: vec![0.0; (w + 2) * h] };
        let org = pt(area.x0 as f64, area.y0 as f64);
        for c in contours {
            for i in 0..c.len() {
                acc.edge(c[i] - org, c[(i + 1) % c.len()] - org);
            }
        }
        let mut cov = vec![0u8; w * h];
        acc.a.par_chunks(w + 2).zip(cov.par_chunks_mut(w)).for_each(|(row, out)| {
            let mut sum = 0.0f32;
            for (a, o) in row.iter().zip(out) {
                sum += a;
                let v = sum.abs().min(1.0);
                *o = if smooth { (v * 255.0 + 0.5) as u8 } else if v >= 0.5 { 255 } else { 0 };
            }
        });
        Mask { area, cov }
    }
}

/// Every edge adds, per row, the area it cuts off to its right; a running sum then gives coverage.
struct Accumulator {
    w: usize,
    h: usize,
    width: f64,
    a: Vec<f32>,
}

impl Accumulator {
    /// Splits an edge where it passes the left or right border; what is beyond runs along the border.
    fn edge(&mut self, p: Pt, q: Pt) {
        if p.y == q.y {
            return;
        }
        let mut cuts = [0.0, 1.0, 1.0, 1.0];
        let mut n = 1;
        for border in [0.0, self.width] {
            let t = (border - p.x) / (q.x - p.x);
            if t > 0.0 && t < 1.0 {
                cuts[n] = t;
                n += 1;
            }
        }
        if n == 3 && cuts[1] > cuts[2] {
            cuts.swap(1, 2);
        }
        cuts[n] = 1.0;
        for i in 0..n {
            let fix = |t: f64| if t >= 1.0 { q } else { p.lerp(q, t) };
            let (mut a, mut b) = (fix(cuts[i]), fix(cuts[i + 1]));
            a.x = a.x.clamp(0.0, self.width);
            b.x = b.x.clamp(0.0, self.width);
            self.line(a, b);
        }
    }

    fn line(&mut self, p: Pt, q: Pt) {
        if p.y == q.y {
            return;
        }
        let (dir, p, q) = if p.y < q.y { (1.0, p, q) } else { (-1.0, q, p) };
        let slope = (q.x - p.x) / (q.y - p.y);
        let mut x = if p.y < 0.0 { p.x - p.y * slope } else { p.x };
        for y in p.y.max(0.0) as usize..self.h.min(q.y.ceil().max(0.0) as usize) {
            let row = &mut self.a[y * self.w..][..self.w];
            let dy = ((y + 1) as f64).min(q.y) - (y as f64).max(p.y);
            let next = x + slope * dy;
            let d = dy * dir;
            let (l, r) = if x < next { (x, next) } else { (next, x) };
            let first = l.floor();
            let i = first as usize;
            let last = r.ceil() as usize;
            let mut add = |at: usize, v: f64| row[at] += v as f32;
            if last <= i + 1 {
                let mid = 0.5 * (x + next) - first;
                add(i, d - d * mid);
                add(i + 1, d * mid);
            } else {
                let s = 1.0 / (r - l);
                let head = 1.0 - (l - first);
                let a0 = 0.5 * s * head * head;
                let tail = r - last as f64 + 1.0;
                let am = 0.5 * s * tail * tail;
                add(i, d * a0);
                if last == i + 2 {
                    add(i + 1, d * (1.0 - a0 - am));
                } else {
                    let a1 = s * (1.5 - (l - first));
                    add(i + 1, d * (a1 - a0));
                    for at in i + 2..last - 1 {
                        add(at, d * s);
                    }
                    let a2 = a1 + (last - i - 3) as f64 * s;
                    add(last - 1, d * (1.0 - a2 - am));
                }
                add(last, d * am);
            }
            x = next;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<Pt> {
        vec![pt(x0, y0), pt(x1, y0), pt(x1, y1), pt(x0, y1)]
    }

    #[test]
    fn whole_pixels_are_whole() {
        let m = Mask::fill(&[square(2.0, 3.0, 6.0, 5.0)], Rect::sized(10, 10), true);
        assert_eq!(m.area, Rect::new(2, 3, 6, 5));
        for y in 0..10 {
            for x in 0..10 {
                assert_eq!(m.get(x, y), if (2..6).contains(&x) && (3..5).contains(&y) { 255 } else { 0 });
            }
        }
    }

    #[test]
    fn part_pixels_are_their_area() {
        let m = Mask::fill(&[square(1.5, 1.25, 3.0, 2.0)], Rect::sized(10, 10), true);
        assert_eq!((m.get(1, 1), m.get(2, 1)), (96, 191));
        // A half-covered pixel along a slope.
        let m = Mask::fill(&[vec![pt(0.0, 0.0), pt(8.0, 8.0), pt(0.0, 8.0)]], Rect::sized(10, 10), true);
        assert_eq!((m.get(3, 3), m.get(2, 3), m.get(4, 3)), (128, 255, 0));
    }

    #[test]
    fn what_sticks_out_is_cut_off_and_holes_are_holes() {
        let m = Mask::fill(&[square(-50.0, -50.0, 500.0, 500.0)], Rect::sized(20, 10), true);
        assert!((0..10).all(|y| (0..20).all(|x| m.get(x, y) == 255)));
        let hole: Vec<Pt> = square(4.0, 4.0, 6.0, 6.0).into_iter().rev().collect();
        let m = Mask::fill(&[square(-5.0, 0.0, 10.0, 10.0), hole], Rect::sized(20, 10), true);
        assert_eq!((m.get(5, 5), m.get(3, 5), m.get(6, 5), m.get(12, 5)), (0, 255, 255, 0));
        // A slanted edge that leaves the picture on the left and on the right.
        let m = Mask::fill(&[vec![pt(-10.0, 0.0), pt(30.0, 0.0), pt(30.0, 10.0), pt(-10.0, 10.0)]], Rect::sized(7, 10), false);
        assert!((0..10).all(|y| (0..7).all(|x| m.get(x, y) == 255)));
    }
}
