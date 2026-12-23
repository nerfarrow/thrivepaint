//! Distort: each pixel is taken from another place. Nearly all of it goes by real light and, where
//! the picture gets smaller, by the average of as many places as it takes.

use crate::{
    effect::{towards, Center, Stop},
    adjust::Subject,
    geom::{pt, Pt, Rect},
    light::{Light, V4},
    noise::{self, high, low},
    raster::Raster,
    smear::{Edge, Wide},
    transform::{weight, Sampling},
    Px,
};
use rayon::prelude::*;
use std::f64::consts::{FRAC_2_PI, FRAC_PI_2, PI, TAU};

/// How the pixels of a cell become one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shrink {
    /// All round its middle, less the farther off.
    Anisotropic,
    FineBicubic,
    /// All of them as much.
    Multisample,
    /// The sixteen or four at its middle, or only one.
    Bicubic,
    Bilinear,
    Nearest,
}

impl Shrink {
    pub const ALL: [Shrink; 6] = [Shrink::Anisotropic, Shrink::FineBicubic, Shrink::Multisample, Shrink::Bicubic, Shrink::Bilinear, Shrink::Nearest];

    pub fn label(self) -> &'static str {
        match self {
            Shrink::Anisotropic => "Anisotropic",
            Shrink::FineBicubic => "Bicubic (High Quality)",
            Shrink::Multisample => "Multisample Bilinear",
            Shrink::Bicubic => "Bicubic",
            Shrink::Bilinear => "Bilinear",
            Shrink::Nearest => "Nearest Neighbor",
        }
    }

    /// Which pixels from the cell's first one on have a say, and how much.
    fn weights(self, size: i32) -> (i32, Vec<f32>) {
        let n = size as f64;
        let of = |far: f64, f: &dyn Fn(f64) -> f64| {
            let (from, to) = ((n / 2.0 - far).floor() as i32, (n / 2.0 + far).ceil() as i32);
            (from, (from..to).map(|i| f(i as f64 + 0.5 - n / 2.0) as f32).collect())
        };
        match self {
            Shrink::Anisotropic => of(n, &|d| (1.0 - d.abs() / n).max(0.0)),
            Shrink::FineBicubic => of(2.0 * n, &|d| weight(Sampling::Bicubic, d / n)),
            Shrink::Multisample => (0, vec![1.0; size as usize]),
            Shrink::Bicubic => of(2.0, &|d| weight(Sampling::Bicubic, d)),
            Shrink::Bilinear => of(1.0, &|d| (1.0 - d.abs()).max(0.0)),
            Shrink::Nearest => (size / 2, vec![1.0]),
        }
    }
}

/// Where the waves run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pattern {
    Linear,
    Radial,
    Tangential,
    Angular,
    Spiral,
    SquareRings,
    DiamondRings,
    FromEdge,
}

impl Pattern {
    pub const ALL: [Pattern; 8] = [Pattern::Linear, Pattern::Radial, Pattern::Tangential, Pattern::Angular, Pattern::Spiral, Pattern::SquareRings, Pattern::DiamondRings, Pattern::FromEdge];

