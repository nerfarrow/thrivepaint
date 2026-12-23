//! Painting that goes by the surface and not by what is seen of it: filling from one place as far as
//! the color goes or an edge comes, and changing the colors of all of it.

use super::{figure::Figure, front::Front, paint::{blank, Paint, Piece, PIECE}, see::{bright, dark}, solid::{cross, dot, sub, unit, Solid}, P3};
use crate::{brush::{ink_px, Ink}, blend::BlendMode, flood::Like, raster::Raster, Px};
use rayon::prelude::*;
use std::{collections::HashMap, sync::Arc};

pub(super) const NONE: u32 = u32::MAX;

/// Which triangles lie side by side.
pub(super) struct Beside {
    /// The one over the edge from each corner to the next.
    pub(super) over: Vec<[u32; 3]>,
    /// Points that lie in one place have one number, also where they are a hair apart.
    same: Vec<u32>,
}

impl Beside {
    pub(super) fn of(s: &Solid) -> Beside {
        let most = s.points.par_iter().map(|p| p.iter().fold(0.0, |m: f32, v| m.max(v.abs()))).reduce(|| 0.0, f32::max);
        let k = if most > 0.0 { 4e5 / most } else { 1.0 };
        let mut order: Vec<([i32; 3], u32)> = s.points.par_iter().enumerate().map(|(i, p)| (p.map(|v| (v * k).round() as i32), i as u32)).collect();
        order.par_sort_unstable();
        let mut same = vec![0; s.points.len()];
        let mut now = 0;
        for (i, (key, p)) in order.iter().enumerate() {
            if i == 0 || *key != order[i - 1].0 {
                now = *p;
            }
            same[*p as usize] = now;
        }
        let mut edges: Vec<((u32, u32), u32)> = s.faces.par_iter().enumerate().flat_map_iter(|(f, t)| {
            let p = t.p.map(|i| same[i as usize]);
            (0..3).map(move |e| {
                let (a, b) = (p[e], p[(e + 1) % 3]);
                ((a.min(b), a.max(b)), (f * 3 + e) as u32)
            })
        }).collect();
        edges.par_sort_unstable();
        let mut over = vec![[NONE; 3]; s.faces.len()];
        // More than two can meet at one edge: each goes on to the next, the last to the first.
        for run in edges.chunk_by(|a, b| a.0 == b.0).filter(|r| r.len() > 1) {
            for (i, e) in run.iter().enumerate() {
                over[e.1 as usize / 3][e.1 as usize % 3] = run[(i + 1) % run.len()].1 / 3;
            }
        }
        Beside { over, same }
    }
}

/// The places that are to be filled.
pub struct Spread {
    paint: Paint,
    pieces: Vec<Option<Box<[u64; PIECE / 64]>>>,
}

impl std::fmt::Debug for Spread {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{} pieces", self.pieces.iter().flatten().count())
    }
}

impl Spread {
    fn put(&mut self, i: usize) {
        self.pieces[i / PIECE].get_or_insert_with(|| Box::new([0; PIECE / 64]))[i % PIECE / 64] |= 1 << (i % 64);
    }
}

/// A model with its colors, place by place.
pub(super) struct Surface<'a> {
    pub solid: &'a Solid,
    pub paint: &'a Paint,
    colors: Vec<[f32; 3]>,
    /// Each look shows the colors that its file gives it, or else only its color.
    own: Vec<bool>,
}

