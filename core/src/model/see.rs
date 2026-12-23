//! A model seen from somewhere, as a picture.
//!
//! First every triangle leaves its number in the places where nothing nearer is; what those
//! places look like is worked out after that, once for each. There are several places to a pixel,
//! so that edges come out smooth.

use super::{solid::{cross, dot, large, sub, unit, Solid}, Up, P3};
use crate::{effect::Stop, light::{Light, V4}, Px};
use rayon::prelude::*;
use std::{ops::Range, sync::LazyLock};

/// Where it is seen from, in degrees, and how it lies in the picture.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Eye {
    /// Round the axis that goes up. 0 is the front.
    pub turn: f32,
    /// From above (90) or from below (-90).
    pub tilt: f32,
    pub roll: f32,
    /// How much of that the lamp goes along with: as much as the whole picture was turned.
    pub lamp: f32,
    /// Left and right change places, after everything else.
    pub mirror: bool,
    pub up: Up,
    pub perspective: bool,
    /// At 1 all of it is in the picture however it is turned.
    pub zoom: f32,
    /// To the right and up, in halves of the picture's shorter side.
    pub shift: (f32, f32),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Style {
    /// Of what has none of its own.
    pub color: Px,
    pub own_colors: bool,
    pub smooth: bool,
    /// In pixels, 0 for none.
    pub outline: f32,
}

/// Ways to look at it that have a name: round, and from above.
pub const VIEWS: [(&str, f32, f32); 7] =
    [("Corner", -45.0, 35.26), ("Front", 0.0, 0.0), ("Back", 180.0, 0.0), ("Left", 90.0, 0.0), ("Right", -90.0, 0.0), ("Top", 0.0, 90.0), ("Bottom", 0.0, -90.0)];

/// What is shown of it: all, or one of its groups.
#[derive(Clone, Debug)]
pub struct Part {
    pub faces: Range<usize>,
    pub(super) centre: P3,
    pub(super) radius: f32,
    /// How wide, deep and high it is.
    pub size: P3,
}

/// What is painted on a triangle at a point of it, told by how much each corner counts, and at which place
/// in the picture that is: as light times how opaque it is.
pub(super) type Coat<'a> = &'a (dyn Fn(usize, [f32; 3], (f64, f64)) -> Option<V4> + Sync);

/// How far away one stands, in its radiuses, where what is near is larger.
pub(super) const FAR: f32 = 4.5;

impl Solid {
    pub fn part(&self, group: Option<usize>) -> Part {
        let faces = group.and_then(|g| self.groups.get(g)).map_or(0..self.faces.len(), |g| g.faces.start as usize..g.faces.end as usize);
        let points = || self.faces[faces.clone()].par_iter().flat_map_iter(|f| f.p).map(|i| self.points[i as usize]);
        let none = ([f32::MAX; 3], [f32::MIN; 3]);
        let (lo, hi) = points().fold(|| none, |(lo, hi), p| (std::array::from_fn(|i| lo[i].min(p[i])), std::array::from_fn(|i| hi[i].max(p[i])))).reduce(|| none, |a, b| (std::array::from_fn(|i| a.0[i].min(b.0[i])), std::array::from_fn(|i| a.1[i].max(b.1[i]))));
        let centre = std::array::from_fn(|i| lo[i] + (hi[i] - lo[i]) / 2.0);
        let far = points().map(|p| dot(sub(p, centre), sub(p, centre))).reduce(|| 0.0, f32::max).sqrt();
        Part { faces, centre, radius: if far > 0.0 { far } else { 1.0 }, size: std::array::from_fn(|i| hi[i] - lo[i]) }
    }
}

impl Eye {
    /// From the file's directions to right, up and towards the one who looks.
    pub(super) fn axes(&self) -> [P3; 3] {
        let ((s, c), (st, ct), (sr, cr)) = (self.turn.to_radians().sin_cos(), self.tilt.to_radians().sin_cos(), self.roll.to_radians().sin_cos());
        let (across, up, near) = ([c, -s, 0.0], [st * s, st * c, ct], [-ct * s, -ct * c, st]);
        let rolled = |a: f32, b: f32| std::array::from_fn(|i| a * across[i] + b * up[i]);
        let right = rolled(cr, -sr);
        let all: [P3; 3] = [if self.mirror { right.map(|v| -v) } else { right }, rolled(sr, cr), near];
        match self.up {
            Up::Z => all,
            // Its y is up, and its z is towards the front.
            Up::Y => all.map(|[x, y, z]| [x, z, -y]),
        }
    }