    pub fn label(self) -> &'static str {
        match self {
            Pattern::Linear => "Linear",
            Pattern::Radial => "Radial",
            Pattern::Tangential => "Tangential",
            Pattern::Angular => "Angular",
            Pattern::Spiral => "Spiral",
            Pattern::SquareRings => "Square Rings",
            Pattern::DiamondRings => "Diamond Rings",
            Pattern::FromEdge => "From Edge",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waveform {
    Sine,
    Triangle,
    Square,
    Sawtooth,
    Circles,
    Steps,
}

impl Waveform {
    pub const ALL: [Waveform; 6] = [Waveform::Sine, Waveform::Triangle, Waveform::Square, Waveform::Sawtooth, Waveform::Circles, Waveform::Steps];

    pub fn label(self) -> &'static str {
        match self {
            Waveform::Sine => "Sine",
            Waveform::Triangle => "Triangle",
            Waveform::Square => "Square",
            Waveform::Sawtooth => "Sawtooth",
            Waveform::Circles => "Half Circles",
            Waveform::Steps => "Steps",
        }
    }

    /// From -1 to 1 and back once while `t` goes one farther.
    fn at(self, t: f64) -> f64 {
        let up = t - t.floor();
        match self {
            Waveform::Sine => (TAU * t).sin(),
            Waveform::Triangle => 1.0 - 4.0 * ((up + 0.25).fract() - 0.5).abs(),
            Waveform::Square => if up < 0.5 { 1.0 } else { -1.0 },
            Waveform::Sawtooth => 2.0 * (up + 0.5).fract() - 1.0,
            Waveform::Circles => {
                let off = 2.0 * (up * 2.0).fract() - 1.0;
                (1.0 - off * off).max(0.0).sqrt() * if up < 0.5 { 1.0 } else { -1.0 }
            }
            // A sine of nine heights.
            Waveform::Steps => (4.0 * (TAU * t).sin()).round() / 4.0,
        }
    }
}

/// Amplitude and wavelength are parts in a hundred of the shorter side of what is selected.
#[derive(Clone, Debug, PartialEq)]
pub struct Waves {
    pub pattern: Pattern,
    pub form: Waveform,
    pub amplitude: f32,
    pub length: f32,
    pub lobes: f32,
    pub damping: f32,
    pub angle: f32,
    pub phase: f32,
    pub center: Center,
    pub edge: Edge,
}

/// So many places one way at most become one pixel.
const MOST: f64 = 16.0;
/// How often the picture is there at half the size of the one before.
const LEVELS: usize = 5;

/// How many places to look at for a pixel that comes from so far apart.
#[inline(always)]
fn places(far: f64) -> f64 {
    if far < 1.4 { 1.0 } else { (far + 0.6).floor().min(MOST) }
}

/// What `moved` has to be ready for: that the picture shrinks both ways at once, so much that smaller
/// ones of it are of use; and that there are breaks, with places next to each other from far apart.
#[derive(Clone, Copy, Default)]
struct Way {
    deep: bool,
    breaks: bool,
}

/// Where a distortion takes each pixel from. card.wgsl's `bend` says the same for the graphics card.
#[derive(Clone, Copy)]
pub(crate) enum Bend {
    Bulge { c: Pt, r: f64, b: f64 },
    Twist { c: Pt, r: f64, a: f64 },
    Spherize { c: Pt, r: f64, a: f64 },
    Polar { c: Pt, r: f64, a: f64 },
    Mirrors { c: Pt, d: Pt, size: f64, k: f64 },
    Waves { c: Pt, d: Pt, high: f64, long: f64, lobes: f64, damping: f64, phase: f64, r: f64, form: Waveform, pattern: Pattern, edges: [f64; 4] },
    Dents { c: Pt, d: Pt, cell: f64, far: f64, rounds: usize, swing: f32, less: f32, seed: u32 },
}

impl Bend {
    #[inline]
    pub(crate) fn at(&self, p: Pt) -> Pt {
        match *self {
            Bend::Bulge { c, r, b } => {
                let (x, y) = (p.x - c.x, p.y - c.y);
                let t = 1.0 - x.hypot(y) / r;
                if t <= 0.0 {
                    return p;
                }
                let k = 1.0 - b * t * t;
                pt(c.x + x * k, c.y + y * k)
            }
            Bend::Twist { c, r, a } => {
                let (x, y) = (p.x - c.x, p.y - c.y);
                let t = 1.0 - x.hypot(y) / r;
                if t <= 0.0 {
                    return p;
                }
                let (sin, cos) = (-a * t * t * t).sin_cos();
                pt(c.x + x * cos - y * sin, c.y + x * sin + y * cos)
            }
            Bend::Spherize { c, r, a } => {
                let (x, y) = (p.x - c.x, p.y - c.y);
                let d = x.hypot(y) / r;
                if d >= 1.0 || d < 1e-9 {
                    return p;
                }
                let to = if a > 0.0 { FRAC_2_PI * d.asin() } else { (FRAC_PI_2 * d).sin() };
                let k = 1.0 + a.abs() * (to / d - 1.0);
                pt(c.x + x * k, c.y + y * k)
            }
            Bend::Polar { c, r, a } => {
                let (x, y) = (p.x - c.x, p.y - c.y);
                let k = 1.0 - a + a * r * r / (x * x + y * y).max(1e-9);
                pt(c.x + x * k, c.y + y * k)
            }
            Bend::Mirrors { c, d, size, k } => {
                let bend = |s: f64| s + k * (PI * s / size).tan();
                let (x, y) = (p.x - c.x, p.y - c.y);
                let (s, t) = (bend(x * d.x + y * d.y), bend(y * d.x - x * d.y));
                pt(c.x + s * d.x - t * d.y, c.y + s * d.y + t * d.x)
            }
            Bend::Waves { c, d, high, long, lobes, damping, phase, r, form, pattern, edges } => {
                let wave = |t: f64| high * form.at(t + phase);
                let soft = |far: f64| (-damping * far / r).exp();
                let (x, y) = (p.x - c.x, p.y - c.y);
                // In axes turned by the angle.
                let (s, t) = (x * d.x + y * d.y, y * d.x - x * d.y);
                let back = |s: f64, t: f64| pt(c.x + s * d.x - t * d.y, c.y + s * d.y + t * d.x);
                let far = s.hypot(t);
                let out = |by: f64| if far < 1e-9 { back(s, t) } else { back(s * (1.0 + by / far), t * (1.0 + by / far)) };
                match pattern {
                    Pattern::Linear => back(s, t + wave(s / long)),
                    Pattern::Radial => out(wave(far / long) * soft(far)),
                    Pattern::Tangential => {
                        let by = if far < 1e-9 { 0.0 } else { wave(far / long) * soft(far) / far };
                        back(s - t * by, t + s * by)
                    }
                    Pattern::Angular => out(wave(lobes * t.atan2(s))),
                    Pattern::Spiral => out(wave(lobes * t.atan2(s) + far / long) * soft(far)),
                    Pattern::SquareRings => {
                        let far = s.abs().max(t.abs());
                        let by = wave(far / long) * soft(far);
                        if s.abs() > t.abs() { back(s + by * s.signum(), t) } else { back(s, t + by * t.signum()) }
                    }
                    Pattern::DiamondRings => {
                        let far = (s.abs() + t.abs()) * std::f64::consts::FRAC_1_SQRT_2;
                        let by = wave(far / long) * soft(far) * std::f64::consts::FRAC_1_SQRT_2;
                        back(s + by * s.signum(), t + by * t.signum())
                    }
                    Pattern::FromEdge => {
                        let d = [p.x - edges[0], p.y - edges[1], edges[2] - p.x, edges[3] - p.y];
                        let n = (1..4).fold(0, |n, i| if d[i] < d[n] { i } else { n });
                        let by = wave(d[n] / long) * soft(d[n]);
                        [pt(p.x + by, p.y), pt(p.x, p.y + by), pt(p.x - by, p.y), pt(p.x, p.y - by)][n]
                    }
                }
            }
            Bend::Dents { c, d, cell, far, rounds, swing, less, seed } => {
                let (x, y) = (p.x - c.x, p.y - c.y);
                let (s, t) = ((x * d.x + y * d.y) / cell, (y * d.x - x * d.y) / cell);
                let mut a = 0.0;
                let (mut k, mut fine) = (swing, 1.0);
                for n in 0..rounds as u64 {
                    a += k * noise::at((seed as u64) << 8 | n, s * fine + 0.37, t * fine + 0.71);
                    (k, fine) = (k * less, fine * 2.0);
                }
                let (sin, cos) = (a as f64).sin_cos();
                let (s, t) = (-far * sin, far * cos);
                pt(p.x + s * d.x - t * d.y, p.y + s * d.y + t * d.x)
            }
        }
    }
}

impl Subject {
    /// Half the shorter side of what is selected: what most of these are measured by.
    pub(crate) fn half(&self) -> f64 {
        self.area.w().min(self.area.h()) as f64 / 2.0
    }

