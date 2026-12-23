//! A shape on the surface of a model, or a cut through it, while it can still be changed: where it is,
//! how it lies, and what pulling at its handles does.

use super::{
    add, by, cross, dot,
    form::{millimeters, Body, Form, Kind},
    sub, unit, wide,
    work::{Ink, Op, Side},
    How, Move, D3,
};
use crate::{
    geom::{pt, Mods, Pt},
    model::{fill::{Beside, NONE}, Figure, Front, Up},
    open::Hold,
    Px,
};
use rayon::prelude::*;
use std::{collections::HashSet, f64::consts::TAU, sync::Arc};

/// Which way a shape goes from where it stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Way {
    /// Straight out of the surface.
    #[default]
    Surface,
    /// As the model's height does.
    Up,
    /// Towards the one who looks.
    Me,
}

/// How a cut lies.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Plane {
    /// Along the line that was drawn, straight away from the one who looks.
    #[default]
    Drawn,
    Level,
    /// Upright, between left and right or front and back of the model.
    Sides,
    Front,
}

/// What is set for both tools.
#[derive(Clone, Debug, PartialEq)]
pub struct Set {
    pub kind: Kind,
    /// In millimeters: across, the other way, high or deep.
    pub size: D3,
    /// Corners, top, wall and head: what a kind has besides.
    pub extra: [f64; 4],
    pub body: Option<Arc<Body>>,
    pub how: How,
    /// All the way through the model.
    pub through: bool,
    pub way: Way,
    /// In degrees.
    pub turn: f64,
    /// New surfaces get the primary color, not the one that is there.
    pub primary: bool,
    pub plane: Plane,
    pub keep: Side,
    /// How far apart both sides are moved, in millimeters.
    pub apart: f64,
    /// How far a cut is from the model's lowest, leftmost or foremost point, in millimeters.
    pub at: f64,
}

impl Default for Set {
    fn default() -> Set {
        Set { kind: Kind::default(), size: [10.0; 3], extra: [2.0, 0.0, 2.0, 20.0], body: None, how: How::CutOut, through: false, way: Way::default(), turn: 0.0, primary: false, plane: Plane::default(), keep: Side::default(), apart: 5.0, at: 0.0 }
    }
}

impl Set {
    fn extra_of(kind: Kind) -> Option<usize> {
        [Kind::RoundedBox, Kind::Cone, Kind::Tube, Kind::ScrewHole].iter().position(|k| *k == kind)
    }

    pub fn form(&self) -> Form {
        Form { kind: self.kind, size: self.size, extra: Set::extra_of(self.kind).map_or(0.0, |i| self.extra[i]), body: self.body.clone().filter(|_| self.kind == Kind::Model) }
    }

    /// Whether a shape like that can go all the way through a model.
    pub fn may_go_through(&self) -> bool {
        self.how != How::Join && !matches!(self.kind, Kind::Sphere | Kind::Model)
    }

    pub fn all_through(&self) -> bool {
        self.through && self.may_go_through()
    }

    /// Another model keeps its proportions, seen from above.
    pub fn resize(&mut self, side: usize, v: f64) {
        let v = v.clamp(0.01, 100_000.0);
        if self.kind == Kind::Model && side < 2 {
            let k = v / self.size[side];
            self.size[1 - side] = (self.size[1 - side] * k).max(0.001);
        }
        self.size[side] = v;
    }

    /// Takes another kind, with what it needs to look like one.
    pub fn choose(&mut self, kind: Kind) {
        self.kind = kind;
        if kind == Kind::ScrewHole {
            self.how = How::CutOut;
            if self.extra[3] <= self.size[0] {
                self.extra[3] = self.size[0] * 2.0;
            }
        }
        if kind == Kind::Tube && self.extra[2] * 2.0 >= self.size[0].min(self.size[1]) {
            self.extra[2] = tidy(self.size[0].min(self.size[1]) / 5.0, 0.01);
        }
    }

    pub fn take_body(&mut self, b: Arc<Body>) {
        (self.kind, self.size, self.body) = (Kind::Model, b.size.map(|v| tidy(v.max(0.01), 0.01)), Some(b));
    }

