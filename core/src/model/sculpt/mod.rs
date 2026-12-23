//! Working on the shape of a model with a brush, right where it is in the picture.

mod clay;
mod dab;
mod fewer;
#[cfg(test)]
mod hand;
mod near;
#[cfg(test)]
mod tests;

use super::{
    figure::{Detail, Figure},
    front::Front,
    paint::{blank, stored, Paint, Piece},
    solid::{dot, sub, unit, Solid},
    Look, P3, WHITE,
};
use crate::{
    effect::Stop,
    geom::{pt, Pt, Rect},
    raster::Raster,
    model::shape::form::millimeters,
    selection::Selection,
};
use clay::{add, by, Bit, Clay};
use dab::{Grip, Spot};
use fewer::Fewer;
use near::Near;
use rayon::prelude::*;
use std::{f64::consts::FRAC_PI_4, sync::Arc};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Kind {
    #[default]
    Pull,
    Push,
    Grab,
    Smooth,
    Simplify,
}

impl Kind {
    pub const ALL: [Kind; 5] = [Kind::Pull, Kind::Push, Kind::Grab, Kind::Smooth, Kind::Simplify];

    pub fn label(self) -> &'static str {
        match self {
            Kind::Pull => "Pull",
            Kind::Push => "Push",
            Kind::Grab => "Grab",
            Kind::Smooth => "Smooth",
            Kind::Simplify => "Simplify",
        }
    }

    /// What a stroke with it is called afterwards.
    pub fn step(self) -> &'static str {
        match self {
            Kind::Pull => "Pull 3D Model",
            Kind::Push => "Push 3D Model",
            Kind::Grab => "Grab 3D Model",
            Kind::Smooth => "Smooth 3D Model",
            Kind::Simplify => "Simplify 3D Model",
        }
    }

    /// With the other button.
    pub fn other(self) -> Kind {
        match self {
            Kind::Pull => Kind::Push,
            Kind::Push => Kind::Pull,
            k => k,
        }
    }
}

/// What is set for it in the toolbar.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Set {
    pub kind: Kind,
    /// Across, in pixels of the picture.
    pub width: f64,
    /// Up to 1.
    pub strength: f64,
    /// How far what is simplified may come away from what it was, in millimeters. `None` goes by how large
    /// the model is.
    pub within: Option<f64>,
}

impl Default for Set {
    fn default() -> Set {
        Set { kind: Kind::Pull, width: 100.0, strength: 0.5, within: None }
    }
}

/// What nobody sees on something of that size, as a round number of millimeters.
pub fn usual(f: &Figure) -> f64 {
    let (_, size) = f.shows();
    let long = size.iter().fold(0f32, |a, b| a.max(*b)) as f64 * millimeters(f.solid.unit);
    let v = long / 2000.0;
    if v <= 0.01 || !v.is_finite() {
        return 0.01;
    }
    let ten = 10f64.powf(v.log10().floor());
    [5.0, 2.0, 1.0].into_iter().map(|k| k * ten).find(|k| *k <= v * 1.001).unwrap_or(ten)
}

/// How far it is from one touch of the brush to the next, in how far it reaches from its middle, and how
/// far one moves the surface then.
const NEXT: f64 = 0.3;
const MUCH: f32 = 0.18;
/// A single click is as much as so many of them.
const CLICK: usize = 2;

/// A stroke with the brush, from when it goes down until it is lifted.
pub struct Sculptor {
    of: Arc<Figure>,
    /// Its colors without light, for when they stay where they are.
    front: Option<Arc<Front>>,
    clay: Clay,
    kind: Kind,
    /// In pixels, from its middle.
    r: f64,
    strength: f32,
    /// Where the points are in the picture.
    at: Vec<P3>,
    /// The picture of it as it is now.
    px: Raster,
    start: Pt,
    last: Pt,
    /// Where it went since that was last worked on.
    way: Vec<Pt>,
    far: bool,
    grip: Option<(Grip, P3)>,
    fewer: Option<Fewer>,
    within: Option<Arc<Selection>>,
    /// What of the picture isn't drawn yet as it is now.
    due: Rect,
}

impl std::fmt::Debug for Sculptor {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{:?} at {:?}", self.kind, self.last)
    }
}

