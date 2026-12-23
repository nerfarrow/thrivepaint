//! Which few colors a model gets along with: one filament each.

use super::{Cargo, Wear};
use crate::Px;
use rayon::prelude::*;
use std::collections::HashMap;

/// How far apart two colors look, squared.
pub fn apart(a: [f32; 3], b: [f32; 3]) -> f32 {
    let red = (a[0] + b[0]) / 510.0;
    let d: [f32; 3] = std::array::from_fn(|i| (a[i] - b[i]).powi(2));
    ((2.0 + red) * d[0] + 4.0 * d[1] + (3.0 - red) * d[2]) / 9.0
}

pub fn floats(c: Px) -> [f32; 3] {
    [c[0] as f32, c[1] as f32, c[2] as f32]
}

/// The one of them that is nearest to a color.
pub fn nearest(all: &[Px], c: Px) -> usize {
    if let Some(i) = all.iter().position(|a| *a == c) {
        return i;
    }
    let c = floats(c);
    (0..all.len()).min_by(|a, b| apart(floats(all[*a]), c).total_cmp(&apart(floats(all[*b]), c))).unwrap_or(0)
}

/// A few colors that are nearly the same.
#[derive(Clone, Copy, Default)]
struct Group {
    n: f64,
    sum: [f64; 3],
    /// The one there is most of, and how much.
    top: (Px, f64),
}

impl Group {
    fn mean(&self) -> [f32; 3] {
        self.sum.map(|s| (s / self.n.max(1e-30)) as f32)
    }
}

/// `most` colors or fewer, the one with the largest part of the surface first.
pub fn of(c: &Cargo, wears: &[Wear], places: &[Vec<Px>], most: usize) -> Vec<Px> {
    let (solid, paint) = (c.on.solid, c.on.paint);
    let area = |f: u32| {
        let p = solid.faces[f as usize].p.map(|i| solid.points[i as usize]);
        let n = super::super::solid::cross(super::super::solid::sub(p[1], p[0]), super::super::solid::sub(p[2], p[0]));
        super::super::solid::dot(n, n).sqrt() as f64 / 2.0
    };
    // Where one color goes over into the next is something between them that nobody meant. `edges`: count that too.
    let count = |edges: bool| -> HashMap<Px, f64> {
        let add = |mut a: HashMap<Px, f64>, b: HashMap<Px, f64>| {
            b.into_iter().for_each(|(c, n)| *a.entry(c).or_default() += n);
            a
        };
        c.faces.par_iter().zip(wears).zip(places).fold(HashMap::new, |mut all: HashMap<Px, f64>, ((f, w), px)| {
            if let Wear::One(c) = w {
                *all.entry(*c).or_default() += area(*f);
                return all;
            }
            let (wide, high) = paint.grid.sheet(*f as usize).counts();
            let each = area(*f) * 2.0 / (wide * high) as f64;
            // Mostly it is the same as the last one.
            let mut last = ([0; 4], 0.0);
            for (n, here) in px.iter().enumerate().filter(|(_, c)| c[3] > 0) {
                let same = |m: usize| px[m][3] == 0 || (0..3).all(|i| px[m][i].abs_diff(here[i]) <= 20);
                if edges || (n % wide + 1 == wide || same(n + 1)) && (n / wide + 1 == high || same(n + wide)) && (n % wide == 0 || same(n - 1)) && (n < wide || same(n - wide)) {
                    if last.0 != *here {
                        *all.entry(last.0).or_default() += last.1;
                        last = (*here, 0.0);
                    }
                    last.1 += each;
                }
            }
            *all.entry(last.0).or_default() += last.1;
            all
        }).reduce(HashMap::new, add)
    };
    let all: f64 = c.faces.par_iter().map(|f| area(*f)).sum();
    let mut has = count(false);
    has.remove(&[0; 4]);
    if has.values().sum::<f64>() < all * 0.2 {
        has = count(true);
        has.remove(&[0; 4]);
    }
    // So alike that nobody sees it they are one.
    let mut groups: HashMap<[u8; 3], Group> = HashMap::new();
    for (c, n) in has {
        let g = groups.entry([c[0] >> 3, c[1] >> 3, c[2] >> 3]).or_default();
        g.n += n;
        (0..3).for_each(|i| g.sum[i] += c[i] as f64 * n);
        if n > g.top.1 || n == g.top.1 && c > g.top.0 {
            g.top = (c, n);
        }
    }
    let mut groups: Vec<([u8; 3], Group)> = groups.into_iter().collect();
    groups.sort_unstable_by(|a, b| b.1.n.total_cmp(&a.1.n).then(a.0.cmp(&b.0)));
    let groups: Vec<Group> = groups.into_iter().map(|g| g.1).collect();
    let Some(first) = groups.first() else { return vec![super::super::figure::GRAY] };
    let mut to = vec![floats(first.top.0)];
    let near = |to: &[[f32; 3]], g: &Group| (0..to.len()).map(|i| (i, apart(to[i], g.mean()))).min_by(|a, b| a.1.total_cmp(&b.1)).expect("there is one");
    let total: f64 = groups.iter().map(|g| g.n).sum();
    loop {
        // Each goes to the middle of what is nearest to it, or is the color most of that has.
        for _ in 0..8 {
            let mut sums = vec![Group::default(); to.len()];
            for g in &groups {
                let s = &mut sums[near(&to, g).0];
                s.n += g.n;
                (0..3).for_each(|i| s.sum[i] += g.sum[i]);
                if g.top.1 > s.top.1 {
                    s.top = g.top;
                }
            }
            let new: Vec<[f32; 3]> = sums.iter().zip(&to).map(|(s, was)| if s.n == 0.0 { *was } else if s.top.1 > 0.3 * s.n { floats(s.top.0) } else { s.mean() }).collect();
            if std::mem::replace(&mut to, new.clone()) == new {
                break;
            }
        }
        let off: f64 = groups.iter().map(|g| g.n * near(&to, g).1 as f64).sum();
        // One more doesn't show, or there may be no more.
        if to.len() >= most || off < total * 3.0 {
            break;
        }
        let next = groups.iter().max_by(|a, b| (a.n * near(&to, a).1 as f64).total_cmp(&(b.n * near(&to, b).1 as f64))).expect("there is one");
        to.push(floats(next.top.0));
    }
    let mut sizes = vec![0.0; to.len()];
    groups.iter().for_each(|g| sizes[near(&to, g).0] += g.n);
    let mut order: Vec<usize> = (0..to.len()).filter(|i| sizes[*i] > 0.0).collect();
    order.sort_by(|a, b| sizes[*b].total_cmp(&sizes[*a]));
    let mut out: Vec<Px> = order.into_iter().map(|i| to[i].map(|v| v.round().clamp(0.0, 255.0) as u8)).map(|[r, g, b]| [r, g, b, 255]).collect();
    let mut seen = std::collections::HashSet::new();
    out.retain(|c| seen.insert(*c));
    out
}
