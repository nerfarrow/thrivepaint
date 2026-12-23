//! Shapes that are put on a model or taken out of it: a box, a cylinder, a screw hole, or another
//! model. All stand on the ground where they are put, with that in the middle.

use super::{put::Source, sub, whole::whole, Mesh, Move, D3};
use crate::{model::{figure::{Figure, GRAY}, Up}, Px};
use std::{f64::consts::{PI, TAU}, sync::Arc};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Kind {
    Box,
    RoundedBox,
    #[default]
    Cylinder,
    Hexagon,
    Cone,
    Sphere,
    Tube,
    ScrewHole,
    Model,
}

impl Kind {
    pub const ALL: [Kind; 9] = [Kind::Box, Kind::RoundedBox, Kind::Cylinder, Kind::Hexagon, Kind::Cone, Kind::Sphere, Kind::Tube, Kind::ScrewHole, Kind::Model];

    pub fn label(self) -> &'static str {
        match self {
            Kind::Box => "Box",
            Kind::RoundedBox => "Rounded Box",
            Kind::Cylinder => "Cylinder",
            Kind::Hexagon => "Hexagon",
            Kind::Cone => "Cone",
            Kind::Sphere => "Sphere",
            Kind::Tube => "Tube",
            Kind::ScrewHole => "Screw Hole",
            Kind::Model => "Another Model",
        }
    }

    /// What its one further number is, if it has one.
    pub fn extra(self) -> Option<(&'static str, &'static str)> {
        match self {
            Kind::RoundedBox => Some(("Corners", "How round the upright edges are, in mm")),
            Kind::Cone => Some(("Top", "How wide it is at its far end, in mm: 0 is a point")),
            Kind::Tube => Some(("Wall", "How thick the wall is, in mm")),
            Kind::ScrewHole => Some(("Head", "How wide the room for the head of the screw is, in mm. It gets narrower by 90°.")),
            _ => None,
        }
    }
}

/// Another model to put on this one.
pub struct Body {
    pub name: String,
    figure: Arc<Figure>,
    /// In one piece and closed, standing up, its middle over 0 and its lowest point at 0. In millimeters.
    mesh: Mesh,
    /// Which triangle of it each is.
    from: Vec<u32>,
    /// How it got there from where it is in its file.
    by: Move,
    pub size: D3,
}

impl std::fmt::Debug for Body {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.name)
    }
}

impl PartialEq for Body {
    fn eq(&self, o: &Body) -> bool {
        std::ptr::eq(self, o)
    }
}

/// How many millimeters one of what a file counts in is.
pub fn millimeters(unit: &str) -> f64 {
    match unit {
        "m" => 1000.0,
        "cm" => 10.0,
        "in" => 25.4,
        "ft" => 304.8,
        "µm" => 0.001,
        _ => 1.0,
    }
}

impl Body {
    /// The part of it that shows.
    pub fn of(name: String, f: &Arc<Figure>) -> Result<Body, String> {
        let (mesh, from) = super::work::gather(&f.solid, f.faces());
        let w = whole(mesh, from);
        // Its height goes up.
        let up = match f.pose.up {
            Up::Z => Move::NONE,
            Up::Y => Move { axes: [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0]], to: [0.0; 3] },
        };
        let k = millimeters(f.solid.unit);
        let by = Move { axes: up.axes.map(|a| a.map(|v| v * k)), to: [0.0; 3] };
        let (lo, hi) = w.mesh.moved(&by).bounds();
        if w.mesh.faces.is_empty() || (0..3).any(|i| hi[i] - lo[i] <= 0.0) {
            return Err(format!("{name} is flat: there is nothing to it that could be put on another model"));
        }
        let by = Move { to: [-(lo[0] + hi[0]) / 2.0, -(lo[1] + hi[1]) / 2.0, -lo[2]], ..by };
        Ok(Body { name, mesh: w.mesh.moved(&by), from: w.from, by, size: sub(hi, lo), figure: f.clone() })
    }

    /// It has colors of its own, in its file or painted on it.
    pub fn is_colored(&self) -> bool {
        self.figure.is_painted() || self.figure.pose.looks.style.own_colors && self.figure.solid.colored()
    }

    /// The one color somebody gave all of it.
    pub fn color(&self) -> Option<Px> {
        Some(self.figure.pose.looks.style.color).filter(|c| *c != GRAY).map(|[r, g, b, _]| [r, g, b, 255])
    }
}

