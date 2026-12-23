//! The same surface with fewer triangles. One point after the other is taken out where that changes
//! least, as long as every point there ever was stays as near to the surface as was asked for, and the
//! surface as near to what it was: else holes would get covered over. The points that stay are where they
//! were.

use super::{
    super::{solid::{cross, dot, sub, unit}, P3},
    clay::{beside, far, Clay},
};
use crate::effect::Stop;
use rayon::prelude::*;
use std::{cmp::Ordering, collections::BinaryHeap};

/// How far a point is from many planes at once, each counting as much as its triangle is large.
#[derive(Clone, Copy, Default)]
struct Planes([f64; 11]);

impl Planes {
    fn of(n: P3, at: P3, k: f64) -> Planes {
        let n = n.map(|v| v as f64);
        let d = -(0..3).map(|i| n[i] * at[i] as f64).sum::<f64>();
        Planes([n[0] * n[0], n[1] * n[1], n[2] * n[2], n[0] * n[1], n[0] * n[2], n[1] * n[2], n[0] * d, n[1] * d, n[2] * d, d * d, 1.0].map(|v| v * k))
    }

    fn and(self, o: Planes) -> Planes {
        Planes(std::array::from_fn(|i| self.0[i] + o.0[i]))
    }

    fn at(&self, p: P3) -> f64 {
        let q = &self.0;
        let [x, y, z] = p.map(|v| v as f64);
        let v = q[0] * x * x + q[1] * y * y + q[2] * z * z + 2.0 * (q[3] * x * y + q[4] * x * z + q[5] * y * z + q[6] * x + q[7] * y + q[8] * z) + q[9];
        (v / q[10].max(f64::MIN_POSITIVE)).max(0.0)
    }
}

/// Something that could be done, and what it costs. The cheapest is the greatest.
struct Step {
    cost: f64,
    gone: u32,
    kept: u32,
    /// How both were when that was reckoned.
    as_of: (u32, u32),
}

impl PartialEq for Step {
    fn eq(&self, o: &Step) -> bool {
        self.cmp(o).is_eq()
    }
}
impl Eq for Step {}
impl PartialOrd for Step {
    fn partial_cmp(&self, o: &Step) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Step {
    fn cmp(&self, o: &Step) -> Ordering {
        o.cost.total_cmp(&self.cost).then((o.gone, o.kept).cmp(&(self.gone, self.kept)))
    }
}

/// A point that isn't there any more, and whether it was on a rim.
type Was = (P3, bool);

pub(super) struct Fewer {
    planes: Vec<Planes>,
    known: Vec<bool>,
    /// Which triangles have had their long sides looked at.
    sides: Vec<bool>,
    changed: Vec<u32>,
    /// What can go at the moment.
    may: Vec<bool>,
    /// For every triangle the points that lie nearest to it of those that are gone, and of the long sides
    /// there were: else a wall could go that has corners only where something else is near.
    held: Vec<Vec<Was>>,
    /// For every triangle no less than the farthest it is from what was there at first.
    off: Vec<f32>,
    /// As far as the surface may come away from where it was.
    within: f32,
}

/// Narrower than this nothing is made that wasn't before: how high one is for how long it is.
const NARROW: f32 = 0.03;

fn shape(t: [P3; 3]) -> (P3, f32) {
    let n = cross(sub(t[1], t[0]), sub(t[2], t[0]));
    let long = far(t[0], t[1]).max(far(t[1], t[2])).max(far(t[2], t[0]));
    (unit(n), if long > 0.0 { dot(n, n).sqrt() / long } else { 0.0 })
}

/// Where on a new triangle it is asked how far that is from what was there: how much the corner that moved
/// counts, and both others. Between those two nothing is new, but how far it is already has to be known.
const ASKED: [[f32; 3]; 12] = [
    [0.0, 0.5, 0.5], [0.0, 0.25, 0.75], [0.0, 0.75, 0.25],
    [0.5, 0.5, 0.0], [0.5, 0.0, 0.5], [0.34, 0.33, 0.33], [0.25, 0.75, 0.0], [0.25, 0.0, 0.75],
    [0.75, 0.25, 0.0], [0.75, 0.0, 0.25], [0.16, 0.42, 0.42], [0.6, 0.2, 0.2],
];

/// From a point to the line between two others, times itself.
fn aside(p: P3, a: P3, b: P3) -> f32 {
    let (d, e) = (sub(b, a), sub(p, a));
    let t = (dot(d, e) / dot(d, d).max(f32::MIN_POSITIVE)).clamp(0.0, 1.0);
    far(p, std::array::from_fn(|i| a[i] + d[i] * t))
}

/// What was there, for asking whether something new is still near it.
struct Before<'a> {
    of: &'a [(usize, [P3; 3], f32)],
    within: f32,
}

