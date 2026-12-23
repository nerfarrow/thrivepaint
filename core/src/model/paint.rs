//! Color that was put on a model by hand. Every triangle has a small sheet of its own for it, with
//! its longest edge as the lower side, and all sheets lie one after the other in one long row. So
//! nothing has to be unwrapped, and there are no seams: where two triangles meet, both have the
//! same color there. The row is cut into pieces that are shared until somebody writes to one, as
//! the tiles of a layer are.

use super::{see::{bright, Seen, FAR}, solid::{cross, dot, sub, Solid}, P3};
use crate::{geom::Rect, light::V4, Px};
use rayon::prelude::*;
use std::sync::Arc;

/// Places in one piece.
pub(super) const PIECE: usize = 1024;
pub(super) type Piece = [Px; PIECE];
/// As many places as a model gets at most, however finely it was painted.
const MOST: u64 = 1 << 26;
const NONE: u32 = u32::MAX;

/// The sheet of one triangle.
#[derive(Clone, Copy, Debug)]
pub(super) struct Sheet {
    /// Its first place in the row.
    from: u32,
    /// How many places lie beside and above each other.
    wide: u16,
    high: u16,
    /// Where the tip is above the lower side: 0 above its beginning, 1 above its end.
    lean: f32,
    /// How far the lower side is, and how high the tip.
    size: (f32, f32),
    /// The corner the lower side begins at.
    first: u8,
}

/// How the sheets lie. It stays the same as long as nothing needs more detail.
pub struct Grid {
    sheets: Vec<Sheet>,
    /// How far one place is across, and how far it was meant to be.
    pub step: f32,
    asked: f32,
    places: usize,
}

impl Sheet {
    fn of(solid: &Solid, f: usize) -> Sheet {
        let p = solid.faces[f].p.map(|i| solid.points[i as usize]);
        let long = |k: usize| {
            let e = sub(p[(k + 1) % 3], p[k]);
            dot(e, e)
        };
        let k = (0..3).max_by(|a, b| long(*a).total_cmp(&long(*b))).expect("three");
        let (along, up) = (sub(p[(k + 1) % 3], p[k]), sub(p[(k + 2) % 3], p[k]));
        let l2 = long(k);
        let wide = l2.sqrt();
        let n = cross(along, up);
        let high = if wide > 0.0 { dot(n, n).sqrt() / wide } else { 0.0 };
        let lean = if l2 > 0.0 { (dot(up, along) / l2).clamp(0.0, 1.0) } else { 0.0 };
        Sheet { from: 0, wide: 1, high: 1, lean, size: (wide, high), first: k as u8 }
    }

    pub fn places(&self) -> usize {
        self.wide as usize * self.high as usize
    }

    pub fn range(&self) -> std::ops::Range<usize> {
        self.from as usize..self.from as usize + self.places()
    }

    /// The middle of a place, across and up, from 0 to 1.
    pub fn middle(&self, i: usize) -> (f32, f32) {
        ((i % self.wide as usize) as f32 + 0.5, (i / self.wide as usize) as f32 + 0.5).scaled(self)
    }

    /// Whether that is on the triangle.
    fn inside(&self, (s, t): (f32, f32)) -> bool {
        s >= self.lean * t - 1e-6 && s <= 1.0 - (1.0 - self.lean) * t + 1e-6 && (0.0..=1.0).contains(&t)
    }

    /// The nearest point of the triangle to a place beside it. `None` if no point of the triangle
    /// takes any of its color from there.
    pub(super) fn near(&self, (s, t): (f32, f32)) -> Option<(f32, f32)> {
        if self.inside((s, t)) {
            return Some((s, t));
        }
        let (ds, dt) = (1.0 / self.wide as f32, 1.0 / self.high as f32);
        let below = (t - dt).max(0.0);
        if s < self.lean * below - ds || s > 1.0 - (1.0 - self.lean) * below + ds {
            return None;
        }
        Some(self.onto((s, t)))
    }