impl Sculptor {
    /// Goes down at `p`. `front` is needed for simplifying. `None` if nothing of the model is there.
    pub fn new(f: Arc<Figure>, front: Option<Arc<Front>>, p: Pt, set: &Set, selection: Option<Arc<Selection>>) -> Option<Sculptor> {
        let mut clay = Clay::new(&f.solid, f.faces());
        clay.round = f.pose.looks.style.smooth;
        let b = f.px().bounds();
        let at = f.places(pt(0.0, 0.0), (b.w() as u32, b.h() as u32));
        let at = if at.len() == clay.s.points.len() { at } else { Self::place(&f, &clay.s.points) };
        let mut s = Sculptor { px: f.px().clone(), of: f.clone(), front, clay, kind: set.kind, r: (set.width / 2.0).max(0.5), strength: set.strength.clamp(0.0, 1.0) as f32, at, start: p, last: p, way: vec![], far: false, grip: None, fewer: None, within: selection, due: Rect::EMPTY };
        // It is drawn a hair wider than it is, and what looks like its edge is to be held there too.
        let some = s.about(&[p]);
        let beside = |r: f64| (0..8).map(move |i| p + pt((i as f64 * FRAC_PI_4).cos() * r, (i as f64 * FRAC_PI_4).sin() * r));
        let p = std::iter::once(p).chain(beside(0.75)).chain(beside(1.5)).find(|p| s.seen(*p, &some, usize::MAX).is_some())?;
        (s.start, s.last) = (p, p);
        if s.kind == Kind::Simplify {
            s.fewer = Some(Fewer::new(&s.clay, (set.within.unwrap_or_else(|| usual(&f)) / millimeters(f.solid.unit)) as f32));
        }
        s.touch(&[p]);
        Some(s)
    }

    fn place(f: &Figure, points: &[P3]) -> Vec<P3> {
        let place = f.placer();
        points.par_iter().map(|p| place(*p)).collect()
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// What the model looks like now.
    pub fn px(&self) -> &Raster {
        &self.px
    }

    /// Every triangle there is now.
    pub fn triangles(&self) -> usize {
        self.clay.triangles()
    }

    /// All triangles that may be seen at one of these places, or come there while the brush goes over them.
    fn about(&self, places: &[Pt]) -> Vec<u32> {
        let far = (self.r * 1.5 + 2.0) as f32;
        let box_ = places.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, p| [b[0].min(p.x as f32 - far), b[1].min(p.y as f32 - far), b[2].max(p.x as f32 + far), b[3].max(p.y as f32 + far)]);
        self.clay.all().filter(|f| {
            let t = self.clay.s.faces[*f].p.map(|p| self.at[p as usize]);
            let (lo, hi) = (|k: usize| t[0][k].min(t[1][k]).min(t[2][k]), |k: usize| t[0][k].max(t[1][k]).max(t[2][k]));
            lo(0) <= box_[2] && hi(0) >= box_[0] && lo(1) <= box_[3] && hi(1) >= box_[1] && !self.clay.is_dead(*f)
        }).map(|f| f as u32).collect()
    }

    /// What is seen there: one of these triangles or of those that are new since, and how much its corners
    /// count there.
    fn seen(&self, p: Pt, some: &[u32], new: usize) -> Option<(usize, [f32; 3])> {
        let perspective = self.of.pose.looks.perspective;
        let one = |f: usize| {
            let t = self.clay.s.faces[f].p.map(|p| self.at[p as usize]);
            let [a, b, c] = t.map(|p| p.map(|v| v as f64));
            let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
            if area.abs() < 1e-12 || self.clay.is_dead(f) {
                return None;
            }
            let part = |q: [f64; 3], r: [f64; 3]| ((r[0] - q[0]) * (p.y - q[1]) - (r[1] - q[1]) * (p.x - q[0])) / area;
            let w = [part(b, c), part(c, a), part(a, b)];
            let near = w[0] * a[2] + w[1] * b[2] + w[2] * c[2];
            w.iter().all(|w| *w >= -1e-9).then(|| (near, f, super::see::weights(t, perspective, p.x, p.y)))
        };
        let nearer = |a: (f64, usize, [f32; 3]), b: (f64, usize, [f32; 3])| if b.0 > a.0 { b } else { a };
        let old = some.par_iter().with_min_len(4096).filter_map(|f| one(*f as usize)).reduce_with(nearer);
        let new = (new.min(self.clay.s.faces.len())..self.clay.s.faces.len()).into_par_iter().with_min_len(4096).filter_map(one).reduce_with(nearer);
        old.into_iter().chain(new).reduce(nearer).map(|(_, f, w)| (f, w))
    }