    /// If it would be far too large or too small on a model of that size, a quarter of that.
    fn suit(&mut self, model: f64) {
        let most = self.size[0].max(self.size[1]);
        if most > model * 1.5 || most < model / 400.0 {
            let k = tidy(model / 4.0, model / 400.0) / most;
            self.size = self.size.map(|v| v * k);
            self.extra = self.extra.map(|v| v * k);
        }
    }
}

/// Rounded to a step that is easy to read, about as large as `step`.
fn tidy(v: f64, step: f64) -> f64 {
    let p = 10f64.powf(step.max(1e-6).log10().floor());
    (v / p).round() * p
}

/// A place on a model.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub at: D3,
    /// Straight out of the surface there.
    out: D3,
    face: u32,
    /// The color it has there, if the model has any.
    ink: Option<Px>,
    /// Towards the one who looked, and what was right for them.
    me: D3,
    right: D3,
    /// Where that was in the picture.
    seen: Pt,
}

#[derive(Clone, Debug)]
pub enum What {
    Shape(Spot),
    Cut {
        /// Goes through here, and which way the upper side is.
        through: D3,
        n: D3,
        /// From where to where the model reaches along that.
        span: (f64, f64),
        /// The line as drawn, as long as it is looked at from there.
        line: Option<(Pt, Pt)>,
        ink: Option<Px>,
    },
}

#[derive(Clone)]
pub struct Carve {
    /// The model without it.
    pub base: Arc<Figure>,
    /// That as it is seen, once somebody needs it.
    pub(crate) front: Option<Arc<Front>>,
    pub set: Set,
    pub what: What,
    /// How near to a handle is on it, in pixels of the picture.
    near: f64,
}

impl std::fmt::Debug for Carve {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{:?} {:?}", self.set, self.what)
    }
}

/// What lies under a shape, piece by piece.
struct Foot {
    area: f64,
    n: D3,
    /// From where to where it reaches, as the shape sees it.
    lo: f64,
    hi: f64,
}

/// The part of a triangle over a figure that bulges nowhere inwards, against the clock.
fn clip(mut p: Vec<D3>, by: &[[f64; 2]]) -> Vec<D3> {
    for i in 0..by.len() {
        let (a, b) = (by[i], by[(i + 1) % by.len()]);
        let side = |q: &D3| (b[0] - a[0]) * (q[1] - a[1]) - (b[1] - a[1]) * (q[0] - a[0]);
        let mut out = Vec::with_capacity(p.len() + 1);
        for k in 0..p.len() {
            let (q, r) = (p[k], p[(k + 1) % p.len()]);
            let (s, t) = (side(&q), side(&r));
            if s >= 0.0 {
                out.push(q);
            }
            if (s > 0.0 && t < 0.0) || (s < 0.0 && t > 0.0) {
                let w = s / (s - t);
                out.push(std::array::from_fn(|i| q[i] + (r[i] - q[i]) * w));
            }
        }
        p = out;
        if p.is_empty() {
            break;
        }
    }
    p
}

fn oval(w: f64, d: f64) -> Vec<[f64; 2]> {
    // Round it, not in it.
    let k = 1.0 / (TAU / 48.0).cos();
    (0..24).map(|i| (TAU * i as f64 / 24.0).sin_cos()).map(|(s, c)| [w / 2.0 * k * c, d / 2.0 * k * s]).collect()
}

/// A way in which the model is even on all sides, if it is nearly that one.
fn straight(d: D3) -> D3 {
    (0..3).find(|i| d[*i].abs() > 0.99996).map_or(d, |k| std::array::from_fn(|i| if i == k { d[k].signum() } else { 0.0 }))
}

impl Move {
    /// Where that point was before. Only for what wasn't pulled out of square.
    fn back(&self, p: D3) -> D3 {
        let d = sub(p, self.to);
        self.axes.map(|a| dot(d, a) / dot(a, a))
    }
}

impl Figure {
    fn corners_of(&self, f: usize) -> [D3; 3] {
        self.solid.faces[f].p.map(|i| wide(self.solid.points[i as usize]))
    }

    fn flat(&self, f: usize) -> D3 {
        let [a, b, c] = self.corners_of(f);
        cross(sub(b, a), sub(c, a))
    }