    /// The nearest point of the triangle to any place.
    pub fn onto(&self, (s, t): (f32, f32)) -> (f32, f32) {
        if self.inside((s, t)) {
            return (s, t);
        }
        let (w, h) = self.size;
        // Straight over to the side that leans there, as long as it is.
        let from = if s < self.lean * t { 0.0 } else { 1.0 };
        let (dx, dy) = ((self.lean - from) * w, h);
        let k = (((s - from) * w * dx + t * h * dy) / (dx * dx + dy * dy).max(f32::MIN_POSITIVE)).clamp(0.0, 1.0);
        (from + (self.lean - from) * k, k)
    }

    /// How many places lie beside and above each other.
    pub fn counts(&self) -> (usize, usize) {
        (self.wide as usize, self.high as usize)
    }

    /// Where each corner of the triangle is, across and up.
    pub fn corners(&self) -> [(f32, f32); 3] {
        [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].map(|w| self.at(w))
    }

    /// How much each corner of the triangle counts there.
    pub fn weights(&self, (s, t): (f32, f32)) -> [f32; 3] {
        let b = (s - self.lean * t).clamp(0.0, 1.0);
        let of = [(1.0 - b - t).max(0.0), b, t];
        let k = self.first as usize;
        let mut w = [0.0; 3];
        (0..3).for_each(|i| w[(k + i) % 3] = of[i]);
        w
    }

    /// The other way round.
    fn at(&self, w: [f32; 3]) -> (f32, f32) {
        let k = self.first as usize;
        let t = w[(k + 2) % 3];
        (w[(k + 1) % 3] + self.lean * t, t)
    }

    /// The place that is nearest there.
    pub fn place(&self, w: [f32; 3]) -> usize {
        let (s, t) = self.at(w);
        let x = ((s * self.wide as f32) as usize).min(self.wide as usize - 1);
        let y = ((t * self.high as f32) as usize).min(self.high as usize - 1);
        y * self.wide as usize + x
    }

    /// The places left and right of one, below and above it, as how much each corner counts there, and
    /// whether that is on the triangle.
    pub fn beside(&self, i: usize) -> [([f32; 3], bool); 4] {
        let (x, y) = ((i % self.wide as usize) as f32 + 0.5, (i / self.wide as usize) as f32 + 0.5);
        [(x - 1.0, y), (x + 1.0, y), (x, y - 1.0), (x, y + 1.0)].map(|p| {
            let (s, t) = p.scaled(self);
            let b = s - self.lean * t;
            let (of, k) = ([1.0 - b - t, b, t], self.first as usize);
            let mut w = [0.0; 3];
            (0..3).for_each(|i| w[(k + i) % 3] = of[i]);
            (w, self.inside((s, t)))
        })
    }

    /// Whether the sheet has a place there, also beside the triangle.
    pub fn holds(&self, w: [f32; 3]) -> bool {
        let (s, t) = self.at(w);
        (0.0..1.0).contains(&s) && (0.0..1.0).contains(&t)
    }

    /// Whether what is in one of them can be put into the other as it is.
    pub fn same(&self, o: &Sheet) -> bool {
        (self.wide, self.high, self.first) == (o.wide, o.high, o.first) && self.lean == o.lean
    }

    /// Whether it is still fine enough for a triangle that now would get this one.
    fn does(&self, new: &Sheet) -> bool {
        let enough = |a: u16, b: u16| a as u32 * 5 + 5 >= b as u32 * 4;
        enough(self.wide, new.wide) && enough(self.high, new.high) && new.places() * 6 + 64 >= self.places()
    }

    /// How many places it is round the sheet, or a few more.
    pub fn around(&self) -> usize {
        self.wide as usize + self.high as usize + 1
    }
}

trait Scaled {
    fn scaled(self, s: &Sheet) -> (f32, f32);
}

impl Scaled for (f32, f32) {
    fn scaled(self, s: &Sheet) -> (f32, f32) {
        (self.0 / s.wide as f32, self.1 / s.high as f32)
    }
}