/// A shape with its sizes, in millimeters.
#[derive(Clone, Debug, PartialEq)]
pub struct Form {
    pub kind: Kind,
    /// Across, the other way, and how high or deep.
    pub size: D3,
    /// What else there is to say about it, see `Kind::extra`.
    pub extra: f64,
    pub body: Option<Arc<Body>>,
}

/// So many corners a circle has.
const ROUND: usize = 96;

type Ring = Vec<[f64; 2]>;

fn ellipse(w: f64, d: f64, n: usize, from: f64) -> Ring {
    (0..n).map(|i| from + TAU * i as f64 / n as f64).map(|a| [w / 2.0 * clean(a.cos()), d / 2.0 * clean(a.sin())]).collect()
}

fn clean(v: f64) -> f64 {
    if v.abs() < 1e-12 { 0.0 } else { v }
}

fn rounded(w: f64, d: f64, r: f64) -> Ring {
    let r = r.min(w / 2.0).min(d / 2.0);
    if r <= 1e-9 {
        return vec![[-w / 2.0, -d / 2.0], [w / 2.0, -d / 2.0], [w / 2.0, d / 2.0], [-w / 2.0, d / 2.0]];
    }
    let n = ROUND / 4;
    let mut ring = vec![];
    for (k, (sx, sy)) in [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)].into_iter().enumerate() {
        for i in 0..=n {
            let a = PI / 2.0 * (k as f64 + i as f64 / n as f64);
            let p = [sx * (w / 2.0 - r) + r * clean(a.cos()), sy * (d / 2.0 - r) + r * clean(a.sin())];
            if ring.last() != Some(&p) && ring.first() != Some(&p) {
                ring.push(p);
            }
        }
    }
    ring
}

/// Rings above each other, all with as many points and against the clock, with walls between them and
/// closed below and above. One that is only a point is a tip.
fn tower(rings: &[(Ring, f64)]) -> Mesh {
    let mut m = Mesh::default();
    let mut floors: Vec<(u32, u32)> = vec![];
    for (ring, z) in rings {
        let first = m.points.len() as u32;
        let tip = ring.iter().all(|p| *p == ring[0]);
        m.points.extend(ring.iter().take(if tip { 1 } else { ring.len() }).map(|p| [p[0], p[1], *z]));
        floors.push((first, m.points.len() as u32 - first));
    }
    for w in floors.windows(2) {
        let ((a, n), (b, k)) = (w[0], w[1]);
        for i in 0..n.max(k) {
            let j = (i + 1) % n.max(k);
            match (n, k) {
                (1, _) => m.faces.push([a, b + j, b + i]),
                (_, 1) => m.faces.push([a + i, a + j, b]),
                _ => m.faces.extend([[a + i, a + j, b + j], [a + i, b + j, b + i]]),
            }
        }
    }
    let (low, high) = (floors[0], floors[floors.len() - 1]);
    for i in 1..low.1.max(2) - 1 {
        m.faces.push([low.0, low.0 + i + 1, low.0 + i]);
    }
    for i in 1..high.1.max(2) - 1 {
        m.faces.push([high.0, high.0 + i, high.0 + i + 1]);
    }
    m
}