    /// All that is joined to a triangle and lies over a figure, as long as it faces that way too.
    fn foot(&self, face: u32, frame: &Move, over: &[[f64; 2]]) -> Vec<Foot> {
        let beside = self.solid.beside.get_or_init(|| Beside::of(&self.solid));
        let (mut todo, mut seen, mut out) = (vec![face], HashSet::from([face]), vec![]);
        while let Some(f) = todo.pop() {
            let n = unit(self.flat(f as usize));
            let up = dot(n, unit(frame.axes[2]));
            if (f != face && up < 0.05) || seen.len() > 300_000 {
                continue;
            }
            let p = clip(self.corners_of(f as usize).map(|p| frame.back(p)).to_vec(), over);
            if p.len() < 3 {
                continue;
            }
            let area = (1..p.len() - 1).map(|i| (p[i][0] - p[0][0]) * (p[i + 1][1] - p[0][1]) - (p[i][1] - p[0][1]) * (p[i + 1][0] - p[0][0])).sum::<f64>().abs() / 2.0;
            out.push(Foot { area, n, lo: p.iter().map(|p| p[2]).fold(f64::MAX, f64::min), hi: p.iter().map(|p| p[2]).fold(f64::MIN, f64::max) });
            todo.extend(beside.over[f as usize].iter().filter(|g| **g != NONE && self.faces().contains(&(**g as usize))).copied().filter(|g| seen.insert(*g)));
        }
        out
    }

    /// The middle of the flat face that triangle is in.
    fn middle_of(&self, face: u32) -> D3 {
        let beside = self.solid.beside.get_or_init(|| Beside::of(&self.solid));
        let n = unit(self.flat(face as usize));
        let at = self.corners_of(face as usize)[0];
        let frame = frame(at, n, self.axes()[0], 1.0, 0.0);
        let (mut todo, mut seen) = (vec![face], HashSet::from([face]));
        let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
        while let Some(f) = todo.pop() {
            let m = self.flat(f as usize);
            // Slivers have no direction of their own.
            if f != face && dot(unit(m), n) < 0.9999 && dot(m, m) > 1e-12 {
                continue;
            }
            for p in self.corners_of(f as usize).map(|p| frame.back(p)) {
                (0..2).for_each(|i| (lo[i], hi[i]) = (lo[i].min(p[i]), hi[i].max(p[i])));
            }
            todo.extend(beside.over[f as usize].iter().filter(|g| **g != NONE).copied().filter(|g| seen.insert(*g)));
        }
        frame.at([(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, 0.0])
    }

    /// From where to where the part that shows reaches that way.
    fn reaches(&self, n: D3) -> (f64, f64) {
        let s = &self.solid;
        s.faces[self.faces()].par_iter().flat_map_iter(|f| f.p).map(|i| dot(n, wide(s.points[i as usize]))).fold(|| (f64::MAX, f64::MIN), |b, v| (b.0.min(v), b.1.max(v))).reduce(|| (f64::MAX, f64::MIN), |a, b| (a.0.min(b.0), a.1.max(b.1)))
    }

    fn up(&self) -> D3 {
        match self.pose.up {
            Up::Z => [0.0, 0.0, 1.0],
            Up::Y => [0.0, 1.0, 0.0],
        }
    }

    /// Its height, and what is left to right and front to back of it, as directions.
    fn plane(&self, p: Plane) -> Option<D3> {
        match (p, self.pose.up) {
            (Plane::Drawn, _) => None,
            (Plane::Level, _) => Some(self.up()),
            (Plane::Sides, _) => Some([1.0, 0.0, 0.0]),
            (Plane::Front, Up::Z) => Some([0.0, 1.0, 0.0]),
            (Plane::Front, Up::Y) => Some([0.0, 0.0, 1.0]),
        }
    }

    /// The longest side of the part that shows, in millimeters.
    fn long(&self) -> f64 {
        let (_, size) = self.shows();
        size.iter().fold(0.0, |a: f32, b| a.max(*b)) as f64 * millimeters(self.solid.unit)
    }
}

/// How a shape stands at a place: its height along `z`, its width along that side of the model that
/// goes most to the right, turned by so many degrees.
fn frame(at: D3, z: D3, right: D3, k: f64, turn: f64) -> Move {
    let onto = |d: D3| sub(d, by(z, dot(d, z)));
    let mut best: Option<(f64, D3)> = None;
    for i in 0..6 {
        let e: D3 = std::array::from_fn(|j| if j == i / 2 { 1.0 - 2.0 * (i % 2) as f64 } else { 0.0 });
        let p = onto(e);
        if dot(p, p) > 0.12 {
            let fit = dot(unit(p), right);
            if best.is_none_or(|b| fit > b.0 + 1e-9) {
                best = Some((fit, unit(p)));
            }
        }
    }
    let x = best.expect("one of three is always across").1;
    let m = Move::turn(z, turn);
    let (x, y) = (m.dir(x), m.dir(cross(z, x)));
    Move { axes: [by(x, k), by(y, k), by(z, k)], to: at }
}

impl Front {
    /// Where the surface is in the picture, for a shape that reaches so far to each side of it.
    fn spot(&self, p: Pt, far: f64, middle: bool) -> Option<Spot> {
        let (face, w) = self.at(p.x.floor() as i32, p.y.floor() as i32)?;
        let f = self.figure();
        let t = f.corners_of(face);
        let mut at: D3 = std::array::from_fn(|i| (0..3).map(|k| w[k] as f64 * t[k][i]).sum());
        let flat = unit(f.flat(face));
        let [right, _, me] = f.axes();
        // Some files have faces that are inside out.
        let flat = if dot(flat, me) < -0.2 { by(flat, -1.0) } else { flat };
        if middle {
            at = f.middle_of(face as u32);
        }
        // Where the surface is round, out of what is round about: not just out of one of its facets.
        let foot = f.foot(face as u32, &frame(at, flat, right, 1.0, 0.0), &oval(far * 2.0, far * 2.0));
        let (all, same) = foot.iter().fold((0.0, 0.0), |(a, s), x| (a + x.area, if dot(x.n, flat) > 0.99985 { s + x.area } else { s }));
        let out = if middle || same >= 0.35 * all { flat } else { unit(foot.iter().fold([0.0; 3], |s, x| add(s, by(x.n, x.area)))) };
        Some(Spot { at, out: straight(out), face: face as u32, ink: self.ink(face, w), me, right, seen: p })
    }