    /// How far it reaches from its middle, in radiuses: left, up, right, down.
    pub fn span(&self, s: &Solid, part: &Part) -> [f32; 4] {
        let at = Eye { zoom: 1.0, shift: (0.0, 0.0), ..*self }.places(s, part, 2.0, 2.0);
        let none = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        let b = s.faces[part.faces.clone()].par_iter().flat_map_iter(|f| f.p).map(|i| at[i as usize]).fold(|| none, |b, p| [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])]).reduce(|| none, |a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]);
        b.map(|v| v - 1.0)
    }

    /// Makes it as large as fits, in the middle.
    pub fn fit(&mut self, s: &Solid, part: &Part, (w, h): (f32, f32)) {
        let b = self.span(s, part);
        let (wide, high) = ((b[2] - b[0]).max(1e-6), (b[3] - b[1]).max(1e-6));
        let half = w.min(h) / 2.0;
        self.zoom = (0.92 * w / (wide * half)).min(0.92 * h / (high * half)).clamp(0.05, 50.0);
        self.shift = (-(b[0] + b[2]) / 2.0 * self.zoom, (b[1] + b[3]) / 2.0 * self.zoom);
    }

    /// Where each point is in a picture of that size: right, down, and how near in a way that
    /// changes evenly across the picture.
    pub(super) fn places(&self, s: &Solid, part: &Part, w: f32, h: f32) -> Vec<P3> {
        let place = self.placer(part, w, h);
        s.points.par_iter().map(|p| place(*p)).collect()
    }

    pub(super) fn placer(&self, part: &Part, w: f32, h: f32) -> impl Fn(P3) -> P3 + Send + Sync + use<> {
        let (axes, eye, centre) = (self.axes(), *self, part.centre);
        let half = w.min(h) / 2.0;
        let k = 1.0 / part.radius;
        move |p| {
            let d = sub(p, centre).map(|v| v * k);
            let [x, y, z] = [dot(d, axes[0]), dot(d, axes[1]), dot(d, axes[2])];
            let (grow, near) = if eye.perspective { (FAR / (FAR - z).max(0.1), 1.0 / (FAR - z).max(0.1)) } else { (1.0, z) };
            [w / 2.0 + half * (eye.zoom * grow * x + eye.shift.0), h / 2.0 - half * (eye.zoom * grow * y + eye.shift.1), near]
        }
    }
}

/// Between what is stored for a screen and what light adds up in.
static LIGHT: LazyLock<Light> = LazyLock::new(Light::real);

pub(super) fn bright(v: u8) -> f32 {
    LIGHT.one(v)
}

/// Back from light to what is stored.
pub(super) fn dark(v: f32) -> u8 {
    LIGHT.byte(v)
}

/// What there is to know about a pixel to work it out again when only the color there changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seen {
    /// The triangle in its middle, or the nearest to that. `NONE`: there is nothing.
    pub(super) face: u32,
    /// How much of its color comes back as light, and what shines whatever its color is.
    light: u16,
    shine: u16,
}

const NOTHING: Seen = Seen { face: NONE, light: 0, shine: 0 };
const LIT: f32 = 40_000.0;
const SHINE: f32 = 200_000.0;

impl Seen {
    /// The triangle there, if there is one.
    pub(super) fn on(&self) -> Option<usize> {
        (self.face != NONE).then_some(self.face as usize)
    }

    /// The pixel with other colors, these being light.
    pub(super) fn lit(&self, c: [f32; 3]) -> [u8; 3] {
        let (k, s) = (self.light as f32 / LIT, self.shine as f32 / SHINE);
        c.map(|v| dark((v * k + s).min(1.0)))
    }
}

/// The surface without light: its colors as they are, pixel by pixel.
pub(super) struct Bare {
    pub seen: Vec<Seen>,
    /// Without what is painted on it. Where less than a whole pixel of it is seen the alpha says so.
    pub own: Vec<Px>,
    /// With it, and all there wherever anything is.
    pub all: Vec<Px>,
}

