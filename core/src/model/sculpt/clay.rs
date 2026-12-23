//! The surface of a model while a hand works on it: its points can be moved, and where there are too
//! few for that it gets more. Every triangle knows its neighbours by the points it shares with them,
//! and of which old one it is a piece, so that colors and paint go along.

use super::super::{
    see::{bright, dark},
    solid::{cross, dot, large, small, sub, unit, Small, Solid, ROUND},
    Face, Group, P3,
};
use rayon::prelude::*;
use std::{ops::Range, sync::{Arc, OnceLock}};

pub(super) const NONE: u32 = u32::MAX;

/// What piece of an old triangle one is: how much each corner of that counts at each of its own.
#[derive(Clone, Copy)]
pub(super) struct Bit {
    pub of: u32,
    pub w: [[f32; 3]; 3],
    /// It took the place of several, and that is only about where it lies.
    pub loose: bool,
}

const WHOLE: [[f32; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

impl Bit {
    /// All of that triangle.
    pub fn whole(&self) -> bool {
        !self.loose && self.w == WHOLE
    }
}

pub struct Clay {
    /// As it is now. What was merged away is still there, with all three corners at one point.
    pub(super) s: Solid,
    pub(super) of: Arc<Solid>,
    /// The triangles that can be changed, besides the new ones, which come after all others.
    span: Range<usize>,
    /// A corner is three times its triangle and which one it is there. For every point one that is at
    /// it, and for every corner the next at the same point.
    first: Vec<u32>,
    next: Vec<u32>,
    came: Vec<u32>,
    bits: Vec<Bit>,
    /// Who was looked at already in the round with the number `now`.
    faces_seen: Vec<u32>,
    points_seen: Vec<u32>,
    now: u32,
    /// Points that are somewhere else than when that was last asked, some more than once.
    moved: Vec<u32>,
    /// Where those began that weren't there at first.
    pub(super) born: Vec<P3>,
    gone: usize,
    /// The largest number in it, for knowing what is only rounding.
    most: f32,
    /// As many triangles as it may get.
    limit: usize,
    /// It is drawn round where it is nearly round, so that is also where new points go.
    pub(super) round: bool,
}

/// More than this nobody's processor draws while a hand moves.
const MANY: usize = 3_000_000;

pub(super) fn add(a: P3, b: P3) -> P3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub(super) fn by(a: P3, k: f32) -> P3 {
    a.map(|v| v * k)
}

fn mid(a: P3, b: P3) -> P3 {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * 0.5)
}

pub(super) fn far(a: P3, b: P3) -> f32 {
    let d = sub(a, b);
    dot(d, d)
}

impl Solid {
    /// All of it once more, to be changed.
    fn copy(&self) -> Solid {
        fn of<T: Copy + Send + Sync>(v: &[T]) -> Vec<T> {
            v.par_iter().copied().collect()
        }
        Solid {
            points: of(&self.points),
            faces: of(&self.faces),
            uv: of(&self.uv),
            tints: of(&self.tints),
            corners: of(&self.corners),
            looks: self.looks.clone(),
            groups: self.groups.iter().map(|g| Group { name: g.name.clone(), faces: g.faces.clone() }).collect(),
            up: self.up,
            unit: self.unit,
            missing: self.missing.clone(),
            beside: OnceLock::new(),
        }
    }
}

impl Clay {
    /// Of these triangles of a model only: what else is in it stays as it is.
    pub fn new(of: &Arc<Solid>, span: Range<usize>) -> Clay {
        let mut s = of.copy();
        let most = s.points.par_iter().map(|p| p.iter().fold(0.0, |m: f32, v| m.max(v.abs()))).reduce(|| 0.0, f32::max);
        let mut to: Vec<u32> = (0..s.points.len() as u32).collect();
        // Points a hair apart would come apart for everyone to see.
        let k = if most > 0.0 { 4e5 / most } else { 1.0 };
        let mut inside = vec![false; s.points.len()];
        s.faces[span.clone()].iter().flat_map(|f| f.p).for_each(|p| inside[p as usize] = true);
        let mut order: Vec<([i32; 3], u32)> = s.points.par_iter().enumerate().filter(|(i, _)| inside[*i]).map(|(i, p)| (p.map(|v| (v * k).round() as i32), i as u32)).collect();
        order.par_sort_unstable();
        for same in order.chunk_by(|a, b| a.0 == b.0).filter(|s| s.len() > 1) {
            same[1..].iter().for_each(|o| to[o.1 as usize] = same[0].1);
        }
        if span != (0..s.faces.len()) {
            // Those that also belong to a part that doesn't show stay there for that.
            let mut outside = vec![NONE; s.points.len()];
            s.faces.iter().enumerate().filter(|(i, _)| !span.contains(i)).flat_map(|(_, f)| f.p).for_each(|p| outside[p as usize] = 0);
            for i in (0..to.len()).filter(|i| inside[*i]) {
                let p = to[i] as usize;
                if outside[p] == 0 {
                    outside[p] = s.points.len() as u32;
                    s.points.push(s.points[p]);
                }
                if outside[p] != NONE {
                    to[i] = outside[p];
                }
            }
        }
        s.faces[span.clone()].par_iter_mut().for_each(|f| f.p = f.p.map(|p| to[p as usize]));
        let (n, m) = (s.faces.len(), s.points.len());
        let (mut first, mut next) = (vec![NONE; m], vec![NONE; n * 3]);
        for i in span.clone().rev() {
            let f = s.faces[i];
            if !dead(&f) {
                for (k, p) in f.p.iter().enumerate() {
                    let c = (i * 3 + k) as u32;
                    (next[c as usize], first[*p as usize]) = (first[*p as usize], c);
                }
            }
        }
        Clay { of: of.clone(), span, first, next, came: vec![NONE; n], bits: vec![], faces_seen: vec![0; n], points_seen: vec![0; m], now: 0, moved: vec![], born: vec![], gone: 0, most, limit: MANY.max(n + n / 2), round: true, s }
    }

    pub fn triangles(&self) -> usize {
        self.s.faces.len() - self.gone
    }

    /// All that may be seen and changed, also what was merged away.
    pub(super) fn all(&self) -> impl IndexedParallelIterator<Item = usize> + '_ {
        let old = self.came_first();
        let (a, n) = (self.span.len(), self.s.faces.len() - old);
        (0..a + n).into_par_iter().map(move |i| if i < a { self.span.start + i } else { old + i - a })
    }

    /// How many triangles the model had at first.
    pub(super) fn came_first(&self) -> usize {
        self.of.faces.len()
    }

    pub(super) fn is_dead(&self, f: usize) -> bool {
        dead(&self.s.faces[f])
    }

    pub(super) fn corners(&self, f: usize) -> [P3; 3] {
        self.s.faces[f].p.map(|p| self.s.points[p as usize])
    }

    /// Twice as long as the triangle is large.
    pub(super) fn flat(&self, f: usize) -> P3 {
        let [a, b, c] = self.corners(f);
        cross(sub(b, a), sub(c, a))
    }

    /// The triangles at a point, each with which of its corners that is.
    pub(super) fn around(&self, p: u32) -> impl Iterator<Item = (usize, usize)> + '_ {
        let some = |c: u32| (c != NONE).then_some(c);
        std::iter::successors(some(self.first[p as usize]), move |c| some(self.next[*c as usize])).map(|c| (c as usize / 3, c as usize % 3))
    }

    pub(super) fn piece(&self, f: usize) -> Option<&Bit> {
        self.bits.get(self.came[f] as usize)
    }

    /// The old triangle it is of, also if it isn't all of it.
    fn old(&self, f: usize) -> usize {
        self.piece(f).map_or(f, |b| b.of as usize)
    }

    pub(super) fn bit(&mut self, f: usize) -> &mut Bit {
        if self.came[f] == NONE {
            self.came[f] = self.bits.len() as u32;
            self.bits.push(Bit { of: f as u32, w: WHOLE, loose: false });
        }
        &mut self.bits[self.came[f] as usize]
    }

    /// Begins a new round in which nobody was looked at yet.
    pub(super) fn round(&mut self) {
        self.now += 1;
    }

    pub(super) fn see_face(&mut self, f: usize) -> bool {
        std::mem::replace(&mut self.faces_seen[f], self.now) != self.now
    }

    pub(super) fn see_point(&mut self, p: u32) -> bool {
        std::mem::replace(&mut self.points_seen[p as usize], self.now) != self.now
    }

    pub(super) fn put(&mut self, p: u32, to: P3) {
        // Nothing can be reckoned with what lies beyond all bounds.
        if to.iter().all(|v| v.abs() < 1e18) {
            self.s.points[p as usize] = to;
            self.moved.push(p);
        }
    }

    fn unlink(&mut self, p: u32, c: u32) {
        let mut at = self.first[p as usize];
        if at == c {
            self.first[p as usize] = self.next[c as usize];
            return;
        }
        while at != NONE {
            let next = self.next[at as usize];
            if next == c {
                self.next[at as usize] = self.next[c as usize];
                return;
            }
            at = next;
        }
    }

    fn link(&mut self, p: u32, c: u32) {
        (self.next[c as usize], self.first[p as usize]) = (self.first[p as usize], c);
    }

    /// Those that have both points.
    pub(super) fn at_edge(&self, a: u32, b: u32) -> impl Iterator<Item = usize> + '_ {
        self.around(a).filter(move |(f, _)| self.s.faces[*f].p.contains(&b)).map(|(f, _)| f)
    }

    /// Its longest side. Two triangles never disagree on which of two is the longer one.
    fn longest(&self, f: usize) -> (f32, u32, u32) {
        let p = self.s.faces[f].p;
        let one = |k: usize| {
            let (a, b) = (p[k], p[(k + 1) % 3]);
            (far(self.s.points[a as usize], self.s.points[b as usize]), a.min(b), a.max(b))
        };
        let more = |a: (f32, u32, u32), b: (f32, u32, u32)| if a.0.total_cmp(&b.0).then((a.1, a.2).cmp(&(b.1, b.2))).is_gt() { a } else { b };
        more(more(one(0), one(1)), one(2))
    }

    /// How far the round surface that is drawn there is from the middle between two points. Where it is
    /// flat that is nothing, and along a sharp edge what both sides of it have to say.
    fn bulge(&self, a: u32, b: u32, there: &[usize]) -> P3 {
        let (p, q) = (self.s.points[a as usize], self.s.points[b as usize]);
        let m = mid(p, q);
        let mut out = [0.0; 3];
        for f in there {
            let (t, n) = (self.s.faces[*f].p, self.flat(*f));
            // So narrow that it has no direction of its own.
            if dot(n, n).sqrt() <= 2e-5 * self.most * self.longest(*f).0.sqrt() {
                continue;
            }
            let n = unit(n);
            let [u, v] = [a, b].map(|p| {
                let k = t.iter().position(|q| *q == p).expect("it is at that edge");
                let way = unit(large(self.s.corners[*f][k]));
                let way = if dot(way, n) < 0.0 { by(way, -1.0) } else { way };
                // Half a degree is flat.
                if dot(way, n) > 0.99996 { n } else { way }
            });
            if dot(u, n).min(dot(v, n)) < 0.8 {
                continue;
            }
            let one = by(add(by(u, dot(sub(p, m), u)), by(v, dot(sub(q, m), v))), 0.25);
            // What the one beyond the edge said already counts once.
            let l = dot(out, out);
            out = add(out, if l > 0.0 { sub(one, by(out, dot(one, out) / l)) } else { one });
        }
        out
    }

    /// Puts a point in the middle between two, and cuts every triangle there in two.
    pub(super) fn split(&mut self, a: u32, b: u32) -> u32 {
        let m = self.s.points.len() as u32;
        let at = mid(self.s.points[a as usize], self.s.points[b as usize]);
        let there: Vec<usize> = self.at_edge(a, b).collect();
        let out = if self.round { self.bulge(a, b, &there) } else { [0.0; 3] };
        self.s.points.push(add(at, out));
        self.born.push(at);
        self.first.push(NONE);
        self.points_seen.push(0);
        if out != [0.0; 3] {
            self.moved.push(m);
        }
        for f in there {
            let p = self.s.faces[f].p;
            let i = p.iter().position(|q| *q == a).expect("it is at that edge");
            let j = p.iter().position(|q| *q == b).expect("it is at that edge");
            let g = self.s.faces.len();
            // The new one gets the half at the end.
            let mut new = self.s.faces[f];
            new.p[i] = m;
            self.s.faces.push(new);
            self.s.faces[f].p[j] = m;
            fn halve<T: Copy>(v: &mut Vec<[T; 3]>, f: usize, (i, j): (usize, usize), middle: impl Fn(T, T) -> T) {
                if let Some(old) = v.get(f).copied() {
                    let (c, mut new) = (middle(old[i], old[j]), old);
                    new[i] = c;
                    v.push(new);
                    v[f][j] = c;
                }
            }
            // Not made as long as the others: between them it is just what was there before.
            halve(&mut self.s.corners, f, (i, j), |a, b| {
                let sum: Small = std::array::from_fn(|k| ((a[k] as i32 + b[k] as i32) / 2) as i16);
                if dot(large(sum), large(sum)) > 0.01 { sum } else { a }
            });
            halve(&mut self.s.uv, f, (i, j), |a, b| [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]);
            halve(&mut self.s.tints, f, (i, j), |a, b| if a == b { a } else { std::array::from_fn(|k| if k == 3 { 255 } else { dark((bright(a[k]) + bright(b[k])) / 2.0) }) });
            let bit = self.bit(f);
            let mut other = *bit;
            let w = std::array::from_fn(|k| (bit.w[i][k] + bit.w[j][k]) / 2.0);
            bit.w[j] = w;
            other.w[i] = w;
            self.came.push(self.bits.len() as u32);
            self.bits.push(other);
            self.faces_seen.push(0);
            self.next.extend([NONE; 3]);
            let (f, g, k) = (f as u32 * 3, g as u32 * 3, 3 - i - j);
            self.unlink(b, f + j as u32);
            self.link(m, f + j as u32);
            self.link(m, g + i as u32);
            self.link(b, g + j as u32);
            self.link(p[k], g + k as u32);
        }
        m
    }

    /// Cuts a triangle in two at its longest side. If that isn't the longest of the one beyond it, that
    /// one first: so none of them ever gets narrow.
    fn bisect(&mut self, f: usize, made: &mut Vec<[u32; 3]>) {
        for _ in 0..200 {
            let mut g = f;
            let (_, a, b) = loop {
                let side = self.longest(g);
                match self.at_edge(side.1, side.2).find(|h| *h != g && self.longest(*h) != side) {
                    Some(h) => g = h,
                    None => break side,
                }
            };
            made.push([self.split(a, b), a, b]);
            if g == f || self.is_dead(f) {
                return;
            }
        }
    }

    /// Cuts what is in the ball, beginning with those, until none of it has a side longer than `side`.
    /// Gives the new points, each with the two it was made between.
    pub(super) fn refine(&mut self, faces: &[u32], (c, r): (P3, f32), side: f32) -> Vec<[u32; 3]> {
        let mut made = vec![];
        let mut open: Vec<u32> = faces.to_vec();
        let most = side * side;
        while let Some(f) = open.pop() {
            let f = f as usize;
            if self.s.faces.len() >= self.limit {
                break;
            }
            if self.is_dead(f) || self.longest(f).0 <= most || beside(self.corners(f), c) >= r * r {
                continue;
            }
            let (old, n) = (made.len(), self.s.faces.len());
            self.bisect(f, &mut made);
            if made.len() == old {
                continue;
            }
            // What was made, and both halves of what was there.
            open.push(f as u32);
            open.extend(n as u32..self.s.faces.len() as u32);
        }
        made
    }

    /// What hangs together with a triangle within the ball.
    pub(super) fn reach(&mut self, from: usize, (c, r): (P3, f32)) -> Vec<u32> {
        if self.is_dead(from) {
            return vec![];
        }
        self.round();
        self.see_face(from);
        let mut found = vec![from as u32];
        let mut i = 0;
        while i < found.len() {
            for p in self.s.faces[found[i] as usize].p {
                if !self.see_point(p) {
                    continue;
                }
                let mut at = self.first[p as usize];
                while at != NONE {
                    let f = at as usize / 3;
                    if self.see_face(f) && beside(self.corners(f), c) < r * r {
                        found.push(f as u32);
                    }
                    at = self.next[at as usize];
                }
            }
            i += 1;
        }
        found
    }

    /// Their points, each once.
    pub(super) fn points_of(&mut self, faces: &[u32]) -> Vec<u32> {
        self.round();
        let mut v = vec![];
        for f in faces {
            for p in self.s.faces[*f as usize].p {
                if self.see_point(p) {
                    v.push(p);
                }
            }
        }
        v
    }

    /// Puts the point `gone` where `kept` is, so that only that one is left. What was between them is
    /// merged away.
    pub(super) fn merge(&mut self, gone: u32, kept: u32) {
        let there: Vec<(usize, usize)> = self.around(gone).collect();
        let at = |s: &Solid, f: usize| s.faces[f].p.iter().position(|p| *p == kept);
        // What is at the one that stays is known from what is between them.
        let known: Vec<(usize, usize, usize)> = there.iter().filter_map(|(f, k)| Some((*f, *k, at(&self.s, *f)?))).collect();
        fn same<T: Copy>(v: &mut [[T; 3]], f: usize, k: usize, known: &[(usize, usize, usize)], apart: impl Fn(T, T) -> f32) {
            if let Some(old) = v.get(f).map(|o| o[k]) {
                let best = known.iter().min_by(|a, b| apart(v[a.0][a.1], old).total_cmp(&apart(v[b.0][b.1], old)));
                if let Some((g, _, j)) = best {
                    v[f][k] = v[*g][*j];
                }
            }
        }
        for (f, k) in &there {
            let (f, k) = (*f, *k);
            let p = self.s.faces[f].p;
            if p.contains(&kept) {
                (0..3).filter(|i| *i != k).for_each(|i| self.unlink(p[i], (f * 3 + i) as u32));
                self.gone += 1;
                continue;
            }
            same(&mut self.s.uv, f, k, &known, |a, b| (a[0] - b[0]).hypot(a[1] - b[1]));
            same(&mut self.s.tints, f, k, &known, |a, b| (0..3).map(|i| (a[i] as f32 - b[i] as f32).abs()).sum());
            self.s.faces[f].p[k] = kept;
            self.link(kept, (f * 3 + k) as u32);
            self.bit(f).loose = true;
        }
        known.iter().for_each(|(f, ..)| self.s.faces[*f].p = [kept; 3]);
        self.first[gone as usize] = NONE;
        self.moved.push(kept);
    }

    /// Which way the surface faces now where something was moved. Gives the triangles that look another
    /// way for it.
    pub(super) fn shade(&mut self) -> Vec<u32> {
        let moved = std::mem::take(&mut self.moved);
        self.round();
        let mut faces = vec![];
        for p in moved {
            if self.see_point(p) {
                let there: Vec<usize> = self.around(p).map(|(f, _)| f).collect();
                there.into_iter().for_each(|f| if self.see_face(f) { faces.push(f as u32) });
            }
        }
        let points = self.points_of(&faces);
        let least = ROUND.to_radians().cos();
        let me = &*self;
        let new: Vec<(u32, u32, Small)> = points.par_iter().with_min_len(64).flat_map_iter(|p| {
            let there: Vec<(usize, usize, P3, P3)> = me.around(*p).map(|(f, k)| {
                let n = me.flat(f);
                // So narrow that it has no direction of its own.
                let narrow = dot(n, n).sqrt() <= 2e-5 * me.most * me.longest(f).0.sqrt();
                (f, k, n, if narrow { [0.0; 3] } else { unit(n) })
            }).collect();
            let step = there.len() / 64 + 1;
            let new: Vec<(u32, u32, Small)> = there.iter().map(|(f, k, _, own)| {
                let mut sum = [0.0; 3];
                for (g, _, n, dir) in there.iter().step_by(step).chain(there.iter().filter(|o| step > 1 && o.0 == *f)) {
                    let d = dot(*own, *dir);
                    // Turned inside out is still the same surface. One without a direction goes with all.
                    if d.abs() >= least || *own == [0.0; 3] || g == f {
                        let s = if d < 0.0 { -1.0 } else { 1.0 };
                        (0..3).for_each(|i| sum[i] += s * n[i]);
                    }
                }
                let n = unit(sum);
                (*f as u32, *k as u32, small(if n == [0.0; 3] { *own } else { n }))
            }).collect();
            new
        }).collect();
        for (f, k, n) in &new {
            self.s.corners[*f as usize][*k as usize] = *n;
        }
        let mut all: Vec<u32> = new.into_iter().map(|n| n.0).collect();
        all.par_sort_unstable();
        all.dedup();
        all
    }

    /// A model again, and of what each of its triangles is a piece. `None`: every one is the one that had
    /// its number before.
    pub(super) fn done(mut self) -> (Solid, Option<Vec<Bit>>) {
        let n = self.s.faces.len();
        let old = self.came_first();
        if n == old && !self.span.clone().any(|f| self.is_dead(f)) {
            self.weed();
            return (self.s, None);
        }
        // Each next to the one it was a piece of: so they stay in their parts.
        let mut from = vec![0u32; old + 1];
        let alive = |f: &usize| !self.is_dead(*f) || !self.span.contains(f) && *f < old;
        (0..n).filter(alive).for_each(|f| from[self.old(f) + 1] += 1);
        (1..from.len()).for_each(|i| from[i] += from[i - 1]);
        let mut next = from.clone();
        let mut order = vec![0u32; from[old] as usize];
        for f in (0..n).filter(alive) {
            let at = &mut next[self.old(f)];
            order[*at as usize] = f as u32;
            *at += 1;
        }
        fn sorted<T: Copy + Send + Sync>(v: &mut Vec<T>, order: &[u32]) {
            if !v.is_empty() {
                *v = order.par_iter().map(|i| v[*i as usize]).collect();
            }
        }
        let bits = order.par_iter().map(|f| self.piece(*f as usize).copied().unwrap_or(Bit { of: *f, w: WHOLE, loose: false })).collect();
        sorted(&mut self.s.faces, &order);
        sorted(&mut self.s.corners, &order);
        sorted(&mut self.s.uv, &order);
        sorted(&mut self.s.tints, &order);
        for g in &mut self.s.groups {
            g.faces = from[g.faces.start as usize]..from[g.faces.end as usize];
        }
        self.weed();
        (self.s, Some(bits))
    }

    /// Takes out the points nobody has.
    fn weed(&mut self) {
        let Solid { points, faces, .. } = &mut self.s;
        let mut to = vec![NONE; points.len()];
        faces.iter().flat_map(|f| f.p).for_each(|p| to[p as usize] = 0);
        if to.iter().all(|t| *t == 0) {
            return;
        }
        let mut n = 0;
        for i in 0..points.len() {
            if to[i] == 0 {
                (to[i], points[n as usize]) = (n, points[i]);
                n += 1;
            }
        }
        points.truncate(n as usize);
        faces.par_iter_mut().for_each(|f| f.p = f.p.map(|p| to[p as usize]));
    }
}