    /// What turns the model so that it stands on the face at that place. `None` beside it.
    pub(crate) fn laid(&self, p: Pt) -> Option<Move> {
        let (face, _) = self.at(p.x.floor() as i32, p.y.floor() as i32)?;
        let f = self.figure();
        let n = unit(f.flat(face));
        let n = straight(if dot(n, f.axes()[2]) < -0.2 { by(n, -1.0) } else { n });
        let down = by(f.up(), -1.0);
        let (axis, c) = (cross(n, down), dot(n, down));
        let s = dot(axis, axis).sqrt();
        let m = match (s < 1e-9, c > 0.0) {
            (true, true) => Move::NONE,
            // Right onto its head, round one of the directions across.
            (true, false) => Move::turn(if n[0].abs() > 0.5 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] }, 180.0),
            _ => Move::turn(axis, s.atan2(c).to_degrees()),
        };
        Some(m.standing(f))
    }

    /// The color of the model at a place, if it has any there.
    fn ink(&self, face: usize, w: [f32; 3]) -> Option<Px> {
        let f = self.figure();
        f.surface(&f.sheets()).given(face, w)
    }
}

impl Carve {
    pub fn shape(front: Arc<Front>, p: Pt, set: &Set, near: f64, middle: bool) -> Option<Carve> {
        let mut set = set.clone();
        let base = front.figure().clone();
        set.suit(base.long());
        let far = set.size[0].max(set.size[1]) / 2.0 / millimeters(base.solid.unit);
        let spot = front.spot(p, far, middle)?;
        Some(Carve { base, front: Some(front), set, what: What::Shape(spot), near })
    }

    pub fn cut(front: Arc<Front>, p: Pt, set: &Set, near: f64) -> Option<Carve> {
        let base = front.figure().clone();
        let (face, w) = front.at(p.x.floor() as i32, p.y.floor() as i32).map_or((None, [0.0; 3]), |(f, w)| (Some(f), w));
        // Begun beside it, it goes through its middle until it comes to it.
        let through = face.map_or(wide(base.middle()), |f| {
            let t = base.corners_of(f);
            std::array::from_fn(|i| (0..3).map(|k| w[k] as f64 * t[k][i]).sum())
        });
        let ink = face.and_then(|f| front.ink(f, w));
        let n = base.plane(set.plane);
        let line = n.is_none().then_some((p, p));
        let mut c = Carve { base, front: Some(front), set: set.clone(), what: What::Cut { through, n: n.unwrap_or([0.0, 0.0, 1.0]), span: (0.0, 0.0), line, ink }, near };
        c.measured();
        Some(c)
    }