const NONE: u32 = u32::MAX;
/// The cosines of 20 and 45 degrees: where the surface turns by more than that a line begins, and
/// is all there. A rounded edge gets a faint one.
const SHARP: (f32, f32) = (0.94, 0.707);
/// Rows of pixels that are worked on together, and how many places these have at most: one more
/// such piece of memory is needed for each of the processor's threads.
const ROWS: usize = 32;
const PLACES: usize = 1 << 20;

struct Scene<'a> {
    s: &'a Solid,
    eye: &'a Eye,
    style: &'a Style,
    paint: Option<Coat<'a>>,
    /// As the lamp sees them.
    axes: [P3; 3],
    at: Vec<P3>,
    colors: Vec<[f32; 3]>,
    /// For each look, whether its triangles only hide what is behind them. Empty: none do.
    hidden: Vec<bool>,
    /// The picture's shorter side, in places.
    side: f32,
}

/// Draws it on nothing. `fine` by `fine` places are looked at for each pixel.
pub fn draw(s: &Solid, part: &Part, eye: &Eye, style: &Style, size: (u32, u32), fine: u32, stop: &Stop) -> Option<Vec<Px>> {
    Some(draw_all(s, part, eye, style, None, size, (fine, false), None, stop)?.0)
}

/// The same with what is painted on it, and if asked for also its colors without light.
#[allow(clippy::too_many_arguments)]
/// `only`: of the triangles, only those of that color show. The others hide what lies behind them,
/// and show nothing themselves.
pub(super) fn draw_all(s: &Solid, part: &Part, eye: &Eye, style: &Style, paint: Option<Coat>, (w, h): (u32, u32), (fine, bare): (u32, bool), only: Option<Px>, stop: &Stop) -> Option<(Vec<Px>, Option<Bare>)> {
    let (w, h, fine) = (w as usize, h as usize, fine.max(1) as usize);
    let (wide, high) = (w * fine, h * fine);
    let scene = Scene {
        s,
        eye,
        style,
        paint,
        axes: Eye { roll: eye.roll - eye.lamp, mirror: false, ..*eye }.axes(),
        side: wide.min(high) as f32,
        at: eye.places(s, part, wide as f32, high as f32),
        colors: s.looks.iter().map(|l| l.color.filter(|_| style.own_colors).unwrap_or(style.color)).map(|c| [bright(c[0]), bright(c[1]), bright(c[2])]).collect(),
        hidden: only.map_or(vec![], |c| (0..s.looks.len()).map(|i| s.tone(i) != c).collect()),
    };
    if stop.on() {
        return None;
    }
    // Lines reach over into the rows beside.
    let line = style.outline * fine as f32 / 2.0;
    let over = if line > 0.0 { line.ceil() as usize + 1 } else { 0 };
    let band = (PLACES / (wide * fine).max(1)).clamp(4, ROWS);
    let (rows, n) = (band * fine, h.div_ceil(band));
    let first = part.faces.start;
    let parts: Vec<Vec<Vec<u32>>> = s.faces[part.faces.clone()].par_chunks(1 << 14).enumerate().map(|(c, faces)| {
        let mut out = vec![vec![]; n];
        for (i, f) in faces.iter().enumerate() {
            let [a, b, c_] = f.p.map(|i| scene.at[i as usize]);
            let (y0, y1) = (a[1].min(b[1]).min(c_[1]), a[1].max(b[1]).max(c_[1]));
            let (x0, x1) = (a[0].min(b[0]).min(c_[0]), a[0].max(b[0]).max(c_[0]));
            // Between two places: many faces of a large model are.
            let between = |lo: f32, hi: f32| (lo - 0.5).ceil() > (hi - 0.5).floor();
            if x1 < 0.0 || x0 > wide as f32 || y1 < -(over as f32) || y0 > (high + over) as f32 || between(x0, x1) || between(y0, y1) {
                continue;
            }
            let from = ((y0 - over as f32).max(0.0) as usize / rows).min(n - 1);
            let to = ((y1 + over as f32).max(0.0) as usize / rows).min(n - 1);
            (from..=to).for_each(|k| out[k].push((first + (c << 14) + i) as u32));
        }
        out
    }).collect();
    if stop.on() {
        return None;
    }
    let mut out = vec![[0u8; 4]; w * h];
    let bares: Vec<Vec<(Seen, Px, Px)>> = out.par_chunks_mut(w * band).enumerate().map(|(k, out)| {
        let mut to = if bare { vec![(NOTHING, [0; 4], [0; 4]); out.len()] } else { vec![] };
        if !stop.on() {
            scene.band(k * rows, parts.iter().flat_map(|p| p[k].iter().copied()), out, &mut to, w, fine, over, line);
        }
        to
    }).collect();
    if stop.on() {
        return None;
    }
    let bare = bare.then(|| {
        let (mut seen, (mut own, mut all)) = (vec![], (vec![], vec![]));
        rayon::join(
            || seen = bares.par_iter().flat_map_iter(|b| b.iter().map(|b| b.0)).collect(),
            || rayon::join(|| own = bares.par_iter().flat_map_iter(|b| b.iter().map(|b| b.1)).collect(), || all = bares.par_iter().flat_map_iter(|b| b.iter().map(|b| b.2)).collect()),
        );
        Bare { seen, own, all }
    });
    Some((out, bare))
}