    /// So far round a place, for `moved`.
    fn round(&self, c: Pt, far: f64) -> Rect {
        let far = far.min(1e6);
        Rect::around([pt(c.x - far, c.y - far), pt(c.x + far, c.y + far)])
    }

    /// Every pixel from where `bend` says it comes from, which is never outside of `reach`.
    fn moved(&self, stop: &Stop, edge: Edge, reach: Rect, Way { deep, breaks }: Way, bend: Bend) -> Raster {
        let light = Light::real();
        let levels = if deep { LEVELS } else { 0 };
        #[cfg(feature = "gpu")]
        match crate::card::moved(self, stop, edge, reach.grow(2), levels, breaks, &bend) {
            Ok(v) => return self.laid(stop, &v),
            Err(crate::card::Not::Stopped) => return self.px.clone(),
            Err(crate::card::Not::Here) => {}
        }
        let map = |p: Pt| bend.at(p);
        let from = Wide::read(&self.px, reach.grow(2), &light, edge).with_smaller(levels);
        self.tiles(stop, |r| {
            let corners = |y: i32| -> Vec<Pt> { (r.x0..=r.x1).map(|x| map(pt(x as f64, y as f64))).collect() };
            let mut out = self.part(r);
            let mut up = corners(r.y0);
            for (y, row) in (r.y0..).zip(out.chunks_mut(r.w() as usize)) {
                let low = corners(y + 1);
                for (i, p) in row.iter_mut().enumerate() {
                    let (a, b, c, d) = (up[i], up[i + 1], low[i], low[i + 1]);
                    let (x, y) = ((r.x0 + i as i32) as f64, y as f64);
                    let (across, down) = (a.dist(b).max(c.dist(d)), a.dist(c).max(b.dist(d)));
                    let long = across.max(down);
                    let middle = pt((a.x + b.x + c.x + d.x) / 4.0, (a.y + b.y + c.y + d.y) / 4.0);
                    if long < 1.4 {
                        // What stays where it is stays as it is.
                        if (middle.x - x - 0.5).abs() > 1e-9 || (middle.y - y - 0.5).abs() > 1e-9 {
                            *p = light.store(from.look(middle.x, middle.y));
                        }
                        continue;
                    }
                    // Next to a break the corners don't say what lies between them.
                    if breaks && long > 4.0 && map(pt(x + 0.5, y + 0.5)).dist(middle) > 0.2 * long {
                        let sum = (0..16).fold(V4::default(), |sum, i| {
                            let q = map(pt(x + ((i % 4) as f64 + 0.5) / 4.0, y + ((i / 4) as f64 + 0.5) / 4.0));
                            sum + from.look(q.x, q.y)
                        });
                        *p = light.store(sum * (1.0 / 16.0));
                        continue;
                    }
                    let (mut level, mut size) = (0, 1.0);
                    // The other way it is only so far, if one lies aslant to the other.
                    let (s, t) = (pt(b.x - a.x + d.x - c.x, b.y - a.y + d.y - c.y), pt(c.x - a.x + d.x - b.x, c.y - a.y + d.y - b.y));
                    let thin = (s.x * t.y - s.y * t.x).abs() / (4.0 * long);
                    while level < levels && thin >= 4.0 * size {
                        (level, size) = (level + 1, size * 2.0);
                    }
                    let most = if deep && level == levels { 4.0 } else { MOST };
                    let of = |far: f64| if far < long { places(thin / size).max(places(far / size).min(2.0)) } else { places(far / size) }.min(most);
                    let (n, m) = (of(across), of(down));
                    let mut sum = V4::default();
                    for j in 0..m as i32 {
                        let v = (j as f64 + 0.5) / m;
                        let (s, t) = (pt(a.x + (c.x - a.x) * v, a.y + (c.y - a.y) * v), pt(b.x + (d.x - b.x) * v, b.y + (d.y - b.y) * v));
                        let step = pt((t.x - s.x) / n, (t.y - s.y) / n);
                        for i in 0..n as i32 {
                            let u = i as f64 + 0.5;
                            sum = sum + from.look_at(level, s.x + step.x * u, s.y + step.y * u);
                        }
                    }
                    *p = light.store(sum * (1.0 / (n * m)) as f32);
                }
                up = low;
            }
            out
        })
    }

    pub(crate) fn bulge(&self, stop: &Stop, amount: f32, center: Center, edge: Edge) -> Raster {
        let (c, r, b) = (self.center(center), self.half(), amount as f64);
        self.moved(stop, edge, self.round(c, r).or(self.area), Way::default(), Bend::Bulge { c, r, b })
    }

    pub(crate) fn twist(&self, stop: &Stop, amount: f32, size: f32, center: Center) -> Raster {
        let (c, r) = (self.center(center), self.half() * size as f64);
        let a = amount as f64 * amount.abs() as f64 / 100.0;
        self.moved(stop, Edge::Clamp, self.round(c, r).or(self.area), Way::default(), Bend::Twist { c, r, a })
    }

    /// The manual shows only positive ones. The others go the other way: as if seen from inside a bowl.
    pub(crate) fn spherize(&self, stop: &Stop, amount: f32, radius: f32, center: Center, edge: Edge) -> Raster {
        let (c, r, a) = (self.center(center), self.half() * radius as f64 / 100.0, amount as f64 / 100.0);
        self.moved(stop, edge, self.round(c, r).or(self.area), Way::default(), Bend::Spherize { c, r, a })
    }

    pub(crate) fn polar(&self, stop: &Stop, amount: f32, center: Center, edge: Edge) -> Raster {
        let (c, r, a) = (self.center(center), self.half(), amount as f64);
        self.moved(stop, edge, self.px.bounds(), Way { deep: true, breaks: false }, Bend::Polar { c, r, a })
    }

    pub(crate) fn mirrors(&self, stop: &Stop, angle: f32, size: f32, curvature: f32, center: Center, edge: Edge) -> Raster {
        let (c, d, size) = (self.center(center), towards(angle), size as f64);
        let k = curvature as f64 * curvature.abs() as f64 / 10.0;
        self.moved(stop, edge, self.px.bounds(), Way { deep: true, breaks: true }, Bend::Mirrors { c, d, size, k })
    }