impl Surface<'_> {
    /// The triangle shows the colors that its file gives it.
    pub fn owns(&self, f: usize) -> bool {
        self.own[self.solid.faces[f].look as usize]
    }

    fn own(&self, f: usize, w: [f32; 3]) -> [f32; 3] {
        let c = self.colors[self.solid.faces[f].look as usize];
        if !self.owns(f) {
            return c;
        }
        let here = 2.0 * self.paint.grid.sheet(f).places() as f32;
        self.solid.own(f, w, c, |skin, uv| 0.5 * (skin.places(uv) / here).max(1.0).log2())
    }

    /// What it looks like at any point of a triangle.
    pub fn at(&self, f: usize, w: [f32; 3]) -> Px {
        let (own, c) = (self.own(f, w), self.paint.at(f, w).0);
        let one = |i: usize| dark((own[i] * (1.0 - c[3]) + c[i]).min(1.0));
        [one(0), one(1), one(2), 255]
    }

    /// The same, if the model says anything about what color it has there.
    pub fn given(&self, f: usize, w: [f32; 3]) -> Option<Px> {
        let bare = self.solid.looks[self.solid.faces[f].look as usize].color.is_none() && self.paint.at(f, w).0[3] < 0.5;
        (!bare).then(|| self.at(f, w))
    }

    /// What a place looks like with `c` painted there.
    pub fn with(&self, f: usize, w: [f32; 3], c: Px) -> Px {
        if c[3] == 255 {
            return c;
        }
        let (own, a) = (self.own(f, w), c[3] as f32 / 255.0);
        let one = |i: usize| dark((own[i] * (1.0 - a) + bright(c[i]) * a).min(1.0));
        [one(0), one(1), one(2), 255]
    }

    /// Its color, if it is the same all over.
    pub fn even(&self, f: usize) -> Option<Px> {
        let (s, own) = (self.solid, self.owns(f));
        let skin = own && s.looks[s.faces[f].look as usize].skin.is_some() && !s.uv.is_empty();
        if skin || own && s.tints.get(f).is_some_and(|t| t[0] != t[1] || t[0] != t[2]) {
            return None;
        }
        let third = [1.0 / 3.0; 3];
        if !self.paint.on(f) {
            return Some(self.with(f, third, [0; 4]));
        }
        let mut all = self.paint.grid.sheet(f).range().enumerate().filter(|(n, _)| self.paint.middle(f, *n).is_some()).map(|(_, i)| self.paint.get(i));
        let first = all.next()?;
        all.all(|c| c == first).then(|| self.with(f, third, first))
    }
}

/// What is known about a triangle while a fill goes on.
#[derive(Clone, Copy, PartialEq)]
enum State {
    New,
    /// One color, and the right one.
    Like,
    Full,
    Other,
    Mixed,
}

impl Figure {
    pub(super) fn surface<'a>(&'a self, paint: &'a Paint) -> Surface<'a> {
        let (colors, own) = (0..self.solid.looks.len()).map(|i| {
            let (own, c) = self.wears(i);
            let c = self.solid.looks[i].color.filter(|_| own).unwrap_or(c);
            ([bright(c[0]), bright(c[1]), bright(c[2])], own)
        }).unzip();
        Surface { solid: &self.solid, paint, colors, own }
    }

    /// Its paint, or sheets to put some on.
    pub(super) fn sheets(&self) -> Paint {
        match &self.paint {
            Some(p) => Paint::clone(p),
            None => Paint::new(&self.solid, Paint::step(self.radius(), self.pose.size)),
        }
    }