impl Before<'_> {
    /// Which of them a point is near enough to.
    fn near(&self, p: P3) -> u128 {
        self.of.iter().enumerate().filter(|(_, (_, t, off))| {
            let room = self.within - off;
            room >= 0.0 && beside(*t, p) <= room * room
        }).fold(0, |m, (i, _)| m | 1 << i)
    }

    /// Whether all of a line is. What has both ends near the same triangle is near it all along.
    fn has(&self, a: (P3, u128), b: (P3, u128)) -> bool {
        if a.1 & b.1 != 0 {
            return true;
        }
        if a.1 == 0 || b.1 == 0 {
            return false;
        }
        let m: P3 = std::array::from_fn(|i| (a.0[i] + b.0[i]) * 0.5);
        if far(a.0, b.0) <= self.within * self.within * 0.25 {
            return true;
        }
        let m = (m, self.near(m));
        self.has(a, m) && self.has(m, b)
    }
}

impl Fewer {
    pub fn new(clay: &Clay, within: f32) -> Fewer {
        let (n, m) = (clay.s.points.len(), clay.s.faces.len());
        Fewer { planes: vec![Planes::default(); n], known: vec![false; n], sides: vec![false; m], may: vec![false; n], changed: vec![0; n], held: vec![vec![]; m], off: vec![0.0; m], within }
    }

    /// Where the surface ends, or one color does and another begins: the points beyond that side.
    fn rims(clay: &Clay, p: u32) -> Vec<u32> {
        let mut sides: Vec<(u32, usize, u32, bool)> = vec![];
        for (f, k) in clay.around(p) {
            let face = &clay.s.faces[f];
            for j in [(k + 1) % 3, (k + 2) % 3] {
                let q = face.p[j];
                match sides.iter_mut().find(|s| s.0 == q) {
                    None => sides.push((q, f, 1, false)),
                    Some(s) => {
                        let g = s.1;
                        let tint = |f: usize, p: u32| clay.s.tints.get(f).map(|t| t[clay.s.faces[f].p.iter().position(|q| *q == p).unwrap_or(0)]);
                        let other = clay.s.faces[g].look != face.look || tint(f, p) != tint(g, p) || tint(f, q) != tint(g, q);
                        (s.2, s.3) = (s.2 + 1, s.3 || other);
                    }
                }
            }
        }
        sides.into_iter().filter(|s| s.2 != 2 || s.3).map(|s| s.0).collect()
    }

    fn is_rim(clay: &Clay, a: u32, b: u32) -> bool {
        let mut there = clay.at_edge(a, b);
        let (Some(f), Some(g), None) = (there.next(), there.next(), there.next()) else { return true };
        let tint = |f: usize, p: u32| clay.s.tints.get(f).map(|t| t[clay.s.faces[f].p.iter().position(|q| *q == p).unwrap_or(0)]);
        clay.s.faces[f].look != clay.s.faces[g].look || tint(f, a) != tint(g, a) || tint(f, b) != tint(g, b)
    }

    fn know(&mut self, clay: &Clay, p: u32) {
        if std::mem::replace(&mut self.known[p as usize], true) {
            return;
        }
        self.planes[p as usize] = Fewer::planes(clay, p);
    }