    /// The manual shows only Linear and only Sine. The others are made after their names.
    pub(crate) fn waves(&self, stop: &Stop, w: &Waves) -> Raster {
        let (c, d, r) = (self.center(w.center), towards(w.angle), self.half());
        let (high, long) = (w.amplitude as f64 / 50.0 * r, (w.length as f64 / 50.0 * r).max(1e-3));
        let (lobes, damping, phase) = (w.lobes as f64 / TAU, w.damping as f64, w.phase as f64 / 360.0);
        let a = self.area;
        let edges = [a.x0, a.y0, a.x1, a.y1].map(|v| v as f64);
        let bend = Bend::Waves { c, d, high, long, lobes, damping, phase, r, form: w.form, pattern: w.pattern, edges };
        self.moved(stop, w.edge, a.grow(high.abs().ceil() as i32 * 2 + 2), Way { deep: false, breaks: true }, bend)
    }

    /// All of it is moved by as much; only which way goes by the noise.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn dents(&self, stop: &Stop, scale: f32, refraction: f32, detail: f32, turbulence: f32, angle: f32, seed: u32) -> Raster {
        let (c, d) = (self.center((0.0, 0.0)), towards(angle));
        let cell = (scale as f64 * self.half() / 400.0).max(1.0);
        let far = refraction as f64 / 100.0 * scale as f64 * self.half() / 400.0;
        // How strongly it swings was fitted to the one picture there is, at 10.
        let swing = 0.7 * turbulence;
        let less = detail / 100.0;
        // As wild as it can get there is nothing left to see, and that should not take forever.
        let way = Way { deep: swing * refraction > 1000.0, breaks: false };
        // Finer and finer, as long as it can be seen.
        let rounds = (0..10).take_while(|n| *n == 0 || less.powi(*n) > 0.02 && cell / f64::from(1 << n) >= 1.0).count();
        let bend = Bend::Dents { c, d, cell, far, rounds, swing, less, seed };
        self.moved(stop, Edge::Mirror, self.area.grow(far.ceil() as i32 + 2), way, bend)
    }

    /// Each pixel from a few places strewn round it. The one that goes by the numbers as they are stored.
    pub(crate) fn frosted(&self, stop: &Stop, far: f32, near: f32, diffusion: f32, smoothness: u32, seed: u32) -> Raster {
        let light = Light::plain();
        let (near, far) = (near.min(far), near.max(far));
        let from = Wide::read(&self.px, self.area.grow(far as i32 + 2), &light, Edge::Clamp);
        let n = smoothness.max(1).pow(2);
        // All the ways it can go, and all the distances, as often as they come up.
        let by = 1.0 / diffusion.max(1e-3);
        let ways: Vec<(f32, f32)> = (0..4096).map(|i| (i as f32 / 4096.0 * std::f32::consts::TAU).sin_cos()).collect();
        let far: Vec<f32> = (0..4096).map(|i| near + (far - near) * ((i as f32 + 0.5) / 4096.0).powf(by)).collect();
        self.tiles(stop, |r| {
            let mut out = Vec::with_capacity((r.w() * r.h()) as usize);
            for (y, x) in (r.y0..r.y1).flat_map(|y| (r.x0..r.x1).map(move |x| (y, x))) {
                let mut h = noise::place(seed as u64, x, y);
                let mut sum = V4::default();
                for _ in 0..n {
                    h = noise::scatter(h);
                    let ((sin, cos), d) = (ways[(h >> 52) as usize], far[(h >> 40) as usize & 4095]);
                    sum = sum + from.look(x as f64 + 0.5 + (d * cos) as f64, y as f64 + 0.5 + (d * sin) as f64);
                }
                out.push(light.store(sum * (1.0 / n as f32)));
            }
            out
        })
    }

    /// Every cell has one place somewhere in it. What is nearest to that has the color of the picture there.
    pub(crate) fn crystals(&self, stop: &Stop, size: i32, seed: u32) -> Raster {
        let (light, edge) = (Light::real(), self.px.bounds());
        self.tiles(stop, |r| {
            let cells = Rect::new(r.x0.div_euclid(size) - 2, r.y0.div_euclid(size) - 2, (r.x1 - 1).div_euclid(size) + 3, (r.y1 - 1).div_euclid(size) + 3);
            let wide = cells.w() as usize;
            let spots: Vec<(f32, f32, V4)> = (cells.y0..cells.y1)
                .flat_map(|y| (cells.x0..cells.x1).map(move |x| (x, y)))
                .map(|(x, y)| {
                    let h = noise::place(seed as u64, x, y);
                    let (px, py) = ((x * size) as f32 + low(h) * size as f32, (y * size) as f32 + high(h) * size as f32);
                    let c = self.px.get((px as i32).clamp(0, edge.x1 - 1), (py as i32).clamp(0, edge.y1 - 1));
                    (px, py, light.load(c))
                })
                .collect();
            let mut near: Vec<(f32, usize)> = Vec::with_capacity(25);
            let mut out = Vec::with_capacity((r.w() * r.h()) as usize);
            for (y, x) in (r.y0..r.y1).flat_map(|y| (r.x0..r.x1).map(move |x| (y, x))) {
                let (cx, cy) = ((x.div_euclid(size) - cells.x0) as usize, (y.div_euclid(size) - cells.y0) as usize);
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                let far = |i: usize, x: f32, y: f32| (spots[i].0 - x).powi(2) + (spots[i].1 - y).powi(2);
                let mut first = f32::MAX;
                let mut best = 0;
                let mut two = f32::MAX;
                for i in (cy - 1..=cy + 1).flat_map(|j| (cx - 1..=cx + 1).map(move |i| j * wide + i)) {
                    let d = far(i, fx, fy);
                    if d < first {
                        (two, first, best) = (first, d, i);
                    } else {
                        two = two.min(d);
                    }
                }
                // Two cells away something can only be nearer if all of these are far.
                let reach = if two > (size * size) as f32 { 2 } else { 1 };
                // What is nearest to some part of this pixel is at most so much farther from its middle.
                let most = (first.sqrt() + 1.42).powi(2);
                if reach == 1 && two > most {
                    out.push(light.store(spots[best].2));
                    continue;
                }
                near.clear();
                near.extend((cy - reach..=cy + reach).flat_map(|j| (cx - reach..=cx + reach).map(move |i| j * wide + i)).map(|i| (far(i, fx, fy), i)).filter(|n| n.0 <= most));
                let mut sum = V4::default();
                for (j, i) in (0..4).flat_map(|j| (0..4).map(move |i| (j, i))) {
                    let (x, y) = (x as f32 + (i as f32 + 0.5) / 4.0, y as f32 + (j as f32 + 0.5) / 4.0);
                    let one = near.iter().map(|n| (far(n.1, x, y), n.1)).fold((f32::MAX, best), |a, b| if b.0 < a.0 { b } else { a });
                    sum = sum + spots[one.1].2;
                }
                out.push(light.store(sum * (1.0 / 16.0)));
            }
            out
        })
    }