impl Grid {
    /// Places that are `step` across, or as fine as there is room for.
    fn of(solid: &Solid, step: f32) -> Grid {
        let asked = step;
        let mut sheets: Vec<Sheet> = (0..solid.faces.len()).into_par_iter().map(|f| Sheet::of(solid, f)).collect();
        let many = |v: f32, step: f32| (v / step).ceil().clamp(1.0, 16384.0) as u16;
        let mut step = if step > 0.0 && step.is_finite() { step } else { 1.0 };
        for _ in 0..40 {
            let all: u64 = sheets.par_iter().map(|s| many(s.size.0, step) as u64 * many(s.size.1, step) as u64).sum();
            if all <= MOST {
                break;
            }
            step *= ((all as f32 / MOST as f32).sqrt() * 1.02).min(64.0);
        }
        let mut from = 0u32;
        for s in &mut sheets {
            (s.from, s.wide, s.high) = (from, many(s.size.0, step), many(s.size.1, step));
            from = from.saturating_add(s.places() as u32);
        }
        Grid { sheets, step, asked, places: from as usize }
    }

    /// The same for a model that was one with these sheets before: what `was` says is the triangle that had
    /// that number keeps its sheet, so that what is on it needn't be put on another one.
    fn after(&self, solid: &Solid, was: impl Fn(usize) -> Option<usize> + Sync) -> Grid {
        let mut new = Grid::of(solid, self.step);
        if new.step != self.step {
            return new;
        }
        new.asked = self.asked;
        let plain: Vec<Sheet> = new.sheets.clone();
        new.sheets.par_iter_mut().enumerate().for_each(|(f, s)| {
            if let Some(old) = was(f).map(|o| &self.sheets[o]).filter(|o| o.does(s)) {
                *s = Sheet { size: s.size, ..*old };
            }
        });
        let all: u64 = new.sheets.par_iter().map(|s| s.places() as u64).sum();
        if all > MOST {
            new.sheets = plain;
        }
        let mut from = 0;
        for s in &mut new.sheets {
            s.from = from;
            from += s.places() as u32;
        }
        new.places = from as usize;
        new
    }

    pub(super) fn sheet(&self, f: usize) -> &Sheet {
        &self.sheets[f]
    }

    /// The triangles with a place in that piece of the row.
    fn faces(&self, piece: usize) -> std::ops::Range<usize> {
        let (a, b) = (piece * PIECE, ((piece + 1) * PIECE).min(self.places));
        let first = self.sheets.partition_point(|s| s.range().end <= a);
        first..self.sheets.partition_point(|s| (s.from as usize) < b)
    }

    /// Runs `f(triangle, first place, places)` over the parts of sheets in that piece; places count
    /// from the beginning of the sheet.
    pub(super) fn each(&self, piece: usize, mut f: impl FnMut(usize, std::ops::Range<usize>, usize)) {
        let (a, b) = (piece * PIECE, (piece + 1) * PIECE);
        for i in self.faces(piece) {
            let r = self.sheets[i].range();
            let (from, to) = (r.start.max(a), r.end.min(b));
            f(i, from - r.start..to - r.start, from - a);
        }
    }

    pub(super) fn pieces(&self) -> usize {
        self.places.div_ceil(PIECE)
    }
}

/// What is painted. How opaque a place is says how much of the model's own color is covered there.
#[derive(Clone)]
pub struct Paint {
    pub(super) grid: Arc<Grid>,
    pub(super) pieces: Vec<Option<Arc<Piece>>>,
}

pub(super) fn blank() -> Arc<Piece> {
    Arc::new([[0; 4]; PIECE])
}

/// Red, green and blue as light, each times how opaque it is, and that.
pub(super) fn lit(p: Px) -> V4 {
    let a = p[3] as f32 / 255.0;
    V4([bright(p[0]) * a, bright(p[1]) * a, bright(p[2]) * a, a])
}