/// A wall between two rings with as many points.
fn pipe(outer: &Ring, inner: &Ring, lo: f64, hi: f64) -> Mesh {
    let n = outer.len() as u32;
    let mut m = Mesh::default();
    for (ring, z) in [(outer, lo), (outer, hi), (inner, lo), (inner, hi)] {
        m.points.extend(ring.iter().map(|p| [p[0], p[1], z]));
    }
    for i in 0..n {
        let j = (i + 1) % n;
        let mut side = |a: u32, b: u32, c: u32, d: u32| m.faces.extend([[a, b, c], [a, c, d]]);
        side(i, j, n + j, n + i);
        side(2 * n + j, 2 * n + i, 3 * n + i, 3 * n + j);
        side(n + i, n + j, 3 * n + j, 3 * n + i);
        side(j, i, 2 * n + i, 2 * n + j);
    }
    m
}

/// What is put somewhere, and what of another model it is, if it is one.
pub struct Made {
    pub mesh: Mesh,
    pub of: Option<(Arc<Body>, Vec<u32>, Move)>,
}

impl Made {
    pub fn source(&self) -> Option<Source<'_>> {
        let (b, _, by) = self.of.as_ref()?;
        Some(Source { solid: &b.figure.solid, paint: b.figure.paint.as_deref(), by: Some(*by) })
    }
}

impl Form {
    /// Whether that can be one.
    pub fn fine(&self) -> bool {
        self.size.iter().all(|v| v.is_finite() && *v > 0.0) && (self.kind != Kind::Model || self.body.is_some())
    }

    /// Standing on the ground and as much farther down as `below` says; or going into it, as a hole does,
    /// and that much farther up. A sphere has its middle there.
    pub fn mesh(&self, into: bool, below: f64) -> Made {
        let [w, d, h] = self.size;
        let lo = -below;
        let straight = |ring: Ring| tower(&[(ring.clone(), lo), (ring, h)]);
        // A hole is the same shape upside down: what is at the ground stays there.
        let over = Move::scale([1.0, 1.0, -1.0]);
        let mesh = match self.kind {
            Kind::Box => straight(rounded(w, d, 0.0)),
            Kind::RoundedBox => straight(rounded(w, d, self.extra.max(0.0))),
            Kind::Cylinder => straight(ellipse(w, d, ROUND, 0.0)),
            // Its flat sides are as far apart as it is wide.
            Kind::Hexagon => straight(ellipse(w / (PI / 6.0).cos(), d / (PI / 6.0).cos(), 6, PI / 6.0)),
            Kind::Cone => {
                let k = (self.extra.max(0.0) / w).min(100.0);
                let (base, top) = (ellipse(w, d, ROUND, 0.0), ellipse(w * k, d * k, ROUND, 0.0));
                let mut rings = vec![(base.clone(), 0.0), (top, h)];
                if below > 0.0 {
                    rings.insert(0, (base, lo));
                }
                tower(&rings)
            }
            Kind::Sphere => {
                let n = ROUND / 2;
                let rings: Vec<(Ring, f64)> = (0..=n).map(|i| {
                    let (s, c) = (PI * i as f64 / n as f64).sin_cos();
                    (ellipse(w * clean(s), d * clean(s), ROUND, 0.0), -h / 2.0 * clean(c))
                }).collect();
                return Made { mesh: tower(&rings), of: None };
            }
            Kind::Tube => {
                let wall = self.extra.max(1e-6);
                let (a, b) = (w - 2.0 * wall, d - 2.0 * wall);
                if a <= 0.0 || b <= 0.0 { straight(ellipse(w, d, ROUND, 0.0)) } else { pipe(&ellipse(w, d, ROUND, 0.0), &ellipse(a, b, ROUND, 0.0), lo, h) }
            }
            Kind::ScrewHole => {
                let head = self.extra.max(w);
                let deep = ((head - w) / 2.0).min(h * 0.999);
                let (wide, thin) = (ellipse(head, head * d / w, ROUND, 0.0), ellipse(w, d, ROUND, 0.0));
                let mut rings = vec![(wide.clone(), 0.0), (thin.clone(), deep), (thin, h)];
                if deep <= h * 1e-3 {
                    rings.remove(1);
                    rings[0].0 = rings[1].0.clone();
                }
                if below > 0.0 {
                    rings.insert(0, (rings[0].0.clone(), lo));
                }
                tower(&rings)
            }
            Kind::Model => {
                let Some(b) = &self.body else { return Made { mesh: Mesh::default(), of: None } };
                // It isn't turned over, or words on it would read backwards: it is sunk in.
                let k = [w / b.size[0], d / b.size[1], (h + below) / b.size[2]];
                let by = Move { to: [0.0, 0.0, if into { -h } else { lo }], ..Move::scale(k) };
                let whole = Move { axes: b.by.axes.map(|a| by.dir(a)), to: by.at(b.by.to) };
                return Made { mesh: b.mesh.moved(&by), of: Some((b.clone(), b.from.clone(), whole)) };
            }
        };
        Made { mesh: if into { mesh.moved(&over) } else { mesh }, of: None }
    }

