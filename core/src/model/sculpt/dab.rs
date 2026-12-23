//! What a hand does to the surface at one place.

use super::{
    super::{solid::{cross, dot, sub, unit}, P3},
    clay::{add, by, far, beside, Clay},
};
use rayon::prelude::*;
use std::collections::HashMap;

/// So many sides of triangles the ball is across from its middle, at least.
const FINE: f32 = 9.0;

/// Where it is done, and on what.
#[derive(Clone, Copy)]
pub(super) struct Spot {
    /// The triangle that is seen there.
    pub on: usize,
    pub c: P3,
    pub r: f32,
    /// Towards the one who looks.
    pub out: P3,
}

/// How much of it there is at a point: all in the middle of the ball, nothing at its edge.
fn fall(c: P3, r: f32, p: P3) -> f32 {
    let d = far(c, p) / (r * r);
    if d >= 1.0 { 0.0 } else { (1.0 - d) * (1.0 - d) }
}

/// How much may happen at a place.
pub(super) type Limit<'a> = &'a (dyn Fn(P3) -> f32 + Sync);

impl Clay {
    /// The triangles round there, as small as they have to be.
    fn region(&mut self, on: usize, c: P3, r: f32, side: f32) -> Vec<u32> {
        let found = self.reach(on, (c, r));
        let n = self.s.faces.len() as u32;
        if self.refine(&found, (c, r), side).is_empty() {
            return found;
        }
        // The one it began with may lie somewhere else by now: only a piece of it is left.
        let new = n..self.s.faces.len() as u32;
        let start = found.into_iter().chain(new).min_by(|a, b| beside(self.corners(*a as usize), c).total_cmp(&beside(self.corners(*b as usize), c)));
        start.map_or(vec![], |f| self.reach(f as usize, (c, r)))
    }

    /// The triangle on the other side of a wall, seen from a point on this one, if it is so near.
    fn behind(&self, c: P3, n: P3, r: f32) -> Option<usize> {
        let way = by(n, -1.0);
        self.all().filter(|f| !self.is_dead(*f)).filter_map(|f| {
            let [a, b, d] = self.corners(f);
            let (u, v, w) = (sub(b, a), sub(d, a), sub(c, a));
            let h = cross(way, v);
            let det = dot(u, h);
            if det.abs() < 1e-20 {
                return None;
            }
            let x = dot(w, h) / det;
            let q = cross(w, u);
            let y = dot(way, q) / det;
            let t = dot(v, q) / det;
            (x >= 0.0 && y >= 0.0 && x + y <= 1.0 && t > r * 1e-3 && t < r).then_some((f, t))
        }).min_by(|a, b| a.1.total_cmp(&b.1)).map(|f| f.0)
    }

    /// Which way the surface faces there as a whole.
    fn facing(&self, at: &Spot, faces: &[u32]) -> P3 {
        // Some files have everything inside out.
        let sign = if dot(self.flat(at.on), at.out) < 0.0 { -1.0 } else { 1.0 };
        let mut sum = [0.0; 3];
        for f in faces {
            let [a, b, c] = self.corners(*f as usize);
            let middle = by(add(a, add(b, c)), 1.0 / 3.0);
            sum = add(sum, by(self.flat(*f as usize), fall(at.c, at.r, middle)));
        }
        let n = unit(by(sum, sign));
        if n == [0.0; 3] { at.out } else { n }
    }

    /// The surface out towards where it faces, or in. Out goes only what faces there: a thin wall gets
    /// thicker. In goes the wall with all there is to it, so that nothing is pushed through it.
    pub(super) fn pull(&mut self, at: &Spot, by_: f32, limit: Limit) {
        let mut faces = self.region(at.on, at.c, at.r, at.r / FINE);
        let on = self.nearest(&faces, at.c).unwrap_or(at.on);
        let n = self.facing(&Spot { on, ..*at }, &faces);
        let inwards = by_ < 0.0;
        if inwards {
            if let Some(b) = self.behind(at.c, n, at.r) {
                faces.extend(self.region(b, at.c, at.r, at.r / FINE));
                faces.retain(|f| !self.is_dead(*f as usize));
            }
        }
        let sign = if dot(self.flat(on), at.out) < 0.0 { -1.0 } else { 1.0 };
        let points = self.points_of(&faces);
        let me = &*self;
        let new: Vec<(u32, P3)> = points.par_iter().with_min_len(256).filter_map(|p| {
            let q = me.s.points[*p as usize];
            let mut k = fall(at.c, at.r, q);
            if k > 0.0 && !inwards {
                let own = unit(me.around(*p).fold([0.0; 3], |s, (f, _)| add(s, me.flat(f))));
                k *= ((dot(own, n) * sign + 0.3) / 0.3).clamp(0.0, 1.0);
            }
            (k > 0.0).then(|| (*p, add(q, by(n, by_ * k * limit(q)))))
        }).collect();
        new.into_iter().for_each(|(p, q)| self.put(p, q));
    }