pub(super) fn stored(v: V4) -> Px {
    let V4([r, g, b, a]) = v;
    if a < 0.5 / 255.0 {
        return [0; 4];
    }
    let one = |v: f32| super::see::dark(v / a);
    [one(r), one(g), one(b), (a * 255.0 + 0.5) as u8]
}

impl Paint {
    pub(super) fn new(solid: &Solid, step: f32) -> Paint {
        let grid = Arc::new(Grid::of(solid, step));
        Paint { pieces: vec![None; grid.pieces()], grid }
    }

    /// Nothing yet, for a model that has come of the one this is on.
    pub(super) fn again(&self, solid: &Solid, was: impl Fn(usize) -> Option<usize> + Sync) -> Paint {
        let grid = Arc::new(self.grid.after(solid, was));
        Paint { pieces: vec![None; grid.pieces()], grid }
    }

    /// The very same on a model whose points are only somewhere else, if it is fine enough for that.
    pub(super) fn moved(&self, solid: &Solid) -> Option<Paint> {
        let grid = self.grid.after(solid, Some);
        let same = grid.sheets.len() == self.grid.sheets.len() && grid.sheets.par_iter().zip(&self.grid.sheets).all(|(a, b)| a.same(b));
        same.then(|| Paint { grid: Arc::new(grid), pieces: self.pieces.clone() })
    }

    /// How far across a place is to be for a model whose radius is so many pixels.
    pub(super) fn step(radius: f32, pixels: f64) -> f32 {
        radius / ((pixels * 1.25).clamp(512.0, 1e6) as u32).next_power_of_two() as f32
    }

    /// The same on finer sheets, if these are too coarse for what comes now.
    pub(super) fn fine_enough(self, solid: &Solid, step: f32) -> Paint {
        if step > self.grid.asked * 0.7 {
            return self;
        }
        let mut grid = Grid::of(solid, step);
        if grid.step > self.grid.step * 0.8 {
            return self;
        }
        grid.asked = step;
        let mut to = Paint { pieces: vec![None; grid.pieces()], grid: Arc::new(grid) };
        let grid = &to.grid;
        to.pieces.par_iter_mut().enumerate().for_each(|(i, slot)| {
            let mut new: Option<Box<Piece>> = None;
            grid.each(i, |f, places, at| {
                if !self.on(f) {
                    return;
                }
                let s = grid.sheet(f);
                for (j, n) in places.enumerate() {
                    if let Some(p) = s.near(s.middle(n)) {
                        let c = stored(self.at(f, s.weights(p)));
                        if c[3] > 0 {
                            new.get_or_insert_with(|| Box::new([[0; 4]; PIECE]))[at + j] = c;
                        }
                    }
                }
            });
            *slot = new.map(Arc::from);
        });
        to
    }

    pub(super) fn get(&self, i: usize) -> Px {
        self.pieces[i / PIECE].as_ref().map_or([0; 4], |p| p[i % PIECE])
    }

    /// Whether there can be any on that triangle.
    pub(super) fn on(&self, f: usize) -> bool {
        let r = self.grid.sheet(f).range();
        self.pieces[r.start / PIECE..=(r.end - 1) / PIECE].iter().any(|p| p.is_some())
    }

    pub fn is_empty(&self) -> bool {
        self.pieces.iter().all(|p| p.is_none())
    }