    /// Into cells from the picture's corner on, and back.
    pub(crate) fn pixelate(&self, stop: &Stop, size: i32, down: Shrink, up: Sampling) -> Raster {
        let light = Light::real();
        let whole = self.px.bounds();
        let cells = Rect::new(0, 0, (whole.x1 - 1) / size + 1, (whole.y1 - 1) / size + 1);
        let a = self.area;
        let near = Rect::new(a.x0 / size, a.y0 / size, (a.x1 - 1) / size + 1, (a.y1 - 1) / size + 1).grow(2).and(cells);
        let (from, weights) = down.weights(size);
        let far = from + weights.len() as i32;
        // The columns all of these cells together look at.
        let (x0, x1) = ((near.x0 * size + from).max(0), ((near.x1 - 1) * size + far).min(whole.x1).max(1));
        let x0 = x0.min(x1 - 1);
        let wide = (x1 - x0) as usize;
        // Those that are in the picture, and all they count for together.
        let part = |cell: i32, end: i32| {
            let start = cell * size + from;
            let (lo, hi) = ((-start).max(0).min(weights.len() as i32), (end - start).clamp(0, weights.len() as i32));
            let w = &weights[lo as usize..hi.max(lo) as usize];
            let all = w.iter().sum::<f32>();
            // The middle of a cell cut off by the picture's edge may be missing: then the last one there is.
            if all > 1e-3 { (start + lo, w, all) } else { (end - 1, &[1.0f32][..], 1.0) }
        };
        let mut v = vec![V4::default(); near.w() as usize * near.h() as usize];
        v.par_chunks_mut(near.w() as usize).enumerate().for_each_init(
            || (vec![[0u8; 4]; wide], vec![V4::default(); wide]),
            |(row, lines), (i, to)| {
                if stop.on() {
                    return;
                }
                let (y, w, all) = part(near.y0 + i as i32, whole.y1);
                lines.fill(V4::default());
                for (y, k) in (y..).zip(w) {
                    self.px.read_row(x0, y, row);
                    lines.iter_mut().zip(row.iter()).for_each(|(l, p)| *l = *l + light.load(*p) * *k);
                }
                for (x, t) in (near.x0..).zip(to) {
                    let (x, w, across) = part(x, whole.x1);
                    let sum = w.iter().zip(&lines[(x - x0) as usize..]).fold(V4::default(), |s, (k, l)| s + *l * *k);
                    *t = tame(sum * (1.0 / (all * across)));
                }
            },
        );
        let at = |x: i32, y: i32| {
            let (x, y) = (x.clamp(near.x0, near.x1 - 1), y.clamp(near.y0, near.y1 - 1));
            v[((y - near.y0) * near.w() + x - near.x0) as usize]
        };
        let reach = match up {
            Sampling::Nearest => 0,
            Sampling::Bilinear => 1,
            _ => 2,
        };
        // How far between which cells each pixel of a cell lies, and how much those have to say there.
        let between: Vec<(i32, [f32; 4])> = (0..size)
            .map(|i| {
                let p = (i as f64 + 0.5) / size as f64 - 0.5;
                let cell = p.floor();
                let w = std::array::from_fn(|j| weight(up, j as f64 + (1 - reach) as f64 - (p - cell)) as f32);
                (cell as i32, w)
            })
            .collect();
        self.tiles(stop, |r| {
            let mut out: Vec<Px> = Vec::with_capacity((r.w() * r.h()) as usize);
            for y in r.y0..r.y1 {
                if reach == 0 {
                    let mut x = r.x0;
                    while x < r.x1 {
                        let next = ((x / size + 1) * size).min(r.x1);
                        out.extend(std::iter::repeat_n(light.store(at(x / size, y / size)), (next - x) as usize));
                        x = next;
                    }
                    continue;
                }
                let (dy, down) = &between[(y % size) as usize];
                for x in r.x0..r.x1 {
                    let (dx, across) = &between[(x % size) as usize];
                    let mut sum = V4::default();
                    for j in 0..2 * reach {
                        let line = (0..2 * reach).fold(V4::default(), |s, i| s + at(x / size + dx + 1 - reach + i, y / size + dy + 1 - reach + j) * across[i as usize]);
                        sum = sum + line * down[j as usize];
                    }
                    out.push(light.store(tame(sum)));
                }
            }
            out
        })
    }
}

/// Layers > Rotate / Zoom: the whole layer turned about its middle, tilted away, made larger or smaller
/// and moved, and only what is selected takes it. How far a tilt leans was fitted to what Paint.NET 5.2
/// makes of a grid at 20 to 85 degrees; the turn comes first and the tilt after it, as it showed there.
#[derive(Clone, Debug, PartialEq)]
pub struct RotateZoom {
    /// Degrees, counterclockwise.
    pub angle: f32,
    /// Which side goes away: 0 the right one, 90 the bottom.
    pub direction: f32,
    /// How far, from 0 to 90 degrees.
    pub roll: f32,
    /// Where the middle goes, in halves of the width and the height: 1 is the right or the bottom edge.
    pub pan: (f32, f32),
    pub zoom: f32,
    /// So many places across and down are looked at for each pixel.
    pub quality: u32,
    /// What is round the layer: nothing (Transparent), the same again (Wrap), or mirrored (Mirror).
    pub tiling: Edge,
    /// Nearest or Bilinear.
    pub sampling: Sampling,
}