    fn unit(&self) -> f64 {
        millimeters(self.base.solid.unit)
    }

    /// After a cut was moved or turned: how far from the lowest point it is.
    fn measured(&mut self) {
        let mm = self.unit();
        if let What::Cut { through, n, span, .. } = &mut self.what {
            *span = self.base.reaches(*n);
            self.set.at = tidy((dot(*n, *through) - span.0) * mm, 0.01);
        }
    }

    /// How the shape stands.
    fn frame(&self, s: &Spot) -> Move {
        let up = self.base.up();
        let z = match self.set.way {
            Way::Surface => s.out,
            Way::Up => if dot(up, s.out) < -0.05 { by(up, -1.0) } else { up },
            Way::Me => straight(s.me),
        };
        frame(s.at, z, s.right, 1.0 / self.unit(), self.set.turn)
    }

    fn into(&self) -> bool {
        self.set.how != How::Join
    }

    /// So far it has to go on behind its ground, so that nothing is left between it and the surface.
    fn below(&self, s: &Spot, frame: &Move) -> f64 {
        if self.set.kind == Kind::Sphere {
            return 0.0;
        }
        let [w, d, _] = self.set.size;
        let over = match self.set.kind {
            Kind::Box | Kind::RoundedBox | Kind::Model => vec![[-w / 2.0, -d / 2.0], [w / 2.0, -d / 2.0], [w / 2.0, d / 2.0], [-w / 2.0, d / 2.0]],
            Kind::ScrewHole => oval(w.max(self.set.extra[3]), d.max(self.set.extra[3] * d / w)),
            Kind::Hexagon => oval(w * 1.16, d * 1.16),
            _ => oval(w, d),
        };
        let far = self.base.foot(s.face, frame, &over).iter().map(|x| if self.into() { x.hi } else { -x.lo }).fold(0.0, f64::max);
        far.min(w.max(d) * 2.0) + self.base.long() * 1e-4
    }

    /// What is to be done to the model for it.
    pub fn op(&self, primary: Px) -> Op {
        let ink = |there: Option<Px>| if self.set.primary { Ink::One(Some([primary[0], primary[1], primary[2], 255])) } else { Ink::Around(there) };
        match &self.what {
            What::Shape(s) => {
                let at = self.frame(s);
                let mut form = self.set.form();
                if self.set.all_through() {
                    form.size[2] = self.base.long() * 4.0;
                }
                // What is added looks like itself, if it looks like anything. A hole is of what is round it.
                let other = form.body.as_ref().filter(|_| form.kind == Kind::Model && !self.set.primary && self.set.how != How::CutOut);
                let (own, color) = other.map_or((false, None), |b| (b.is_colored(), b.color()));
                Op::Put { below: self.below(s, &at), at, how: self.set.how, ink: color.map_or(ink(s.ink), |c| Ink::One(Some(c))), own, on: s.face, form }
            }
            What::Cut { through, n, ink: there, .. } => Op::Cut { n: *n, d: dot(*n, *through), keep: self.set.keep, apart: self.set.apart / self.unit(), ink: ink(*there) },
        }
    }

    /// Other settings than before. Says whether that changes anything.
    pub fn tune(&mut self, to: &Set) -> bool {
        let was = std::mem::replace(&mut self.set, to.clone());
        let mm = self.unit();
        match &mut self.what {
            What::Shape(_) => {
                // That of the other tool is none of its business.
                let of = |s: &Set| Set { plane: Plane::Drawn, keep: Side::Both, apart: 0.0, at: 0.0, ..s.clone() };
                return of(&was) != of(to);
            }
            What::Cut { through, n, span, line, .. } => {
                if to.plane != was.plane {
                    if let Some(to) = self.base.plane(to.plane) {
                        (*n, *line) = (to, None);
                    }
                    self.measured();
                } else if to.at != was.at {
                    *through = add(*through, by(*n, to.at / mm + span.0 - dot(*n, *through)));
                    *line = None;
                }
            }
        }
        (was.plane, was.keep, was.apart, was.at, was.primary) != (to.plane, to.keep, to.apart, to.at, to.primary)
    }