    /// The brush goes over these places.
    fn touch(&mut self, places: &[Pt]) {
        let f = self.of.clone();
        let place = f.placer();
        let within = self.within.clone();
        let limit = limited(within.as_deref(), place);
        let (some, new) = (self.about(places), self.clay.s.faces.len());
        for p in places {
            // Where the last one left it.
            let Some((on, w)) = self.seen(*p, &some, new) else { continue };
            let t = self.clay.corners(on);
            let c: P3 = std::array::from_fn(|i| t[0][i] * w[0] + t[1][i] * w[1] + t[2][i] * w[2]);
            let grow = f.see(c.map(|v| v as f64)).1;
            let r = (self.r * f.radius() as f64 / (f.pose.size * grow)) as f32;
            let at = Spot { on, c, r, out: f.out(c) };
            match self.kind {
                Kind::Pull => self.clay.pull(&at, MUCH * r * self.strength, &limit),
                Kind::Push => self.clay.pull(&at, -MUCH * r * self.strength, &limit),
                Kind::Smooth => self.clay.smooth(&at, self.strength, &limit),
                Kind::Grab => self.grip = Some((Grip::new(&mut self.clay, &at, &limit), c)),
                Kind::Simplify => {
                    if let Some(few) = &mut self.fewer {
                        let faces = self.clay.reach(on, (c, r));
                        let mut points = self.clay.points_of(&faces);
                        points.retain(|p| {
                            let q = self.clay.s.points[*p as usize];
                            clay::far(q, c) < r * r && limit(q) > 0.5
                        });
                        few.run(&mut self.clay, &points, &Stop::default());
                    }
                }
            }
            self.show();
        }
    }

    /// On to `p`. That is worked on when somebody looks.
    pub fn to(&mut self, p: Pt) {
        self.far |= p.dist(self.start) > 1.0;
        self.way.push(p);
    }

    /// All that was done until now is in the picture. Says where that has changed.
    pub fn look(&mut self) -> Rect {
        self.follow();
        let r = std::mem::replace(&mut self.due, Rect::EMPTY).and(self.px.bounds());
        if !r.is_empty() {
            self.draw(r);
        }
        r
    }

    fn follow(&mut self) {
        let way = std::mem::take(&mut self.way);
        let Some(p) = way.last().copied() else { return };
        if let Some((mut grip, c)) = self.grip.take() {
            let f = self.of.clone();
            let like = c.map(|v| v as f64);
            let (a, b) = (f.under(self.start, like), f.under(p, like));
            let place = f.placer();
            let within = self.within.clone();
            let limit = limited(within.as_deref(), place);
            grip.follow(&mut self.clay, std::array::from_fn(|i| (b[i] - a[i]) as f32), &limit);
            (self.grip, self.last) = (Some((grip, c)), p);
            self.show();
            return;
        }
        let step = (self.r * NEXT).max(0.5);
        let mut places = vec![];
        for p in way {
            let (from, long) = (self.last, p.dist(self.last));
            let n = (long / step).floor() as usize;
            places.extend((1..=n).map(|i| from.lerp(p, i as f64 * step / long)));
            self.last = places.last().copied().unwrap_or(from);
        }
        if !places.is_empty() {
            self.touch(&places);
        }
    }

    /// Where the points are by now, and what has to be drawn again for that.
    fn show(&mut self) {
        let faces = self.clay.shade();
        let f = self.of.clone();
        let place = f.placer();
        // New ones were in the middle of a side at first.
        let born = &self.clay.born;
        let new = self.clay.s.points.len() - born.len();
        let old = self.at.len();
        self.at.extend((old..self.clay.s.points.len()).map(|i| place(born[i - new])));
        if faces.is_empty() {
            return;
        }
        let mut points: Vec<u32> = faces.iter().flat_map(|f| self.clay.s.faces[*f as usize].p).collect();
        points.par_sort_unstable();
        points.dedup();
        let now: Vec<P3> = points.par_iter().with_min_len(512).map(|p| place(self.clay.s.points[*p as usize])).collect();
        let was = points.iter().map(|p| self.at[*p as usize]).collect::<Vec<P3>>();
        let r = Rect::around(was.iter().chain(&now).map(|p| pt(p[0].clamp(-1e6, 1e6) as f64, p[1].clamp(-1e6, 1e6) as f64)));
        points.iter().zip(now).for_each(|(p, at)| self.at[*p as usize] = at);
        self.due = self.due.or(r.grow(self.around()));
    }

    /// As far as lines reach and cracks are closed beside a triangle.
    fn around(&self) -> i32 {
        self.of.pose.looks.style.outline.ceil() as i32 + 2
    }