/// What the places of one pixel add up to.
#[derive(Clone, Copy, Default)]
struct Sum {
    /// Places of it, with the lines that reach out over its edge and without them.
    n: usize,
    on: usize,
    lit: [f32; 3],
    own: [f32; 3],
    all: [f32; 3],
    light: f32,
    shine: f32,
}

impl Scene<'_> {
    /// Rows of pixels that begin at the place `top`.
    #[allow(clippy::too_many_arguments)]
    fn band(&self, top: usize, faces: impl Iterator<Item = u32>, out: &mut [Px], bare: &mut [(Seen, Px, Px)], w: usize, fine: usize, over: usize, line: f32) {
        let wide = w * fine;
        let rows = out.len() / w * fine;
        let high = rows + 2 * over;
        // The rows above and below belong to the neighbours, but their lines reach in here.
        let y0 = top as f64 - over as f64;
        let mut who = vec![(f32::MIN, NONE); wide * high];
        for f in faces {
            self.mark(f, &mut who, wide, high, y0);
        }
        if who.iter().all(|w| w.1 == NONE) {
            return;
        }
        self.close(&mut who, wide, high);
        // What is nearest is known: where that is a triangle that doesn't show, there is nothing.
        if !self.hidden.is_empty() {
            who.iter_mut().filter(|w| w.1 != NONE && self.hidden[self.s.faces[w.1 as usize].look as usize]).for_each(|w| *w = (f32::MIN, NONE));
            if who.iter().all(|w| w.1 == NONE) {
                return;
            }
        }
        let lined = over > 0;
        let place = |i: usize| ((i % wide) as f64 + 0.5, (i / wide) as f64 + 0.5 + y0);
        let mut dirs = vec![[0f32; 3]; if lined { wide * high } else { 0 }];
        for (n, (i, (_, f))) in dirs.iter_mut().zip(who.iter().enumerate()).filter(|(_, w)| w.1.1 != NONE) {
            let (x, y) = place(i);
            *n = self.faces_to(*f, self.weights(*f, x, y));
        }
        let dark = if lined { self.lines(&who, &dirs, wide, high, line, fine) } else { vec![] };
        // Nearest the middle of a pixel first.
        let mut order: Vec<usize> = (0..fine * fine).collect();
        order.sort_by_key(|i| [i % fine, i / fine].map(|v| (2 * v as i32 + 1 - fine as i32).pow(2)).iter().sum::<i32>());
        for (i, o) in out.iter_mut().enumerate() {
            let first = (i / w * fine + over) * wide + i % w * fine;
            let (mut sum, mut middle) = (Sum::default(), NONE);
            for j in order.iter().map(|k| first + k / fine * wide + k % fine) {
                let ink = if lined { dark[j] } else { 0.0 };
                let f = who[j].1;
                if f == NONE {
                    sum.n += (ink > 0.5) as usize;
                    continue;
                }
                middle = if middle == NONE { f } else { middle };
                let (x, y) = place(j);
                let t = self.weights(f, x, y);
                let n = if lined { dirs[j] } else { self.faces_to(f, t) };
                let own = self.own(f, t);
                let all = self.painted(f, t, own, place(j));
                let (k, shine) = light(n);
                let (k, shine) = (k * (1.0 - ink), shine * (1.0 - ink));
                (sum.n, sum.on) = (sum.n + 1, sum.on + 1);
                (0..3).for_each(|i| sum.lit[i] += all[i] * k + shine);
                if !bare.is_empty() {
                    (0..3).for_each(|i| (sum.own[i], sum.all[i]) = (sum.own[i] + own[i], sum.all[i] + all[i]));
                    (sum.light, sum.shine) = (sum.light + k, sum.shine + shine);
                }
            }
            if sum.n > 0 {
                let part = 1.0 / sum.n as f32;
                let a = ((sum.n * 255 + fine * fine / 2) / (fine * fine)) as u8;
                let px = |c: [f32; 3], n: usize, a: u8| {
                    let c = c.map(|v| LIGHT.byte((v / n as f32).min(1.0)));
                    [c[0], c[1], c[2], a]
                };
                *o = px(sum.lit, sum.n, a);
                if let Some(b) = bare.get_mut(i).filter(|_| middle != NONE) {
                    *b = (Seen { face: middle, light: (sum.light * part * LIT) as u16, shine: (sum.shine * part * SHINE) as u16 }, px(sum.own, sum.on, a), px(sum.all, sum.on, 255));
                }
            }
        }
    }

    fn mark(&self, f: u32, who: &mut [(f32, u32)], wide: usize, high: usize, y0: f64) {
        let face = &self.s.faces[f as usize];
        let [a, mut b, mut c] = face.p.map(|i| self.at[i as usize]).map(|p| [p[0] as f64, p[1] as f64 - y0, p[2] as f64]);
        let mut area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        if area < 0.0 {
            (b, c, area) = (c, b, -area);
        }
        if area < 1e-12 {
            return;
        }
        let lo = |k: usize| ((a[k].min(b[k]).min(c[k]) - 0.5).ceil()).max(0.0) as usize;
        let hi = |k: usize, n: usize| ((a[k].max(b[k]).max(c[k]) - 0.5).floor()).min(n as f64 - 1.0);
        let (x0, x1, r0, r1) = (lo(0), hi(0, wide), lo(1), hi(1, high));
        if x1 < x0 as f64 || r1 < r0 as f64 {
            return;
        }
        let (x1, r1) = (x1 as usize, r1 as usize);
        // How far on the inner side of each edge, as a part of the whole; the three add up to 1.
        let edge = |p: [f64; 3], q: [f64; 3]| {
            let (dx, dy) = (-(q[1] - p[1]) / area, (q[0] - p[0]) / area);
            let at = (x0 as f64 + 0.5 - p[0]) * dx + (r0 as f64 + 0.5 - p[1]) * dy;
            (at, dx, dy)
        };
        let (ea, eb, ec) = (edge(b, c), edge(c, a), edge(a, b));
        let near = |p: [f64; 3], q: [f64; 3], r: [f64; 3], k: fn(&(f64, f64, f64)) -> f64| k(&ea) * p[2] + k(&eb) * q[2] + k(&ec) * r[2];
        let (z, zx, zy) = (near(a, b, c, |e| e.0), near(a, b, c, |e| e.1), near(a, b, c, |e| e.2));
        let look = &self.s.looks[face.look as usize];
        let holes = look.skin.as_ref().filter(|k| k.holes && self.style.own_colors && !self.s.uv.is_empty());
        for r in r0..=r1 {
            let d = (r - r0) as f64;
            // From where to where this row is inside, without trying every place.
            let (mut from, mut to) = (0f64, (x1 - x0) as f64);
            for (at, dx, dy) in [ea, eb, ec] {
                let v = at + d * dy;
                if dx > 0.0 {
                    from = from.max((-v / dx - 1e-9).ceil());
                } else if dx < 0.0 {
                    to = to.min((v / -dx + 1e-9).floor());
                } else if v < 0.0 {
                    to = -1.0;
                }
            }
            if to < from {
                continue;
            }
            let row = &mut who[r * wide..][x0 + from as usize..=x0 + to as usize];
            let (z, zx) = (z + d * zy + from * zx, zx);
            for (i, w) in row.iter_mut().enumerate() {
                let z = (z + i as f64 * zx) as f32;
                if z > w.0 {
                    if let Some(k) = holes {
                        let t = self.weights(f, (x0 + from as usize + i) as f64 + 0.5, r as f64 + 0.5 + y0);
                        let uv = self.s.uv[f as usize];
                        let at = |j: usize| (0..3).map(|i| t[i] * uv[i][j]).sum::<f32>();
                        if k.at(at(0), at(1), 0.0)[3] < 128 {
                            continue;
                        }
                    }
                    *w = (z, f);
                }
            }
        }
    }

    /// Faces that should meet often don't quite, and through the crack one place of what is behind
    /// shows. It gets what is on both sides of it.
    fn close(&self, who: &mut [(f32, u32)], wide: usize, high: usize) {
        let gap = 0.012 + 4.0 * self.step();
        for i in 0..who.len() {
            let (x, y) = (i % wide, i / wide);
            let between = |a: usize, b: usize| {
                let (a, b) = (who[a], who[b]);
                // Nothing first: how deep that lies is a number that takes a processor very long.
                if a.1 == NONE || b.1 == NONE {
                    return false;
                }
                let (p, q) = (self.deep(a.0), self.deep(b.0));
                (p - q).abs() < gap && (who[i].1 == NONE || p.min(q) > self.deep(who[i].0) + gap)
            };
            if x > 0 && x + 1 < wide && between(i - 1, i + 1) {
                who[i] = who[i - 1];
            } else if y > 0 && y + 1 < high && between(i - wide, i + wide) {
                who[i] = who[i - wide];
            }
        }
    }

    /// What one place to the side is, in radiuses.
    fn step(&self) -> f32 {
        2.0 / (self.eye.zoom * self.side)
    }

    /// How near, in radiuses.
    fn deep(&self, z: f32) -> f32 {
        if self.eye.perspective { FAR - 1.0 / z } else { z }
    }

    /// How much each corner of a face counts at a place in it.
    fn weights(&self, f: u32, x: f64, y: f64) -> [f32; 3] {
        weights(self.s.faces[f as usize].p.map(|i| self.at[i as usize]), self.eye.perspective, x, y)
    }

    /// Which way the surface faces there, from where one looks.
    fn faces_to(&self, f: u32, t: [f32; 3]) -> P3 {
        let (s, i) = (self.s, f as usize);
        let seen = |n: P3| [dot(n, self.axes[0]), dot(n, self.axes[1]), dot(n, self.axes[2])];
        let flat = || {
            let [a, b, c] = s.faces[i].p.map(|i| s.points[i as usize]);
            unit(cross(sub(b, a), sub(c, a)))
        };
        let n = seen(if self.style.smooth {
            let c = s.corners[i].map(large);
            unit(std::array::from_fn(|k| t[0] * c[0][k] + t[1] * c[1][k] + t[2] * c[2][k]))
        } else {
            flat()
        });
        // Both sides of a surface look the same: files don't agree on which is the outer one.
        if n[2] < 0.0 && (!self.style.smooth || seen(flat())[2] * n[2] > 0.0 || n[2] < -0.3) { n.map(|v| -v) } else { n }
    }

    /// The color it came with, or was given as a whole.
    fn own(&self, f: u32, t: [f32; 3]) -> [f32; 3] {
        let (s, i) = (self.s, f as usize);
        let face = &s.faces[i];
        let c = self.colors[face.look as usize];
        if !self.style.own_colors {
            return c;
        }
        // How many pixels of a picture that lies over it come to one place here.
        s.own(i, t, c, |skin, uv| {
            let [a, b, d] = face.p.map(|i| self.at[i as usize]);
            let here = ((b[0] - a[0]) * (d[1] - a[1]) - (b[1] - a[1]) * (d[0] - a[0])).abs().max(1e-6);
            0.5 * (skin.places(uv) / here).max(1.0).log2()
        })
    }

    /// What is painted there, over that.
    fn painted(&self, f: u32, t: [f32; 3], own: [f32; 3], place: (f64, f64)) -> [f32; 3] {
        match self.paint.and_then(|p| p(f as usize, t, place)) {
            Some(V4(c)) => std::array::from_fn(|i| own[i] * (1.0 - c[3]) + c[i]),
            None => own,
        }
    }

    /// How dark a line is at each place: round the model, and where it goes over an edge.
    fn lines(&self, who: &[(f32, u32)], dirs: &[P3], wide: usize, high: usize, line: f32, fine: usize) -> Vec<f32> {
        let mut dark = vec![0f32; wide * high];
        let step = self.step();
        // Over a whole pixel, so that a narrow rounding counts as an edge all along, not here and there.
        let sharp = |i: usize, j: usize| {
            if who[i].1 == NONE || who[j].1 == NONE || who[i].1 == who[j].1 {
                return 0.0;
            }
            let k = ((SHARP.0 - dot(dirs[i], dirs[j])) / (SHARP.0 - SHARP.1)).clamp(0.0, 1.0);
            k * k * (3.0 - 2.0 * k)
        };
        let apart = |i: usize, j: usize, k: usize| {
            let (a, b) = (who[i], who[j]);
            if a.1 == NONE || b.1 == NONE {
                return a.1 != b.1;
            }
            if a.1 == b.1 {
                return false;
            }
            let (n, m) = (dirs[i], dirs[j]);
            // Further apart than the surface itself goes back there.
            let gap = (self.deep(a.0) - self.deep(b.0)).abs();
            let slope = (n[k] / n[2].abs().max(0.05)).abs().max((m[k] / m[2].abs().max(0.05)).abs());
            gap > 0.012 + 2.0 * step * (1.0 + slope)
        };
        let r = line.ceil() as i32;
        let round: Vec<(i32, i32)> = (-r..=r).flat_map(|y| (-r..=r).map(move |x| (x, y))).filter(|(x, y)| ((x * x + y * y) as f32) <= line * line).collect();
        for y in 0..high {
            for x in 0..wide {
                let i = y * wide + x;
                let ink = if x + 1 < wide && apart(i, i + 1, 0) || y + 1 < high && apart(i, i + wide, 1) {
                    1.0
                } else {
                    // Twice, the second time from one further on each side: where parts don't quite
                    // meet there are walls between them that are a single place wide.
                    let over = |at: usize, n: usize, step: usize| {
                        let a = at.saturating_sub(fine / 2);
                        let b = (a + fine).min(n - 1);
                        let pair = |a: usize, b: usize| sharp(i + a * step - at * step, i + b * step - at * step);
                        let k = pair(a, b);
                        if k > 0.02 { k.min(pair(a.saturating_sub(1), (b + 1).min(n - 1))) } else { k }
                    };
                    over(x, wide, 1).max(over(y, high, wide))
                };
                if ink > 0.02 {
                    for (dx, dy) in &round {
                        let (x, y) = (x as i32 + dx, y as i32 + dy);
                        if x >= 0 && y >= 0 && x < wide as i32 && y < high as i32 {
                            let to = &mut dark[y as usize * wide + x as usize];
                            *to = to.max(ink);
                        }
                    }
                }
            }
        }
        dark
    }
}