    // ---- on the canvas ----

    /// Where a point of the shape is in the picture.
    fn see(&self, p: D3) -> Pt {
        self.base.see(p).0
    }

    /// The lines that show it, each a row of points in the picture.
    pub fn wire(&self) -> Vec<Vec<Pt>> {
        match &self.what {
            What::Shape(s) => {
                let f = self.frame(s);
                let mut form = self.set.form();
                if self.set.all_through() {
                    // As far as the model goes there.
                    let (lo, _) = self.base.reaches(unit(f.axes[2]));
                    form.size[2] = ((dot(unit(f.axes[2]), s.at) - lo) * self.unit()).max(0.01);
                }
                form.wire(self.into()).iter().map(|l| l.iter().map(|p| self.see(f.at(*p))).collect()).collect()
            }
            What::Cut { through, n, .. } => {
                let f = frame(*through, *n, self.base.axes()[0], 1.0, 0.0);
                let (u, v) = (f.axes[0], f.axes[1]);
                let ((a, b), (c, d)) = (self.base.reaches(u), self.base.reaches(v));
                let more = 0.04 * (b - a).max(d - c);
                let at = |x: f64, y: f64| self.see(add(*through, add(by(u, x - dot(u, *through)), by(v, y - dot(v, *through)))));
                let (a, b, c, d) = (a - more, b + more, c - more, d + more);
                vec![vec![at(a, c), at(b, c), at(b, d), at(a, d), at(a, c)]]
            }
        }
    }

    /// The handles; one that can't be pulled from here is nowhere.
    pub fn nubs(&self) -> Vec<Pt> {
        let none = pt(f64::NAN, f64::NAN);
        match &self.what {
            What::Shape(s) => {
                let f = self.frame(s);
                let [w, d, h] = self.set.size;
                let most = self.base.pose.size / self.base.radius() as f64;
                (0..5).map(|i| {
                    let (p, axis) = match i {
                        0 => ([w / 2.0, 0.0, 0.0], 0),
                        1 => ([-w / 2.0, 0.0, 0.0], 0),
                        2 => ([0.0, d / 2.0, 0.0], 1),
                        3 => ([0.0, -d / 2.0, 0.0], 1),
                        _ => ([0.0, 0.0, if self.set.kind == Kind::Sphere { h / 2.0 } else if self.into() { -h } else { h }], 2),
                    };
                    let seen = self.slope(s.at, unit(f.axes[axis]));
                    if seen.0.hypot(seen.1) < most * 0.12 || axis == 2 && self.set.all_through() { none } else { self.see(f.at(p)) }
                }).collect()
            }
            What::Cut { line: Some((a, b)), .. } => vec![*a, *b],
            What::Cut { .. } => vec![],
        }
    }

    /// How far one goes in the picture for a step of 1 that way.
    fn slope(&self, at: D3, way: D3) -> (f64, f64) {
        let step = self.base.radius() as f64 * 1e-3;
        let (a, b) = (self.see(add(at, by(way, -step))), self.see(add(at, by(way, step))));
        ((b.x - a.x) / (2.0 * step), (b.y - a.y) / (2.0 * step))
    }

    /// How far along a line through `at` one is nearest to that place in the picture.
    fn along(&self, at: D3, way: D3, p: Pt) -> f64 {
        let mut t = 0.0;
        for _ in 0..8 {
            let here = add(at, by(way, t));
            let (q, s) = (self.see(here), self.slope(here, way));
            let l = s.0 * s.0 + s.1 * s.1;
            if l <= 1e-12 {
                break;
            }
            let most = self.base.radius() as f64 * 2.0;
            t += (((p.x - q.x) * s.0 + (p.y - q.y) * s.1) / l).clamp(-most, most);
        }
        t
    }

    /// Where the square with arrows that moves it all hangs: the lowest and rightmost it is.
    pub fn corner(&self) -> Pt {
        match &self.what {
            What::Cut { line: Some((_, b)), .. } => *b,
            _ => {
                let all = self.wire();
                all.iter().flatten().fold(pt(f64::MIN, f64::MIN), |a, p| pt(a.x.max(p.x), a.y.max(p.y)))
            }
        }
    }