    fn draw(&mut self, r: Rect) {
        let f = self.of.clone();
        let all = r.grow(self.around());
        let (x0, y0, x1, y1) = (all.x0 as f32, all.y0 as f32, all.x1 as f32, all.y1 as f32);
        let there: Vec<u32> = self.clay.all().filter(|f| {
            let t = self.clay.s.faces[*f].p.map(|p| self.at[p as usize]);
            let (lo, hi) = (|k: usize| t[0][k].min(t[1][k]).min(t[2][k]), |k: usize| t[0][k].max(t[1][k]).max(t[2][k]));
            lo(0) < x1 && hi(0) > x0 && lo(1) < y1 && hi(1) > y0 && !self.clay.is_dead(*f)
        }).map(|f| f as u32).collect();
        let small = self.clay.some(&there);
        let fine = if all.w() as i64 * all.h() as i64 <= 400_000 { 2 } else { 1 };
        // Fewer triangles change nothing about its colors: they are where they were in the picture.
        let bare = self.front.as_ref().filter(|_| self.kind == Kind::Simplify).map(|f| f.bare());
        let paint = f.paint.as_deref();
        let coat = |i: usize, w: [f32; 3], (x, y): (f64, f64)| {
            if let Some(bare) = bare {
                let c = bare.get(all.x0 + (x / fine as f64) as i32, all.y0 + (y / fine as f64) as i32);
                return (c[3] > 0).then(|| super::paint::lit(c));
            }
            let (paint, i) = (paint?, there[i] as usize);
            let (of, w) = self.clay.piece(i).map_or((i, w), |b| (b.of as usize, std::array::from_fn(|k| (0..3).map(|j| w[j] * b.w[j][k]).sum())));
            paint.on(of).then(|| paint.at(of, w))
        };
        let Some(new) = f.patch(&small, all, fine, (bare.is_some() || paint.is_some()).then_some(&coat)) else { return };
        let wide = all.w() as usize;
        self.px.edit_held(r, |x, y, row| row.copy_from_slice(&new[(y - all.y0) as usize * wide + (x - all.x0) as usize..][..row.len()]));
    }

    /// The brush is lifted: the model that has come of it, or nothing if it is as it was.
    pub fn end(mut self) -> Option<Figure> {
        self.follow();
        if !self.far && matches!(self.kind, Kind::Pull | Kind::Push | Kind::Smooth) {
            let p = self.start;
            (1..CLICK).for_each(|_| self.touch(&[p]));
        }
        self.look();
        if !self.far && self.kind == Kind::Grab || self.kind == Kind::Simplify && self.clay.triangles() == self.clay.came_first() {
            return None;
        }
        let f = self.of.clone();
        Some(finished(&f, self.clay, Some(self.px)))
    }
}

/// How much of a place is selected, for places in the model. The mask is made here at the latest: making it
/// takes all threads, and they may not all be waiting for it by then.
fn limited<'a>(s: Option<&'a Selection>, place: impl Fn(P3) -> P3 + Sync + 'a) -> impl Fn(P3) -> f32 + Sync + 'a {
    let mask = s.map(|s| s.mask());
    move |p| mask.map_or(1.0, |m| {
        let [x, y, _] = place(p);
        m.get(x.floor() as i32, y.floor() as i32) as f32 / 255.0
    })
}

/// The model that has come of it, seen the same way. `px` is what it looks like, if that is known.
fn finished(f: &Figure, clay: Clay, px: Option<Raster>) -> Figure {
    let b = f.px().bounds();
    let size = (b.w() as u32, b.h() as u32);
    let (mut solid, bits) = clay.done();
    let paint = colors(f, &mut solid, bits.as_deref());
    let mut to = f.reshaped(Arc::new(solid), paint.map(Arc::new), f.pose.group, size, true);
    if let Some(px) = px.filter(|_| to.pose == f.pose && to.middle() == f.middle() && to.radius() == f.radius()) {
        to.looks_so(px);
    } else if let Some(d) = to.draw(size, Detail::Rough(1.0), &Stop::default()) {
        to.show(d);
    }
    to
}