/// As it starts in Paint.NET.
impl Default for RotateZoom {
    fn default() -> RotateZoom {
        RotateZoom { angle: 0.0, direction: 0.0, roll: 0.0, pan: (0.0, 0.0), zoom: 1.0, quality: 1, tiling: Edge::Transparent, sampling: Sampling::Bilinear }
    }
}

impl RotateZoom {
    pub fn nothing(&self) -> bool {
        self.angle == 0.0 && self.roll == 0.0 && self.pan == (0.0, 0.0) && self.zoom == 1.0
    }

    /// Leads from a place in a layer `w` by `h` back to the place it comes from.
    pub fn map(&self, w: f64, h: f64) -> impl Fn(Pt) -> Option<Pt> + Sync + use<> {
        let (c, pan) = (pt(w / 2.0, h / 2.0), pt(self.pan.0 as f64 * w / 2.0, self.pan.1 as f64 * h / 2.0));
        let (sin, cos) = (self.angle as f64).to_radians().sin_cos();
        let (dsin, dcos) = (self.direction as f64).to_radians().sin_cos();
        let roll = (self.roll as f64).clamp(0.0, 90.0).to_radians();
        let lean = (0.875 * roll.tan()).atan();
        let (lsin, lcos) = lean.sin_cos();
        let far = lsin * lcos / (w.hypot(h).max(1.0) * (0.524 * lcos + 0.163));
        let (zoom, tilted) = ((self.zoom as f64).max(1e-6), roll > 0.0);
        move |p| {
            let (mut x, mut y) = ((p.x - c.x - pan.x) / zoom, (p.y - c.y - pan.y) / zoom);
            if tilted {
                let (u, v) = (x * dcos + y * dsin, y * dcos - x * dsin);
                // Past the horizon there is nothing.
                let k = lcos - far * u;
                if k <= 1e-9 {
                    return None;
                }
                let u = u / k;
                let v = v * (1.0 + far * u);
                (x, y) = (u * dcos - v * dsin, u * dsin + v * dcos);
            }
            Some(pt(c.x + x * cos - y * sin, c.y + x * sin + y * cos))
        }
    }
}

impl Subject {
    pub(crate) fn rotate_zoom(&self, stop: &Stop, r: &RotateZoom) -> Raster {
        let light = Light::real();
        let edge = if r.tiling == Edge::Clamp { Edge::Transparent } else { r.tiling };
        let from = Wide::read(&self.px, self.px.bounds(), &light, edge);
        let map = r.map(self.px.w as f64, self.px.h as f64);
        let (n, nearest) = (r.quality.clamp(1, 8), r.sampling == Sampling::Nearest);
        let each = 1.0 / (n * n) as f32;
        self.tiles(stop, |t| {
            let mut out = Vec::with_capacity((t.w() * t.h()) as usize);
            for y in t.y0..t.y1 {
                for x in t.x0..t.x1 {
                    let mut sum = V4::default();
                    for j in 0..n {
                        for i in 0..n {
                            let q = pt(x as f64 + (i as f64 + 0.5) / n as f64, y as f64 + (j as f64 + 0.5) / n as f64);
                            let Some(s) = map(q) else { continue };
                            sum = sum + if nearest { from.look(s.x.floor() + 0.5, s.y.floor() + 0.5) } else { from.look(s.x, s.y) };
                        }
                    }
                    out.push(light.store(tame(sum * each)));
                }
            }
            out
        })
    }
}