    /// Whether that place is on it.
    fn holds(&self, p: Pt) -> bool {
        let mut all: Vec<Pt> = self.wire().concat();
        all.sort_by(|a, b| (a.x, a.y).partial_cmp(&(b.x, b.y)).unwrap_or(std::cmp::Ordering::Equal));
        let turn = |a: Pt, b: Pt, c: Pt| (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
        let half = |points: &mut dyn Iterator<Item = &Pt>| {
            let mut v: Vec<Pt> = vec![];
            for p in points {
                while v.len() > 1 && turn(v[v.len() - 2], v[v.len() - 1], *p) <= 0.0 {
                    v.pop();
                }
                v.push(*p);
            }
            v.pop();
            v
        };
        let hull = [half(&mut all.iter()), half(&mut all.iter().rev())].concat();
        hull.len() > 2 && (0..hull.len()).all(|i| turn(hull[i], hull[(i + 1) % hull.len()], p) >= 0.0)
    }

    pub fn hold(&self, p: Pt, right: bool, reach: f64) -> Option<Hold> {
        if let Some(i) = self.nubs().iter().rposition(|q| q.dist(p) <= reach) {
            return Some(Hold::Nub(i));
        }
        let h = self.corner() + pt(reach * 2.6, reach * 2.6);
        if (p.x - h.x).abs() <= reach && (p.y - h.y).abs() <= reach {
            return Some(Hold::Move);
        }
        match &self.what {
            What::Shape(_) if self.holds(p) => Some(if right { Hold::Turn } else { Hold::Move }),
            What::Shape(_) => None,
            What::Cut { line: Some((a, b)), .. } => {
                let d = *b - *a;
                let l = d.x * d.x + d.y * d.y;
                let t = if l > 0.0 { (((p.x - a.x) * d.x + (p.y - a.y) * d.y) / l).clamp(0.0, 1.0) } else { 0.0 };
                (a.lerp(*b, t).dist(p) <= reach).then_some(Hold::Move)
            }
            What::Cut { .. } => self.holds(p).then_some(Hold::Move),
        }
    }

    /// As it is after dragging from `start` to `p`.
    pub fn dragged(&self, hold: Hold, start: Pt, p: Pt, m: Mods) -> Carve {
        let mut to = self.clone();
        if matches!(hold, Hold::Spin) {
            // Nothing is held but the model.
            let mut f = Figure::clone(&self.base);
            f.pose = f.dragged(if m.alt { Hold::Turn } else { hold }, start, p, m);
            (to.base, to.front) = (Arc::new(f), None);
            if let What::Cut { line, .. } = &mut to.what {
                *line = None;
            }
            return to;
        }
        // One pixel is so much.
        let fine = self.base.radius() as f64 / self.base.pose.size * self.unit();
        let moved = p - start;
        match (&mut to.what, hold) {
            (What::Shape(s), Hold::New) => {
                if start.dist(p) > self.near * 0.5 {
                    let f = self.frame(s);
                    let d = f.back(self.base.under(p, s.at));
                    let v = tidy(2.0 * d[0].hypot(d[1]), fine * 2.0);
                    let k = v / self.set.size[0].max(self.set.size[1]);
                    if v > 0.0 {
                        if self.set.kind == Kind::Model {
                            to.set.resize(0, self.set.size[0] * k);
                        } else {
                            (to.set.size[0], to.set.size[1]) = (v, v);
                        }
                    }
                }
            }
            (What::Shape(s), Hold::Nub(i)) => {
                let f = self.frame(s);
                let side = [0, 0, 1, 1, 2][i.min(4)];
                let way = unit(f.axes[side]);
                let from = f.back(add(s.at, by(way, self.along(s.at, way, self.nubs()[i] + moved))))[side];
                let v = tidy(from.abs() * if side < 2 || self.set.kind == Kind::Sphere { 2.0 } else { 1.0 }, fine * 2.0).max(0.01);
                to.set.resize(side, v);
                if m.shift && side < 2 {
                    (to.set.size[0], to.set.size[1]) = (v, v);
                }
            }
            (What::Shape(s), Hold::Move) => {
                let far = self.set.size[0].max(self.set.size[1]) / 2.0 / self.unit();
                if let Some(new) = self.front.as_ref().and_then(|f| f.spot(s.seen + moved, far, m.shift)) {
                    // It lies as it lay, on the new place.
                    *s = Spot { right: s.right, ink: new.ink, ..new };
                }
            }
            (What::Shape(s), Hold::Turn) => {
                let c = self.see(s.at);
                let of = |q: Pt| (c.y - q.y).atan2(q.x - c.x);
                let away = dot(self.frame(s).axes[2], self.base.axes()[2]) < 0.0;
                let by = (of(p) - of(start)).to_degrees() * if away != self.base.pose.mirror { -1.0 } else { 1.0 };
                let v = self.set.turn + by;
                let step = if m.shift { 15.0 } else { 0.1 };
                to.set.turn = ((v / step).round() * step + 180.0).rem_euclid(360.0) - 180.0;
            }
            (What::Cut { line: Some((a, b)), .. }, Hold::New | Hold::Nub(_)) => {
                let (held, other) = if matches!(hold, Hold::Nub(0)) { (a, *b) } else { (b, *a) };
                let at = if hold == Hold::New { p } else { *held + moved };
                *held = if m.shift { crate::open::steady(other, at) } else { at };
                to.drawn();
            }
            (What::Cut { line: Some((a, b)), .. }, _) => {
                (*a, *b) = (*a + moved, *b + moved);
                to.drawn();
            }
            (What::Cut { through, n, .. }, _) => {
                // Drawn out or pulled at: along its direction, as far as the hand went.
                let from = if hold == Hold::New { start } else { self.see(*through) };
                let t = self.along(*through, *n, from + moved) - self.along(*through, *n, from);
                *through = add(*through, by(*n, t));
                to.measured();
            }
            _ => {}
        }
        to
    }

    /// Puts the cut where the line is.
    fn drawn(&mut self) {
        let What::Cut { through, n, line: Some((a, b)), ink, .. } = &mut self.what else { return };
        let (a, b) = (*a, *b);
        if a.dist(b) < 0.5 {
            return;
        }
        let [right, up, me] = self.base.axes();
        let d = unit(add(by(right, b.x - a.x), by(up, a.y - b.y)));
        let mut way = unit(cross(me, d));
        let tall = dot(way, up);
        // The upper side is the one above, or the right one if it is nearly upright.
        if tall < -0.05 || tall.abs() <= 0.05 && dot(way, right) < 0.0 {
            way = by(way, -1.0);
        }
        *n = straight(way);
        // As deep in the picture as the model is in the middle of the line, or wherever the line comes over it.
        if let Some(f) = &self.front {
            let hit = [0.5, 0.4, 0.6, 0.3, 0.7, 0.2, 0.8, 0.1, 0.9].iter().map(|t| a.lerp(b, *t)).find_map(|p| Some((p, f.at(p.x.floor() as i32, p.y.floor() as i32)?)));
            if let Some((_, (face, w))) = hit {
                let t = self.base.corners_of(face);
                *through = std::array::from_fn(|i| (0..3).map(|k| w[k] as f64 * t[k][i]).sum());
                *ink = f.ink(face, w);
            }
        }
        *through = self.base.under(a.mid(b), *through);
        self.measured();
    }

    /// Moved by so many pixels.
    pub fn shifted(&self, by: Pt) -> Carve {
        self.dragged(Hold::Move, pt(0.0, 0.0), by, Mods::default())
    }

    /// In words, while it is pulled at.
    pub fn status(&self) -> String {
        let [w, d, h] = self.set.size;
        match &self.what {
            What::Shape(s) => {
                let (lo, _) = super::work::bounds(&self.base);
                let at = by(sub(s.at, lo), self.unit());
                let deep = if self.set.all_through() { "through".to_string() } else { format!("{h:.2}") };
                format!("{w:.2} × {d:.2} × {deep} mm, {:.1}, {:.1}, {:.1} mm from the model's corner", at[0], at[1], at[2])
            }
            What::Cut { n, .. } => {
                let k = (0..3).find(|i| n[*i].abs() == 1.0);
                let up = self.base.up();
                let how = match k {
                    Some(k) if up[k] == 1.0 => "Level cut",
                    Some(_) => "Upright cut",
                    None => "Cut",
                };
                format!("{how} at {:.2} mm", self.set.at)
            }
        }
    }
}