    /// The lines that show where it is while it isn't there yet: its edges, or where it is round its
    /// widest rings. Each is a row of points.
    pub fn wire(&self, into: bool) -> Vec<Vec<D3>> {
        let [w, d, h] = self.size;
        let far = if into { -h } else { h };
        let at = |ring: &Ring, z: f64| -> Vec<D3> { ring.iter().chain(ring.first()).map(|p| [p[0], p[1], z]).collect() };
        let posts = |a: &Ring, za: f64, b: &Ring, zb: f64, n: usize| -> Vec<Vec<D3>> { (0..n).map(|i| i * a.len() / n).map(|i| vec![[a[i][0], a[i][1], za], [b[i][0], b[i][1], zb]]).collect() };
        let prism = |ring: &Ring, n: usize| [vec![at(ring, 0.0), at(ring, far)], posts(ring, 0.0, ring, far, n)].concat();
        let round = |k: f64| ellipse(w * k, d * k, ROUND, 0.0);
        match self.kind {
            Kind::Box => prism(&rounded(w, d, 0.0), 4),
            Kind::RoundedBox => prism(&rounded(w, d, self.extra.max(0.0)), 4),
            Kind::Cylinder => prism(&round(1.0), 4),
            Kind::Hexagon => prism(&ellipse(w / (PI / 6.0).cos(), d / (PI / 6.0).cos(), 6, PI / 6.0), 6),
            Kind::Cone => {
                let (a, b) = (round(1.0), round((self.extra.max(0.0) / w).min(100.0)));
                [vec![at(&a, 0.0), at(&b, far)], posts(&a, 0.0, &b, far, 4)].concat()
            }
            Kind::Sphere => {
                let ring = |f: &dyn Fn(f64, f64) -> D3| -> Vec<D3> { (0..=ROUND).map(|i| (TAU * i as f64 / ROUND as f64).sin_cos()).map(|(s, c)| f(s, c)).collect() };
                vec![ring(&|s, c| [w / 2.0 * c, d / 2.0 * s, 0.0]), ring(&|s, c| [w / 2.0 * c, 0.0, h / 2.0 * s]), ring(&|s, c| [0.0, d / 2.0 * c, h / 2.0 * s])]
            }
            Kind::Tube => {
                let wall = self.extra.max(0.0);
                let inner = ellipse((w - 2.0 * wall).max(0.0), (d - 2.0 * wall).max(0.0), ROUND, 0.0);
                [prism(&round(1.0), 4), vec![at(&inner, 0.0), at(&inner, far)]].concat()
            }
            Kind::ScrewHole => {
                let head = self.extra.max(w);
                let deep = ((head - w) / 2.0).min(h).copysign(far);
                let (a, b) = (round(head / w), round(1.0));
                [vec![at(&a, 0.0), at(&b, deep), at(&b, far)], posts(&a, 0.0, &b, deep, 4), posts(&b, deep, &b, far, 4)].concat()
            }
            Kind::Model => prism(&rounded(w, d, 0.0), 4),
        }
    }
}