    /// All that looks like `like` gives: what is joined to that place, not over edges where the surface
    /// turns by more than so many degrees, or everywhere on what is shown.
    fn spread(&self, from: (usize, [f32; 3]), like: impl Fn(Px) -> Like, everywhere: bool, edge: f64) -> Spread {
        let paint = self.sheets();
        let on = self.surface(&paint);
        let grid = paint.grid.clone();
        let (f, w) = from;
        let like = like(on.with(f, w, paint.get(grid.sheet(f).range().start + grid.sheet(f).place(w))));
        let shown = self.faces();
        if everywhere {
            let pieces = (0..grid.pieces()).into_par_iter().map(|i| {
                let mut to: Option<Box<[u64; PIECE / 64]>> = None;
                grid.each(i, |f, places, at| {
                    if !shown.contains(&f) {
                        return;
                    }
                    let start = grid.sheet(f).range().start;
                    let plain = if paint.on(f) { None } else { on.even(f).map(|c| like.is(c)) };
                    for (j, n) in places.enumerate() {
                        if plain.unwrap_or_else(|| paint.middle(f, n).is_some_and(|w| like.is(on.with(f, w, paint.get(start + n))))) {
                            to.get_or_insert_with(|| Box::new([0; PIECE / 64]))[(at + j) / 64] |= 1 << ((at + j) % 64);
                        }
                    }
                });
                to
            }).collect();
            return Spread { paint, pieces };
        }
        let beside = self.solid.beside.get_or_init(|| Beside::of(&self.solid));
        let turns = edge.to_radians().cos() as f32;
        let dir = |f: u32| -> P3 {
            let [a, b, c] = self.solid.faces[f as usize].p.map(|i| self.solid.points[i as usize]);
            unit(cross(sub(b, a), sub(c, a)))
        };
        // Whether it goes on from one triangle to the one over that edge.
        let open = |f: u32, g: u32, e: usize| {
            if edge >= 180.0 {
                return true;
            }
            let (n, m) = (dir(f), dir(g));
            if n == [0.0; 3] || m == [0.0; 3] {
                return true;
            }
            // Side by side they go along their edge in opposite ways, unless one is inside out.
            let ids = |f: u32| self.solid.faces[f as usize].p.map(|i| beside.same[i as usize]);
            let (p, q) = (ids(f), ids(g));
            let out = (0..3).any(|k| (q[k], q[(k + 1) % 3]) == (p[e], p[(e + 1) % 3]));
            dot(n, m) * if out { -1.0 } else { 1.0 } >= turns
        };
        let mut state = vec![State::New; self.solid.faces.len()];
        let mut seen: HashMap<u32, Vec<u64>> = HashMap::new();
        let mut to = Spread { pieces: vec![None; grid.pieces()], paint: paint.clone() };
        // Triangles that are filled as a whole, and single places of others.
        let (mut whole, mut single): (Vec<u32>, Vec<(u32, u32)>) = (vec![], vec![]);
        // Comes to a triangle at a point of it, or along an edge of it.
        let mut enter = |f: u32, at: &mut dyn Iterator<Item = [f32; 3]>, to: &mut Spread, whole: &mut Vec<u32>, single: &mut Vec<(u32, u32)>| {
            let s = &mut state[f as usize];
            if *s == State::New {
                *s = match on.even(f as usize) {
                    Some(c) if like.is(c) => State::Like,
                    Some(_) => State::Other,
                    None => State::Mixed,
                };
            }
            match *s {
                State::Like => {
                    *s = State::Full;
                    whole.push(f);
                }
                State::Mixed => {
                    let sheet = grid.sheet(f as usize);
                    let seen = seen.entry(f).or_insert_with(|| vec![0; sheet.places().div_ceil(64)]);
                    for w in at {
                        let n = sheet.place(w);
                        if seen[n / 64] >> (n % 64) & 1 == 0 {
                            seen[n / 64] |= 1 << (n % 64);
                            let i = sheet.range().start + n;
                            if paint.middle(f as usize, n).is_some_and(|w| like.is(on.with(f as usize, w, paint.get(i)))) {
                                to.put(i);
                                single.push((f, n as u32));
                            }
                        }
                    }
                }
                _ => {}
            }
        };
        // A point on the edge `e` of `f`, as it is on the triangle beside it.
        let across = |f: u32, g: u32, e: usize, k: f32| {
            let (a, b) = (beside.same[self.solid.faces[f as usize].p[e] as usize], beside.same[self.solid.faces[f as usize].p[(e + 1) % 3] as usize]);
            let q = self.solid.faces[g as usize].p.map(|i| beside.same[i as usize]);
            q.map(|q| if q == a { 1.0 - k } else if q == b { k } else { 0.0 })
        };
        enter(f as u32, &mut [w].into_iter(), &mut to, &mut whole, &mut single);
        loop {
            if let Some((f, n)) = single.pop() {
                let sheet = grid.sheet(f as usize);
                for (w, inside) in sheet.beside(n as usize) {
                    if inside {
                        enter(f, &mut [w].into_iter(), &mut to, &mut whole, &mut single);
                        continue;
                    }
                    // Over the edge across from the corner it is furthest away from.
                    let i = (0..3).min_by(|a, b| w[*a].total_cmp(&w[*b])).expect("three");
                    if sheet.holds(w) {
                        enter(f, &mut [w].into_iter(), &mut to, &mut whole, &mut single);
                    }
                    let e = (i + 1) % 3;
                    let g = beside.over[f as usize][e];
                    if g != NONE && g != f && shown.contains(&(g as usize)) && open(f, g, e) {
                        let (a, b) = (w[e].max(0.0), w[(e + 1) % 3].max(0.0));
                        let k = if a + b > 0.0 { b / (a + b) } else { 0.5 };
                        enter(g, &mut [across(f, g, e, k)].into_iter(), &mut to, &mut whole, &mut single);
                    }
                }
            } else if let Some(f) = whole.pop() {
                let range = grid.sheet(f as usize).range();
                range.for_each(|i| to.put(i));
                for e in 0..3 {
                    let g = beside.over[f as usize][e];
                    if g != NONE && g != f && shown.contains(&(g as usize)) && open(f, g, e) {
                        let n = 2 * grid.sheet(g as usize).around();
                        enter(g, &mut (0..=n).map(|i| across(f, g, e, i as f32 / n as f32)), &mut to, &mut whole, &mut single);
                    }
                }
            } else {
                break;
            }
        }
        to
    }

