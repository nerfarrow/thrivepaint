//! Which of many triangles is nearest to a point.

use super::{
    super::{solid::dot, P3},
    clay::onto,
};
use rayon::prelude::*;

/// Triangles in boxes in boxes: the two in box `i` are `2i` and `2i + 1`, and the last ones hold a few
/// triangles each.
pub(super) struct Near {
    all: Vec<([P3; 3], P3, u32)>,
    boxes: Vec<(P3, P3)>,
    /// The number of the first of the last boxes, and so also how many of them there are.
    last: usize,
}

const FEW: usize = 4;

impl Near {
    /// Each with the way it faces and its number.
    pub fn new(mut all: Vec<([P3; 3], P3, u32)>) -> Near {
        let last = all.len().div_ceil(FEW).max(1).next_power_of_two();
        fn sort(v: &mut [([P3; 3], P3, u32)], parts: usize) {
            if parts < 2 || v.len() < 2 {
                return;
            }
            let of = |t: &([P3; 3], P3, u32), i: usize| t.0[0][i] + t.0[1][i] + t.0[2][i];
            let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
            for t in v.iter() {
                (0..3).for_each(|i| (lo[i], hi[i]) = (lo[i].min(of(t, i)), hi[i].max(of(t, i))));
            }
            let axis = (0..3).max_by(|a, b| (hi[*a] - lo[*a]).total_cmp(&(hi[*b] - lo[*b]))).expect("three");
            let half = v.len() / 2;
            v.select_nth_unstable_by(half, |a, b| of(a, axis).total_cmp(&of(b, axis)));
            let (a, b) = v.split_at_mut(half);
            if a.len() > 4096 {
                rayon::join(|| sort(a, parts / 2), || sort(b, parts / 2));
            } else {
                sort(a, parts / 2);
                sort(b, parts / 2);
            }
        }
        sort(&mut all, last);
        let mut near = Near { all, boxes: vec![([f32::MAX; 3], [f32::MIN; 3]); last * 2], last };
        let ends: Vec<(P3, P3)> = (0..last).into_par_iter().map(|i| {
            near.all[near.range(i)].iter().flat_map(|t| t.0).fold(([f32::MAX; 3], [f32::MIN; 3]), |(lo, hi), p| (std::array::from_fn(|i| lo[i].min(p[i])), std::array::from_fn(|i| hi[i].max(p[i]))))
        }).collect();
        near.boxes[last..].copy_from_slice(&ends);
        for i in (1..last).rev() {
            let (a, b) = (near.boxes[i * 2], near.boxes[i * 2 + 1]);
            near.boxes[i] = (std::array::from_fn(|k| a.0[k].min(b.0[k])), std::array::from_fn(|k| a.1[k].max(b.1[k])));
        }
        near
    }

    /// The triangles in the last box with that number: as they were halved again and again.
    fn range(&self, i: usize) -> std::ops::Range<usize> {
        let (mut from, mut to, mut parts) = (0, self.all.len(), self.last);
        let mut i = i;
        while parts > 1 {
            let half = from + (to - from) / 2;
            parts /= 2;
            if i < parts {
                to = half;
            } else {
                (from, i) = (half, i - parts);
            }
        }
        from..to
    }

    /// The number of the one that is nearest and how much each of its corners counts at its nearest point,
    /// of those that face somewhat like `dir`; if there are none, of all. And how far that is.
    pub fn find(&self, p: P3, dir: Option<P3>) -> Option<(u32, [f32; 3], f32)> {
        let mut best: Option<(u32, [f32; 3], f32)> = None;
        let most = |b: &Option<(u32, [f32; 3], f32)>| b.map_or(f32::MAX, |b| b.2);
        let away = |i: usize| {
            let (lo, hi) = self.boxes[i];
            (0..3).map(|k| (lo[k] - p[k]).max(p[k] - hi[k]).max(0.0)).map(|d| d * d).sum::<f32>()
        };
        let mut open = vec![(away(1), 1usize)];
        while let Some((d, i)) = open.pop() {
            // Nothing in it: then it is as far away as can be.
            if d >= most(&best) || self.boxes[i].0[0] > self.boxes[i].1[0] {
                continue;
            }
            if i >= self.last {
                for (t, n, f) in &self.all[self.range(i - self.last)] {
                    if dir.is_some_and(|dir| dot(dir, *n) < 0.0) {
                        continue;
                    }
                    let (q, w) = onto(*t, p);
                    let d = super::clay::far(q, p);
                    if d < most(&best) {
                        best = Some((*f, w, d));
                    }
                }
                continue;
            }
            let (a, b) = ((away(i * 2), i * 2), (away(i * 2 + 1), i * 2 + 1));
            // The nearer one first, so last onto the pile.
            let (far, near) = if a.0 > b.0 { (a, b) } else { (b, a) };
            open.push(far);
            open.push(near);
        }
        if best.is_none() && dir.is_some() { self.find(p, None) } else { best.map(|b| (b.0, b.1, b.2.sqrt())) }
    }
}