    /// Some points along every long side of the triangles there.
    fn mark(&mut self, clay: &Clay, p: u32) {
        for (f, _) in clay.around(p) {
            if std::mem::replace(&mut self.sides[f], true) {
                continue;
            }
            let t = clay.s.faces[f].p;
            for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                let (p, q) = (clay.s.points[a as usize], clay.s.points[b as usize]);
                let pieces = (far(p, q).sqrt() / (self.within * 4.0)).min(8.0).ceil() as usize;
                let rim = pieces > 1 && Fewer::is_rim(clay, a, b);
                // Each of both triangles at it says so, once is enough.
                if a < b || rim {
                    self.held[f].extend((1..pieces).map(|i| (std::array::from_fn(|k| p[k] + (q[k] - p[k]) * i as f32 / pieces as f32), rim)));
                }
            }
        }
    }

    fn planes(clay: &Clay, p: u32) -> Planes {
        let mut sum = clay.around(p).fold(Planes::default(), |s, (f, _)| {
            let n = clay.flat(f);
            let l = dot(n, n).sqrt();
            if l > 0.0 { s.and(Planes::of(unit(n), clay.s.points[p as usize], l as f64)) } else { s }
        });
        let here = clay.s.points[p as usize];
        for q in Fewer::rims(clay, p) {
            // Standing on the surface along its rim.
            let e = sub(clay.s.points[q as usize], here);
            for f in clay.at_edge(p, q) {
                let n = unit(cross(e, clay.flat(f)));
                let mut k = Planes::of(n, here, 4.0 * dot(e, e) as f64);
                k.0[10] = 0.0;
                sum = sum.and(k);
            }
        }
        sum
    }

    fn step(&self, clay: &Clay, gone: u32, kept: u32) -> Step {
        let (a, b) = (gone as usize, kept as usize);
        let (p, q) = (clay.s.points[a], clay.s.points[b]);
        // Where nothing changes at all the shortest goes first.
        let cost = self.planes[a].at(q) + 1e-6 * far(p, q) as f64;
        Step { cost, gone, kept, as_of: (self.changed[a], self.changed[b]) }
    }

    /// Takes out what can go of what `of` says may. Says how many triangles that was.
    pub fn run(&mut self, clay: &mut Clay, of: &[u32], stop: &Stop) -> usize {
        let before = clay.triangles();
        for p in of {
            self.know(clay, *p);
            self.mark(clay, *p);
            self.may[*p as usize] = true;
        }
        self.pass(clay, of, stop);
        of.iter().for_each(|p| self.may[*p as usize] = false);
        before - clay.triangles()
    }

    fn pass(&mut self, clay: &mut Clay, of: &[u32], stop: &Stop) {
        for _ in 0..6 {
            let n = clay.triangles();
            let me = &*self;
            let c = &*clay;
            let steps: Vec<Step> = of.par_iter().flat_map_iter(|p| {
                let mut beside: Vec<u32> = c.around(*p).flat_map(|(f, _)| c.s.faces[f].p).filter(|q| q != p).collect();
                beside.sort_unstable();
                beside.dedup();
                beside.into_iter().map(|q| me.step(c, *p, q)).collect::<Vec<_>>()
            }).collect();
            let mut open = BinaryHeap::from(steps);
            let mut i = 0usize;
            while let Some(s) = open.pop() {
                i += 1;
                if i % 1024 == 0 && stop.on() {
                    return;
                }
                if s.as_of != (self.changed[s.gone as usize], self.changed[s.kept as usize]) || !self.take(clay, s.gone, s.kept) {
                    continue;
                }
                self.changed[s.gone as usize] += 1;
                self.changed[s.kept as usize] += 1;
                let mut beside: Vec<u32> = clay.around(s.kept).flat_map(|(f, _)| clay.s.faces[f].p).filter(|q| *q != s.kept).collect();
                beside.sort_unstable();
                beside.dedup();
                for q in beside {
                    if self.may[s.kept as usize] {
                        open.push(self.step(clay, s.kept, q));
                    }
                    if self.may[q as usize] {
                        open.push(self.step(clay, q, s.kept));
                    }
                }
            }
            if n - clay.triangles() <= n / 100 {
                break;
            }
        }
    }

    /// Takes a point out by putting it where another is, if the surface stays what it was.
    fn take(&mut self, clay: &mut Clay, gone: u32, kept: u32) -> bool {
        let round: Vec<(usize, usize)> = clay.around(gone).collect();
        let (between, stay): (Vec<_>, Vec<_>) = round.iter().partition(|(f, _)| clay.s.faces[*f].p.contains(&kept));
        if between.is_empty() || between.len() > 2 || stay.is_empty() {
            return false;
        }
        let rims = Fewer::rims(clay, gone);
        // A rim only gets shorter along itself, and where three meet or one ends, that stays.
        if !rims.is_empty() && (rims.len() != 2 || !rims.contains(&kept)) {
            return false;
        }
        // Both have no neighbours in common but those across what is between them: else it would close on itself.
        let mut a: Vec<u32> = round.iter().flat_map(|(f, _)| clay.s.faces[*f].p).collect();
        a.sort_unstable();
        a.dedup();
        let mut b: Vec<u32> = clay.around(kept).flat_map(|(f, _)| clay.s.faces[f].p).filter(|p| *p != gone && *p != kept && a.binary_search(p).is_ok()).collect();
        b.sort_unstable();
        b.dedup();
        if b.len() != between.len() {
            return false;
        }
        let others = Fewer::rims(clay, kept);
        // Two rims never become one: what lies between them would be gone.
        if rims.iter().any(|r| others.contains(r)) {
            return false;
        }
        let points = |f: usize| clay.s.faces[f].p.map(|p| if p == gone { kept } else { p });
        let corners = |f: usize| points(f).map(|p| clay.s.points[p as usize]);
        let mut sure = true;
        for (f, _) in &stay {
            let ((n, was), (m, is)) = (shape(clay.corners(*f)), shape(corners(*f)));
            // One that had no direction can get any.
            let turned = was > 1e-4 && dot(n, m) < 0.35;
            if turned || is < 1e-5 || is < NARROW && is < was * 0.7 {
                return false;
            }
            sure &= was > 1e-4 && is > 1e-4;
        }
        // Every point that ever was around here is still as near to the surface as it has to be.
        let held = || round.iter().flat_map(|(f, _)| &self.held[*f]).copied().chain([(clay.s.points[gone as usize], !rims.is_empty())]);
        let near: Vec<usize> = stay.iter().map(|s| s.0).chain(clay.around(kept).map(|(f, _)| f).filter(|f| between.iter().all(|b| b.0 != *f))).collect();
        let most = self.within * self.within;
        // What was on a rim has to stay by one.
        let lines: Vec<(usize, u32, u32)> = if held().any(|h| h.1) {
            let rim = |a: u32, b: u32| match (a == kept, b == kept) {
                (true, _) => rims.contains(&b) || others.contains(&b),
                (_, true) => rims.contains(&a) || others.contains(&a),
                _ => Fewer::is_rim(clay, a, b),
            };
            near.iter().flat_map(|f| (0..3).map(|k| (points(*f)[k], points(*f)[(k + 1) % 3])).map(|(a, b)| (*f, a, b))).filter(|(_, a, b)| rim(*a, *b)).collect()
        } else {
            vec![]
        };
        let mut lie: Vec<(usize, Was)> = vec![];
        for h in held() {
            let at = |p: u32| clay.s.points[p as usize];
            let best = |a: &(usize, f32), b: &(usize, f32)| a.1.total_cmp(&b.1);
            let found = if h.1 { lines.iter().map(|(f, a, b)| (*f, aside(h.0, at(*a), at(*b)))).min_by(best) } else { near.iter().map(|f| (*f, beside(corners(*f), h.0))).min_by(best) };
            match found.filter(|f| f.1 <= most) {
                Some((f, _)) => lie.push((f, h)),
                None => return false,
            }
        }
        // And what is new is as near to what was there. Where all of it stays in the planes it was in
        // it covers what was covered before, unless one without a direction turned over.
        let here = clay.s.points[kept as usize];
        let plane = |f: usize| {
            let [a, b, c] = clay.corners(f);
            dot(unit(cross(sub(b, a), sub(c, a))), sub(here, a)).abs()
        };
        let lift = stay.iter().map(|(f, _)| plane(*f)).fold(0.0, f32::max);
        let mut off: Vec<(usize, f32)> = vec![];
        if sure && lift <= self.within * 0.01 {
            let most = round.iter().map(|(f, _)| self.off[*f]).fold(0.0, f32::max) + lift;
            if most > self.within {
                return false;
            }
            off.extend(stay.iter().map(|(f, _)| (*f, most)));
        } else {
            let from: Vec<(usize, [P3; 3], f32)> = round.iter().map(|r| r.0).chain(clay.around(kept).map(|r| r.0)).map(|g| (g, clay.corners(g), self.off[g])).collect();
            for (f, k) in &stay {
                let t = corners(*f);
                let t = [t[*k], t[(k + 1) % 3], t[(k + 2) % 3]];
                let own = from.iter().position(|g| g.0 == *f).unwrap_or(0);
                let mut most = 0.0f32;
                for w in ASKED {
                    let p: P3 = std::array::from_fn(|i| w[0] * t[0][i] + w[1] * t[1][i] + w[2] * t[2][i]);
                    let mut best = f32::MAX;
                    for (_, g, o) in std::iter::once(&from[own]).chain(&from) {
                        best = best.min(beside(*g, p).sqrt() + o);
                        // How near it is exactly only matters where it is the farthest.
                        if best <= most {
                            break;
                        }
                    }
                    most = most.max(best);
                    if most > self.within {
                        return false;
                    }
                }
                off.push((*f, most));
            }
            // Something narrow could lie between those places, and a new edge may go right across it.
            if from.len() <= 128 {
                let was = Before { of: &from, within: self.within };
                let here = (here, was.near(here));
                let mut ends: Vec<u32> = stay.iter().flat_map(|(f, _)| clay.s.faces[*f].p).filter(|p| *p != gone).collect();
                ends.sort_unstable();
                ends.dedup();
                if !ends.into_iter().map(|p| clay.s.points[p as usize]).all(|p| was.has(here, (p, was.near(p)))) {
                    return false;
                }
            }
        }
        off.into_iter().for_each(|(f, d)| self.off[f] = d);
        round.iter().for_each(|(f, _)| self.held[*f].clear());
        lie.into_iter().for_each(|(f, p)| self.held[f].push(p));
        // What is known of both, now at one point.
        self.know(clay, kept);
        self.planes[kept as usize] = self.planes[kept as usize].and(self.planes[gone as usize]);
        clay.merge(gone, kept);
        true
    }
}