/// What overshot comes back.
fn tame(v: V4) -> V4 {
    let a = v.0[3].clamp(0.0, 1.0);
    V4([v.0[0].clamp(0.0, a), v.0[1].clamp(0.0, a), v.0[2].clamp(0.0, a), a])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effect::{tests::{busy, doc, run, C}, Effect};

    /// White dots on black; the whole is 201 x 201, so that the middle of it is the middle of 100, 100.
    fn dot(x: i32, y: i32) -> crate::document::Document {
        doc(201, 201, move |a, b| if (a - x).abs() <= 2 && (b - y).abs() <= 2 { [255; 4] } else { [0, 0, 0, 255] })
    }

    fn lit(r: &Raster, x: i32, y: i32) -> bool {
        r.get(x, y)[0] > 120
    }

    #[test]
    fn round_the_middle() {
        // Outwards, and what is outside of the circle stays.
        let to = run(&dot(130, 100), &Effect::Bulge { amount: 0.45, center: C, edge: Edge::Clamp });
        assert!(lit(&to, 136, 100) && !lit(&to, 127, 100));
        let to = run(&dot(130, 100), &Effect::Bulge { amount: -1.0, center: C, edge: Edge::Clamp });
        assert!(lit(&to, 118, 100) && !lit(&to, 130, 100));
        let d = busy(201, 201);
        for e in [Effect::Bulge { amount: 1.0, center: C, edge: Edge::Wrap }, Effect::Twist { amount: 99.0, size: 1.0, center: C }, Effect::Spherize { amount: 100.0, radius: 100.0, center: C, edge: Edge::Clamp }] {
            let (to, was) = (run(&d, &e), &d.layer().px);
            assert!((0..201).flat_map(|y| (0..201).map(move |x| (x, y))).filter(|(x, y)| (x - 100) * (x - 100) + (y - 100) * (y - 100) > 102 * 102).all(|(x, y)| to.get(x, y) == was.get(x, y)), "{e:?}");
        }
        // A plus turns it clockwise: what was right of the middle is below it after a quarter.
        let quarter = (FRAC_PI_2 * 100.0f64 / 0.8f64.powi(3)).sqrt() as f32;
        let to = run(&dot(120, 100), &Effect::Twist { amount: quarter, size: 1.0, center: C });
        assert!(lit(&to, 100, 120) && !lit(&to, 100, 80) && !lit(&to, 120, 100));
        let to = run(&dot(120, 100), &Effect::Twist { amount: -quarter, size: 1.0, center: C });
        assert!(lit(&to, 100, 80));
        // On a ball the middle is nearer; in a bowl farther away.
        let to = run(&dot(130, 100), &Effect::Spherize { amount: 100.0, radius: 100.0, center: C, edge: Edge::Clamp });
        assert!(lit(&to, 146, 100) && !lit(&to, 130, 100), "{:?}", (130..160).map(|x| to.get(x, 100)[0]).collect::<Vec<_>>());
        let to = run(&dot(130, 100), &Effect::Spherize { amount: -100.0, radius: 100.0, center: C, edge: Edge::Clamp });
        assert!(lit(&to, 119, 100));
        // Inside out: the circle stays where it is.
        let to = run(&dot(150, 100), &Effect::PolarInversion { amount: 1.0, center: C, edge: Edge::Transparent });
        assert!(!lit(&to, 150, 100) && to.get(101, 101) == [0; 4]);
        let d = doc(201, 201, |x, y| if (x - 100).pow(2) + (y - 100).pow(2) < 95 * 95 { [255; 4] } else { [0, 0, 0, 255] });
        let to = run(&d, &Effect::PolarInversion { amount: 1.0, center: C, edge: Edge::Clamp });
        assert!(!lit(&to, 100, 100) && !lit(&to, 170, 100) && !lit(&to, 199, 100) && lit(&to, 200, 200));
    }

    #[test]
    fn rotate_zoom() {
        let near = |a: Option<Pt>, x: f64, y: f64| a.is_some_and(|a| (a.x - x).abs() < 0.05 && (a.y - y).abs() < 0.05);
        let rz = |r: RotateZoom| r.map(400.0, 300.0);
        assert!(near(rz(RotateZoom::default())(pt(17.0, 230.0)), 17.0, 230.0));
        // A quarter counterclockwise: what is above the middle comes from right of it.
        assert!(near(rz(RotateZoom { angle: 90.0, ..Default::default() })(pt(200.0, 100.0)), 250.0, 150.0));
        // Twice as large, then the middle a quarter of the width to the right and half the height up.
        assert!(near(rz(RotateZoom { zoom: 2.0, pan: (0.5, -1.0), ..Default::default() })(pt(400.0, 50.0)), 250.0, 175.0));
        // Tilted 45 degrees away to the right, measured in Paint.NET: what was 100 right of the middle is 63.9 right of it.
        let tilt = rz(RotateZoom { roll: 45.0, ..Default::default() });
        assert!(near(tilt(pt(263.9, 150.0)), 300.0, 150.0), "{:?}", tilt(pt(263.9, 150.0)));
        // The near side comes closer, and up and down it is wider there.
        assert!(tilt(pt(136.1, 150.0)).unwrap().x > 100.0 && tilt(pt(136.1, 100.0)).unwrap().y > 100.0);
        // Away at the bottom, the same down there.
        assert!(near(rz(RotateZoom { roll: 45.0, direction: 90.0, ..Default::default() })(pt(200.0, 213.9)), 200.0, 250.0));
        // Far enough it is the horizon, and nothing is past it.
        let steep = rz(RotateZoom { roll: 85.0, ..Default::default() });
        assert!(steep(pt(350.0, 150.0)).is_none() && steep(pt(50.0, 150.0)).is_some());
        // Only what is selected takes it, and round the smaller picture there is nothing, the same again or a mirror.
        let mut d = dot(150, 100);
        d.selection = crate::selection::Selection::rect(Rect::new(0, 0, 120, 201), d.bounds()).map(std::sync::Arc::new);
        let half = |tiling| run(&d, &Effect::RotateZoom(RotateZoom { zoom: 0.5, tiling, ..Default::default() }));
        let none = half(Edge::Transparent);
        assert_eq!((none.get(10, 10), none.get(130, 10)), ([0; 4], [0, 0, 0, 255]));
        assert_eq!(half(Edge::Wrap).get(10, 10), [0, 0, 0, 255]);
        let to = run(&dot(150, 100), &Effect::RotateZoom(RotateZoom { angle: 90.0, quality: 3, sampling: Sampling::Nearest, ..Default::default() }));
        assert!(lit(&to, 100, 50) && !lit(&to, 150, 100));
    }

    #[test]
    fn mirrors_and_waves() {
        // In the middle of each tile the picture stays.
        let d = busy(201, 201);
        let to = run(&d, &Effect::TileReflection { angle: 0.0, size: 40.0, curvature: 5.0, center: C, edge: Edge::Mirror });
        for (x, y) in [(100, 100), (140, 100), (60, 180)] {
            let (a, b) = (to.get(x, y), d.layer().px.get(x, y));
            assert!((0..4).all(|k| a[k].abs_diff(b[k]) < 40), "{a:?} {b:?}");
        }
        // A quarter of a wave after the middle a level line has gone up by the amplitude, after three it is as far down.
        let line = doc(200, 200, |_, y| if (95..105).contains(&y) { [255; 4] } else { [0, 0, 0, 255] });
        let set = |pattern, angle, phase| Effect::Waves(Waves { pattern, form: Waveform::Sine, amplitude: 10.0, length: 40.0, lobes: 1.0, damping: 0.0, angle, phase, center: C, edge: Edge::Clamp });
        let to = run(&line, &set(Pattern::Linear, 0.0, 0.0));
        assert!(lit(&to, 120, 80) && lit(&to, 160, 120) && lit(&to, 140, 100) && !lit(&to, 120, 100));
        let to = run(&line, &set(Pattern::Linear, 0.0, 90.0));
        assert!(lit(&to, 100, 80) && lit(&to, 140, 120));
        // Along the line it can't be seen.
        let to = run(&line, &set(Pattern::Linear, 90.0, 0.0));
        assert!((0..200).all(|x| [(93, 0), (97, 255), (102, 255), (107, 0)].iter().all(|(y, v)| to.get(x, *y)[0] == *v)));
        // Rings: the same on all sides.
        for p in [Pattern::Radial, Pattern::SquareRings, Pattern::DiamondRings] {
            let d = doc(200, 200, |x, y| { let v = ((x * 2 - 199).abs() + (y * 2 - 199).abs()) as u8; [v, v, v, 255] });
            let to = run(&d, &set(p, 0.0, 0.0));
            for (x, y) in (0..100).step_by(7).flat_map(|x| (0..100).step_by(9).map(move |y| (x, y))) {
                assert!(to.get(x, y)[0].abs_diff(to.get(199 - x, y)[0]) <= 1 && to.get(x, y)[0].abs_diff(to.get(x, 199 - y)[0]) <= 1, "{p:?} {x} {y}");
            }
        }
        for f in Waveform::ALL {
            assert!((f.at(0.25) - if f == Waveform::Sawtooth { 0.5 } else { 1.0 }).abs() < 1e-9 && (f.at(0.1) - f.at(-2.9)).abs() < 1e-9, "{f:?}");
            assert!((0..1000).all(|i| (f.at(0.499 - i as f64 / 1002.0) + f.at(-0.499 + i as f64 / 1002.0)).abs() < 1e-6), "{f:?}");
        }
        // Damped, it dies away.
        let Effect::Waves(w) = set(Pattern::Radial, 0.0, 0.0) else { panic!() };
        let (near, far) = (run(&d, &Effect::Waves(Waves { damping: 10.0, ..w.clone() })), run(&d, &Effect::Waves(Waves { damping: 0.0, ..w })));
        let off = |r: &Raster| (0..200).map(|x| r.get(x, 5)[1].abs_diff(d.layer().px.get(x, 5)[1]) as u32).sum::<u32>();
        assert!(off(&near) * 10 < off(&far));
    }

    #[test]
    fn by_chance() {
        let d = busy(300, 200);
        for e in [
            Effect::Dents { scale: 25.0, refraction: 50.0, detail: 10.0, turbulence: 10.0, angle: 0.0, seed: 7 },
            Effect::FrostedGlass { far: 5.0, near: 0.0, diffusion: 1.0, smoothness: 2, seed: 7 },
            Effect::Crystalize { size: 8, seed: 7 },
        ] {
            assert_eq!(run(&d, &e).to_pixels(), run(&d, &e).to_pixels());
            assert!(run(&d, &e).to_pixels() != run(&d, &e.again()).to_pixels(), "{e:?}");
        }
        // With no turbulence all of it moves one way, by so many pixels.
        let to = run(&dot(100, 100), &Effect::Dents { scale: 40.0, refraction: 100.0, detail: 0.0, turbulence: 0.0, angle: 0.0, seed: 7 });
        assert!(lit(&to, 100, 90) && !lit(&to, 100, 100));
        // At least and at most so far.
        let to = run(&dot(100, 100), &Effect::FrostedGlass { far: 40.0, near: 30.0, diffusion: 1.0, smoothness: 8, seed: 7 });
        let mut far = (0..201).flat_map(|y| (0..201).map(move |x| (x, y))).filter(|(x, y)| to.get(*x, *y)[0] > 0).map(|(x, y)| ((x - 100) as f64).hypot((y - 100) as f64)).peekable();
        assert!(far.peek().is_some() && far.all(|d| (25.0..45.0).contains(&d)));
    }

    #[test]
    fn crystals() {
        // One color each, taken from the picture, and those next to a line mixed.
        let d = doc(300, 300, |x, y| [(x * 37 % 256) as u8, (y * 91 % 256) as u8, ((x + y) % 256) as u8, 255]);
        let to = run(&d, &Effect::Crystalize { size: 20, seed: 3 }).to_pixels();
        let mut count = std::collections::HashMap::new();
        to.iter().for_each(|p| *count.entry(*p).or_insert(0) += 1);
        let large: i32 = count.values().filter(|n| **n > 30).sum();
        assert!(large > 60_000 && count.values().filter(|n| **n > 30).count() < 260, "{large}");
        // Nothing is cut off where tiles meet.
        let whole = run(&d, &Effect::Crystalize { size: 250, seed: 3 });
        assert!((0..300).filter(|y| whole.get(127, *y) != whole.get(128, *y)).count() < 30);
    }

    #[test]
    fn cells() {
        let d = doc(10, 7, |x, y| if (x + y) % 2 == 0 { [255; 4] } else { [0, 0, 0, 255] });
        let set = |size, down, up| Effect::Pixelate { size, down, up };
        // Half of the light, also where a cell is cut off; with three by three one more or less.
        let to = run(&d, &set(4, Shrink::Multisample, Sampling::Nearest));
        assert_eq!([(0, 0), (3, 3), (9, 2)].map(|(x, y)| to.get(x, y)), [[187, 187, 187, 255]; 3]);
        let light = |v: f64| if v > 0.0 { (255.0 * (1.055 * v.powf(1.0 / 2.4) - 0.055)).round() as u8 } else { 0 };
        let to = run(&d, &set(3, Shrink::Multisample, Sampling::Nearest));
        assert_eq!([(0, 0), (3, 0), (9, 6)].map(|(x, y)| to.get(x, y)[0]), [light(5.0 / 9.0), light(4.0 / 9.0), light(0.0)]);
        // Only the middle one.
        let to = run(&d, &set(3, Shrink::Nearest, Sampling::Nearest));
        assert_eq!([(0, 0), (3, 0)].map(|(x, y)| to.get(x, y)[0]), [255, 0]);
        // Every way keeps an even slope, and on the way back it is smooth.
        let d = doc(400, 40, |x, _| [(x / 2) as u8, 0, 0, 255]);
        for down in Shrink::ALL {
            let to = run(&d, &set(20, down, Sampling::Bicubic));
            for x in (60..340).step_by(11) {
                assert!(to.get(x, 20)[0].abs_diff((x / 2) as u8) <= 4, "{down:?} {x} {:?}", to.get(x, 20));
            }
            let to = run(&d, &set(20, down, Sampling::Nearest));
            assert!((0..20).all(|x| to.get(200 + x, 20) == to.get(200, 0)), "{down:?}");
        }
        // See-through pixels give it no color.
        let d = doc(8, 8, |x, _| if x < 2 { [200, 10, 10, 255] } else { [0; 4] });
        assert_eq!(run(&d, &set(8, Shrink::Multisample, Sampling::Nearest)).get(5, 5), [200, 10, 10, 64]);
    }
}