    /// The color at a point of a triangle, told by how much each corner counts, as light times how
    /// opaque it is.
    pub(super) fn at(&self, f: usize, w: [f32; 3]) -> V4 {
        let s = self.grid.sheet(f);
        let (wide, high) = (s.wide as usize, s.high as usize);
        let from = s.from as usize;
        if wide * high == 1 {
            return lit(self.get(from));
        }
        let (x, y) = s.at(w);
        let (x, y) = ((x * wide as f32 - 0.5).clamp(0.0, wide as f32 - 1.0), (y * high as f32 - 0.5).clamp(0.0, high as f32 - 1.0));
        let (x0, y0) = (x as usize, y as usize);
        let (x1, y1) = ((x0 + 1).min(wide - 1), (y0 + 1).min(high - 1));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let four = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)].map(|(x, y)| self.get(from + y * wide + x));
        if four[1] == four[0] && four[2] == four[0] && four[3] == four[0] {
            return lit(four[0]);
        }
        lit(four[0]) * ((1.0 - fx) * (1.0 - fy)) + lit(four[1]) * (fx * (1.0 - fy)) + lit(four[2]) * ((1.0 - fx) * fy) + lit(four[3]) * (fx * fy)
    }

    /// The middle of a place, as how much each corner counts. `None` where no color is ever looked up.
    pub(super) fn middle(&self, f: usize, place: usize) -> Option<[f32; 3]> {
        let s = self.grid.sheet(f);
        s.near(s.middle(place)).map(|p| s.weights(p))
    }

    /// The addresses of the pieces held, for adding up memory.
    pub fn piece_ptrs(&self) -> impl Iterator<Item = usize> + '_ {
        self.pieces.iter().flatten().map(|p| Arc::as_ptr(p) as usize)
    }
}

/// Where the points of a model are in a picture, and what is seen where: enough to find out what a
/// place on its surface looks like there.
pub(super) struct Sight<'a> {
    pub solid: &'a Solid,
    /// Right, down and how near, as `Eye::places` has it.
    pub at: &'a [P3],
    pub seen: &'a [Seen],
    pub size: (usize, usize),
    pub perspective: bool,
    /// What one pixel to the side is, in radiuses.
    pub step: f32,
}

/// A triangle as it lies in the picture.
#[derive(Clone, Copy)]
struct Lies {
    p: [P3; 3],
    /// How much nearer it gets with each pixel to the right and down.
    slope: (f32, f32),
    /// Which way round its corners go.
    round: bool,
}