    fn nearest(&self, faces: &[u32], c: P3) -> Option<usize> {
        faces.iter().map(|f| *f as usize).min_by(|a, b| beside(self.corners(*a), c).total_cmp(&beside(self.corners(*b), c)))
    }

    /// Every point towards the middle of those round it.
    pub(super) fn smooth(&mut self, at: &Spot, k: f32, limit: Limit) {
        let side = at.r / FINE;
        let faces = self.region(at.on, at.c, at.r, side);
        let points: Vec<(u32, f32)> = self.points_of(&faces).into_iter().map(|p| (p, self.s.points[p as usize])).map(|(p, q)| (p, fall(at.c, at.r, q) * k * limit(q))).filter(|p| p.1 > 0.0).collect();
        if points.is_empty() {
            return;
        }
        // The finer it is the less far one time reaches.
        let many: f32 = faces.iter().map(|f| dot(self.flat(*f as usize), self.flat(*f as usize)).sqrt()).sum::<f32>() / faces.len() as f32;
        let times = (side * side / many.max(f32::MIN_POSITIVE)).clamp(4.0, 24.0) as usize;
        for _ in 0..times {
            let me = &*self;
            let new: Vec<(u32, P3)> = points.par_iter().with_min_len(256).filter_map(|(p, k)| {
                // Round a point inside a surface every neighbour is met twice, at an open edge two are only once.
                let mut beside: Vec<(u32, u32)> = vec![];
                for q in me.around(*p).flat_map(|(f, k)| [1, 2].map(|i| me.s.faces[f].p[(k + i) % 3])) {
                    match beside.iter_mut().find(|b| b.0 == q) {
                        Some(b) => b.1 += 1,
                        None => beside.push((q, 1)),
                    }
                }
                let open = beside.iter().any(|b| b.1 % 2 == 1);
                let mut sum = [0.0; 3];
                let mut n = 0.0;
                for (q, _) in beside.iter().filter(|b| !open || b.1 % 2 == 1) {
                    (sum, n) = (add(sum, sub(me.s.points[*q as usize], at.c)), n + 1.0);
                }
                let here = sub(me.s.points[*p as usize], at.c);
                (n > 0.0).then(|| (*p, add(at.c, add(here, by(sub(by(sum, 1.0 / n), here), k * 0.8)))))
            }).collect();
            new.into_iter().for_each(|(p, q)| self.put(p, q));
        }
    }
}

/// What a hand has got hold of.
pub(super) struct Grip {
    c: P3,
    r: f32,
    side: f32,
    /// Points, where they were, and how much they go along.
    held: Vec<(u32, P3, f32)>,
    number: HashMap<u32, u32>,
}

impl Grip {
    /// A thin wall is taken hold of with both its sides.
    pub fn new(clay: &mut Clay, at: &Spot, limit: Limit) -> Grip {
        let side = at.r / FINE;
        let mut faces = clay.region(at.on, at.c, at.r, side);
        let on = clay.nearest(&faces, at.c).unwrap_or(at.on);
        let n = clay.facing(&Spot { on, ..*at }, &faces);
        if let Some(b) = clay.behind(at.c, n, at.r) {
            faces.extend(clay.region(b, at.c, at.r, side));
            faces.retain(|f| !clay.is_dead(*f as usize));
        }
        let held: Vec<(u32, P3, f32)> = clay.points_of(&faces).into_iter().map(|p| (p, clay.s.points[p as usize])).map(|(p, q)| (p, q, fall(at.c, at.r, q) * limit(q))).filter(|h| h.2 > 0.0).collect();
        Grip { c: at.c, r: at.r, side, number: held.iter().enumerate().map(|(i, h)| (h.0, i as u32)).collect(), held }
    }

    pub fn follow(&mut self, clay: &mut Clay, d: P3, limit: Limit) {
        for (p, home, k) in &self.held {
            clay.put(*p, add(*home, by(d, *k)));
        }
        // What gets long on the way is cut into shorter ones.
        let longest = 1.5 * self.side;
        for _ in 0..8 {
            clay.round();
            let mut faces = vec![];
            for (p, ..) in &self.held {
                let there: Vec<usize> = clay.around(*p).map(|(f, _)| f).collect();
                there.into_iter().for_each(|f| if clay.see_face(f) { faces.push(f as u32) });
            }
            let made = clay.refine(&faces, (self.c, f32::INFINITY), longest);
            if made.is_empty() {
                break;
            }
            for [m, a, b] in made {
                let home = |p: u32| self.number.get(&p).map_or(clay.s.points[p as usize], |i| self.held[*i as usize].1);
                let home = by(add(home(a), home(b)), 0.5);
                let k = fall(self.c, self.r, home) * limit(home);
                if k > 0.0 {
                    self.number.insert(m, self.held.len() as u32);
                    self.held.push((m, home, k));
                }
                clay.put(m, add(home, by(d, k)));
            }
        }
    }
}