fn dead(f: &Face) -> bool {
    f.p[0] == f.p[1] || f.p[1] == f.p[2] || f.p[2] == f.p[0]
}

/// How far a triangle is from a point, times itself.
pub(super) fn beside(t: [P3; 3], p: P3) -> f32 {
    far(onto(t, p).0, p)
}

/// The point of a triangle that is nearest to another, and how much each corner counts there. Reckoned
/// finer than points are kept: on a long narrow one it would be off by more than anybody asked for.
pub(super) fn onto([a, b, c]: [P3; 3], p: P3) -> (P3, [f32; 3]) {
    type V = [f64; 3];
    let less = |a: P3, b: P3| -> V { std::array::from_fn(|i| a[i] as f64 - b[i] as f64) };
    let dot = |a: V, b: V| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let (ab, ac, ap) = (less(b, a), less(c, a), less(p, a));
    let mix = |v: f64, w: f64| (std::array::from_fn(|i| (a[i] as f64 + ab[i] * v + ac[i] * w) as f32), [(1.0 - v - w) as f32, v as f32, w as f32]);
    let (d1, d2) = (dot(ab, ap), dot(ac, ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, [1.0, 0.0, 0.0]);
    }
    let bp = less(p, b);
    let (d3, d4) = (dot(ab, bp), dot(ac, bp));
    if d3 >= 0.0 && d4 <= d3 {
        return (b, [0.0, 1.0, 0.0]);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return mix(d1 / (d1 - d3).max(f64::MIN_POSITIVE), 0.0);
    }
    let cp = less(p, c);
    let (d5, d6) = (dot(ab, cp), dot(ac, cp));
    if d6 >= 0.0 && d5 <= d6 {
        return (c, [0.0, 0.0, 1.0]);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return mix(0.0, d2 / (d2 - d6).max(f64::MIN_POSITIVE));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 {
        let w = (d4 - d3) / (d4 - d3 + (d5 - d6)).max(f64::MIN_POSITIVE);
        return mix(1.0 - w, w);
    }
    let sum = va + vb + vc;
    if sum <= 0.0 || !sum.is_finite() {
        return (a, [1.0, 0.0, 0.0]);
    }
    mix(vb / sum, vc / sum)
}

impl Default for Bit {
    fn default() -> Bit {
        Bit { of: 0, w: WHOLE, loose: false }
    }
}

impl Clay {
    /// Some of it as a model of its own, every triangle with its own points.
    pub(super) fn some(&self, faces: &[u32]) -> Solid {
        fn those<T: Copy + Send + Sync>(v: &[T], of: &[u32]) -> Vec<T> {
            if v.is_empty() { vec![] } else { of.par_iter().map(|i| v[*i as usize]).collect() }
        }
        let s = &self.s;
        Solid {
            points: faces.par_iter().flat_map_iter(|f| self.corners(*f as usize)).collect(),
            faces: faces.par_iter().enumerate().map(|(i, f)| Face { p: [0, 1, 2].map(|k| i as u32 * 3 + k), look: s.faces[*f as usize].look }).collect(),
            uv: those(&s.uv, faces),
            tints: those(&s.tints, faces),
            corners: those(&s.corners, faces),
            looks: s.looks.clone(),
            groups: vec![],
            up: s.up,
            unit: s.unit,
            missing: vec![],
            beside: OnceLock::new(),
        }
    }
}