impl Sight<'_> {
    fn deep(&self, near: f32) -> f32 {
        if self.perspective { FAR - 1.0 / near } else { near }
    }

    fn lies(&self, f: usize) -> Lies {
        let p = self.solid.faces[f].p.map(|i| self.at[i as usize]);
        let [a, b, c] = p.map(|p| p.map(|v| v as f64));
        let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        let (zb, zc) = (b[2] - a[2], c[2] - a[2]);
        let slope = if area.abs() < 1e-12 { (0.0, 0.0) } else { (((zb * (c[1] - a[1]) - zc * (b[1] - a[1])) / area) as f32, ((zc * (b[0] - a[0]) - zb * (c[0] - a[0])) / area) as f32) };
        Lies { p, slope, round: area < 0.0 }
    }

    /// Whether what lies there so near is what one sees, `f` being the triangle it is on.
    fn visible(&self, f: usize, l: &Lies, x: f32, y: f32, near: f32) -> bool {
        let other = self.seen[y as usize * self.size.0 + x as usize].face;
        if other == f as u32 {
            return true;
        }
        if other == NONE {
            return false;
        }
        let o = self.lies(other as usize);
        // As near as that one is just there, or would be if it went on.
        let [a, ..] = o.p;
        let there = a[2] + (x - a[0]) * o.slope.0 + (y - a[1]) * o.slope.1;
        let k = if self.perspective { 1.0 / (near * near) } else { 1.0 };
        // Over one pixel each of them can go back by so much.
        let steep = |l: &Lies| (l.slope.0.hypot(l.slope.1) * k).min(8.0 * self.step);
        let gap = (self.step + steep(l) + steep(&o)) * if l.round == o.round { 1.0 } else { 0.25 };
        let there = if self.perspective { there.max(1e-3) } else { there };
        self.deep(near) >= self.deep(there) - gap
    }

    /// A pixel next to that one in which the triangle is seen: what is just under the edge of something
    /// gets the color from there, so that nothing bare looks out along it.
    fn beside(&self, f: usize, x: i32, y: i32) -> Option<(i32, i32)> {
        let (w, h) = (self.size.0 as i32, self.size.1 as i32);
        [(0, -1), (-1, 0), (1, 0), (0, 1), (-1, -1), (1, -1), (-1, 1), (1, 1)]
            .map(|(a, b)| (x + a, y + b)).into_iter()
            .find(|(x, y)| (0..w).contains(x) && (0..h).contains(y) && self.seen[*y as usize * self.size.0 + *x as usize].face == f as u32)
    }

    /// Puts color on every place that shows in a pixel of `area` for which `new` has one. Both go by
    /// rows of `area`.
    pub fn lay(&self, paint: &mut Paint, faces: std::ops::Range<usize>, area: Rect, new: &[Option<Px>]) {
        let (x0, y0, x1, y1) = (area.x0 as f32, area.y0 as f32, area.x1 as f32, area.y1 as f32);
        let hit: Vec<bool> = (0..self.solid.faces.len()).into_par_iter().map(|f| {
            faces.contains(&f) && {
                let p = self.solid.faces[f].p.map(|i| self.at[i as usize]);
                let (lo, hi) = (|k: usize| p[0][k].min(p[1][k]).min(p[2][k]), |k: usize| p[0][k].max(p[1][k]).max(p[2][k]));
                lo(0) < x1 && hi(0) >= x0 && lo(1) < y1 && hi(1) >= y0
            }
        }).collect();
        let grid = paint.grid.clone();
        paint.pieces.par_iter_mut().enumerate().for_each(|(i, slot)| {
            let mut put: Vec<(u16, Px)> = vec![];
            grid.each(i, |f, places, at| {
                if !hit[f] {
                    return;
                }
                let (s, l) = (grid.sheet(f), self.lies(f));
                let wide = s.wide as usize;
                // Where it is in the picture, and how near.
                let find = |p: (f32, f32)| {
                    let mut w = s.weights(p);
                    if self.perspective {
                        (0..3).for_each(|i| w[i] /= l.p[i][2]);
                    }
                    let sum = w[0] + w[1] + w[2];
                    let of = |k: usize| (w[0] * l.p[0][k] + w[1] * l.p[1][k] + w[2] * l.p[2][k]) / sum;
                    (of(0), of(1), of(2))
                };
                let mut n = places.start;
                while n < places.end {
                    // One row of the sheet at a time: a straight line in the picture as well.
                    let end = ((n / wide + 1) * wide).min(places.end);
                    let ends = [n, end - 1].map(|n| s.near(s.middle(n)).map(find));
                    if let [Some(a), Some(b)] = ends {
                        if a.0.max(b.0) < x0 - 2.0 || a.0.min(b.0) > x1 + 2.0 || a.1.max(b.1) < y0 - 2.0 || a.1.min(b.1) > y1 + 2.0 {
                            n = end;
                            continue;
                        }
                    }
                    for m in n..end {
                        let Some(p) = s.near(s.middle(m)) else { continue };
                        let (x, y, near) = find(p);
                        if !(x >= x0 && x < x1 && y >= y0 && y < y1) {
                            continue;
                        }
                        let (px, py) = (x as i32, y as i32);
                        let here = if self.visible(f, &l, x, y, near) { Some((px, py)) } else { self.beside(f, px, py).filter(|p| area.contains(p.0, p.1)) };
                        let c = here.and_then(|(px, py)| new[(py - area.y0) as usize * area.w() as usize + (px - area.x0) as usize]);
                        if let Some(c) = c {
                            put.push(((at + m - places.start) as u16, c));
                        }
                    }
                    n = end;
                }
            });
            if !put.is_empty() {
                let p = Arc::make_mut(slot.get_or_insert_with(blank));
                put.into_iter().for_each(|(i, c)| p[i as usize] = c);
                if p.iter().all(|c| c[3] == 0) {
                    *slot = None;
                }
            }
        });
    }

    /// How much each corner of a triangle counts at a place in the picture.
    pub fn weights(&self, f: usize, x: f32, y: f32) -> [f32; 3] {
        super::see::weights(self.solid.faces[f].p.map(|i| self.at[i as usize]), self.perspective, x as f64, y as f64)
    }
}