/// How much each corner of a triangle counts at a place in the picture, where its corners are `p`.
pub(super) fn weights(p: [P3; 3], perspective: bool, x: f64, y: f64) -> [f32; 3] {
    let [a, b, c] = p.map(|p| p.map(|v| v as f64));
    let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
    if area == 0.0 {
        return [1.0, 0.0, 0.0];
    }
    let part = |p: [f64; 3], q: [f64; 3]| ((q[0] - p[0]) * (y - p[1]) - (q[1] - p[1]) * (x - p[0])) / area;
    let mut w = [part(b, c), part(c, a), part(a, b)].map(|v| v.clamp(0.0, 1.0));
    if perspective {
        // What is near counts for more of what lies between.
        w = [w[0] * a[2], w[1] * b[2], w[2] * c[2]];
    }
    let sum = w[0] + w[1] + w[2];
    w.map(|v| (v / sum) as f32)
}

/// One lamp over the left shoulder, a weaker one from the right, some light from everywhere and
/// more of it from above, and a shine, which is what shows the shape of something black. What comes
/// back of a color, and what does so from any.
fn light(n: P3) -> (f32, f32) {
    const KEY: P3 = [-0.352, 0.553, 0.755];
    const SIDE: P3 = [0.808, 0.115, 0.577];
    const HALF: P3 = [-0.188, 0.295, 0.937];
    let k = 0.15 + 0.09 * n[1] + 0.72 * dot(n, KEY).max(0.0) + 0.16 * dot(n, SIDE).max(0.0);
    let shine = 0.07 * dot(n, HALF).max(0.0).powi(22) + 0.06 * (1.0 - n[2].clamp(0.0, 1.0)).powi(3);
    (k.max(0.02), shine)
}