    /// With `ink` on those places.
    fn inked(&self, to: &Spread, ink: Ink) -> Paint {
        let mut paint = to.paint.clone();
        let on = self.surface(&to.paint);
        let grid = paint.grid.clone();
        // One color that hides what was there.
        let one = match ink {
            Ink::Paint(c, BlendMode::Normal) if c[3] == 255 => Some(c),
            Ink::Overwrite(c) => Some(if c[3] == 0 { [0; 4] } else { c }),
            _ => None,
        };
        let full = one.filter(|c| c[3] > 0).map(|c| Arc::new([c; PIECE]));
        paint.pieces.par_iter_mut().enumerate().for_each(|(i, slot)| {
            let Some(bits) = &to.pieces[i] else { return };
            if one.is_some() && bits.iter().all(|b| *b == u64::MAX) {
                *slot = full.clone();
                return;
            }
            let mut p = slot.take().unwrap_or_else(blank);
            let new: &mut Piece = Arc::make_mut(&mut p);
            let has = |j: usize| bits[j / 64] >> (j % 64) & 1 == 1;
            match one {
                Some(c) => (0..PIECE).filter(|j| has(*j)).for_each(|j| new[j] = c),
                None => grid.each(i, |f, places, at| {
                    for (j, n) in places.enumerate().filter(|(j, _)| has(at + j)) {
                        if let Some(w) = to.paint.middle(f, n) {
                            new[at + j] = ink_px(ink, on.with(f, w, new[at + j]), 1.0);
                        }
                    }
                }),
            }
            *slot = new.iter().any(|c| c[3] > 0).then_some(p);
        });
        paint
    }