/// The paint the new triangles have, when the old ones had this. What was merged of several gets the
/// colors of what was there before: if these weren't only one for each triangle they become paint.
fn colors(f: &Figure, to: &mut Solid, bits: Option<&[Bit]>) -> Option<Paint> {
    let old = &*f.solid;
    let Some(bits) = bits else {
        let paint = f.paint.as_deref()?;
        return paint.moved(to).or_else(|| Some(carried(f, paint, to, |i| Bit { of: i as u32, ..Bit::default() }, None)));
    };
    let loose = bits.iter().any(|b| b.loose);
    let style = &f.pose.looks.style;
    let varied = loose && style.own_colors && (old.tints.iter().any(|t| t[0] != t[1] || t[1] != t[2]) || !old.uv.is_empty() && old.looks.iter().any(|l| l.skin.is_some()));
    if f.paint.is_none() && !varied {
        return None;
    }
    if varied {
        let white = to.looks.len() as u32;
        to.looks.push(Look { color: Some(WHITE), skin: None });
        bits.iter().enumerate().filter(|(_, b)| b.loose).for_each(|(i, _)| {
            to.faces[i].look = white;
            if let Some(t) = to.tints.get_mut(i) {
                *t = [WHITE; 3];
            }
        });
    }
    // Only where something isn't as it was anything has to be looked up.
    let near = loose.then(|| {
        let mut same = vec![false; old.faces.len()];
        bits.iter().filter(|b| b.whole()).for_each(|b| same[b.of as usize] = true);
        Near::new(f.faces().into_par_iter().filter(|i| !same[*i]).map(|i| {
            let t = old.faces[i].p.map(|p| old.points[p as usize]);
            (t, unit(super::solid::cross(sub(t[1], t[0]), sub(t[2], t[0]))), i as u32)
        }).collect())
    });
    let sheets = f.sheets();
    let paint = carried(f, &sheets, to, |i| bits[i], near.as_ref().map(|n| (n, varied)));
    (!paint.is_empty()).then_some(paint)
}

/// `bit` says of each new triangle what it is a piece of. For those that are loose it is looked up in the
/// old model, and if that is asked for they get what they looked like there and not only the paint.
fn carried(f: &Figure, old: &Paint, to: &Solid, bit: impl Fn(usize) -> Bit + Sync, near: Option<(&Near, bool)>) -> Paint {
    let mut new = old.again(to, |i| Some(bit(i)).filter(|b| b.whole()).map(|b| b.of as usize));
    let grid = new.grid.clone();
    let there = f.surface(old);
    new.pieces.par_iter_mut().enumerate().for_each(|(i, slot)| {
        let mut made: Option<Arc<Piece>> = None;
        grid.each(i, |f, places, at| {
            let (b, s) = (bit(f), grid.sheet(f));
            let looked = near.filter(|_| b.loose);
            if looked.is_none() && !old.on(b.of as usize) {
                return;
            }
            let start = old.grid.sheet(b.of as usize).range().start;
            let copy = looked.is_none() && b.whole() && s.same(old.grid.sheet(b.of as usize));
            let t = to.faces[f].p.map(|p| to.points[p as usize]);
            let n = super::solid::cross(sub(t[1], t[0]), sub(t[2], t[0]));
            for (j, k) in places.enumerate() {
                let c = if copy {
                    old.get(start + k)
                } else if let Some(p) = s.near(s.middle(k)) {
                    let w = s.weights(p);
                    if let Some((near, all)) = looked {
                        let p = add(add(by(t[0], w[0]), by(t[1], w[1])), by(t[2], w[2]));
                        match near.find(p, Some(n).filter(|n| dot(*n, *n) > 0.0)) {
                            Some((of, w, _)) if all => there.at(of as usize, w),
                            Some((of, w, _)) => stored(old.at(of as usize, w)),
                            None => continue,
                        }
                    } else {
                        stored(old.at(b.of as usize, std::array::from_fn(|c| (0..3).map(|j| w[j] * b.w[j][c]).sum())))
                    }
                } else {
                    continue;
                };
                if c[3] > 0 {
                    Arc::make_mut(made.get_or_insert_with(blank))[at + j] = c;
                }
            }
        });
        *slot = made;
    });
    new
}

/// All that shows of it with as few triangles as do, none of it farther than so many millimeters from
/// where it was.
pub(super) fn simplify(f: &Figure, within: f64, stop: &Stop) -> Result<(Figure, usize), String> {
    let mut clay = Clay::new(&f.solid, f.faces());
    let all: Vec<usize> = clay.all().filter(|f| !clay.is_dead(*f)).collect();
    let faces: Vec<u32> = all.into_iter().map(|f| f as u32).collect();
    let points = clay.points_of(&faces);
    let gone = Fewer::new(&clay, (within / millimeters(f.solid.unit)) as f32).run(&mut clay, &points, stop);
    if stop.on() {
        return Err(super::shape::STOPPED.into());
    }
    if gone == 0 {
        return Err(format!("It can't have fewer triangles and stay within {within} mm."));
    }
    clay.shade();
    Ok((finished(f, clay, None), gone))
}