    /// Every color of what is shown of it through `f`, which gets them as a picture.
    fn recolored(&self, f: impl Fn(Raster) -> Raster) -> Paint {
        enum Has {
            One(Px),
            Many(Box<Piece>),
        }
        let was = self.sheets();
        let (on, grid) = (self.surface(&was), was.grid.clone());
        let mut paint = was.clone();
        let shown = self.faces();
        // Where the sheets of that lie in the row.
        let all = grid.sheet(shown.start).range().start..grid.sheet(shown.end - 1).range().end;
        let one = |px: Vec<Px>| {
            let n = px.len() as u32;
            f(Raster::from_pixels(n.max(1), 1, &if n == 0 { vec![[0; 4]] } else { px })).to_pixels()
        };
        let solid = |c: Px| if c[3] == 0 { [0; 4] } else { c };
        let mut known: HashMap<Px, Arc<Piece>> = HashMap::new();
        // So many at once that they fit into memory beside everything else.
        for first in (all.start / PIECE..all.end.div_ceil(PIECE)).step_by(4096) {
            let has: Vec<Has> = (first..(first + 4096).min(all.end.div_ceil(PIECE))).into_par_iter().map(|i| {
                let mut new = Box::new([[0; 4]; PIECE]);
                let (mut some, mut one) = (None, true);
                grid.each(i, |f, places, at| {
                    if !shown.contains(&f) {
                        return;
                    }
                    let start = grid.sheet(f).range().start;
                    let even = if was.on(f) { None } else { on.even(f) };
                    for (j, n) in places.enumerate() {
                        if let Some(w) = was.middle(f, n) {
                            let c = even.unwrap_or_else(|| on.with(f, w, was.get(start + n)));
                            new[at + j] = c;
                            one &= *some.get_or_insert(c) == c;
                        }
                    }
                });
                if one { Has::One(some.unwrap_or([0; 4])) } else { Has::Many(new) }
            }).collect();
            let mut fresh: Vec<Px> = has.iter().filter_map(|h| if let Has::One(c) = h { Some(*c) } else { None }).filter(|c| !known.contains_key(c)).collect();
            fresh.sort_unstable();
            fresh.dedup();
            known.extend(fresh.iter().copied().zip(one(fresh.clone()).into_iter().map(|c| Arc::new([solid(c); PIECE]))));
            let many: Vec<&[Px]> = has.iter().filter_map(|h| if let Has::Many(p) = h { Some(&p[..]) } else { None }).collect();
            let many = if many.is_empty() { vec![] } else { f(Raster::from_pixels(PIECE as u32, many.len() as u32, &many.concat())).to_pixels() };
            let mut many = many.chunks(PIECE);
            for (i, h) in has.iter().enumerate() {
                let i = first + i;
                let mut p = match h {
                    Has::One(c) => known[c].clone(),
                    Has::Many(_) => {
                        let mut p = [[0; 4]; PIECE];
                        p.iter_mut().zip(many.next().expect("as many as went in")).for_each(|(o, c)| *o = solid(*c));
                        Arc::new(p)
                    }
                };
                // Beside it the rest of the model goes on.
                let rest = |j: &usize| !all.contains(&(i * PIECE + j));
                if rest(&0) || rest(&(PIECE - 1)) {
                    let p = Arc::make_mut(&mut p);
                    (0..PIECE).filter(rest).for_each(|j| p[j] = was.pieces[i].as_ref().map_or([0; 4], |w| w[j]));
                }
                paint.pieces[i] = p.iter().any(|c| c[3] > 0).then_some(p);
            }
        }
        paint
    }
}

impl Front {
    /// What a fill that begins at a place in the picture reaches. `None` if nothing of the model is there.
    pub fn spread(&self, (x, y): (i32, i32), like: impl Fn(Px) -> Like, everywhere: bool, edge: f64) -> Option<Spread> {
        Some(self.figure().spread(self.at(x, y)?, like, everywhere, edge))
    }

    pub fn inked(&self, to: &Spread, ink: Ink) -> Front {
        self.repainted(self.figure().inked(to, ink))
    }

    /// With one ink on all that is shown of it.
    pub fn all_inked(&self, ink: Ink) -> Front {
        let f = self.figure();
        let paint = f.sheets();
        let mut to = Spread { pieces: vec![None; paint.pieces.len()], paint };
        let shown = f.faces();
        if !shown.is_empty() {
            let of = |f: usize| to.paint.grid.sheet(f).range();
            (of(shown.start).start..of(shown.end - 1).end).for_each(|i| to.put(i));
        }
        self.inked(&to, ink)
    }

    /// Without any paint.
    pub fn plain(&self) -> Front {
        self.all_inked(Ink::Overwrite([0; 4]))
    }

    /// With every color of it through `f`, also where it isn't seen.
    pub fn recolored(&self, f: impl Fn(Raster) -> Raster) -> Front {
        self.repainted(self.figure().recolored(f))
    }
}
