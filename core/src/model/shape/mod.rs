//! Changing what a model is and not only what it looks like: cutting it, putting shapes on it and
//! taking them out of it, its size. What color was where stays there: every new triangle knows of
//! which old one it is a piece.

pub mod ask;
pub mod carve;
pub mod flat;
pub mod form;
pub mod job;
mod put;
mod rim;
#[cfg(test)]
pub(super) mod hand;
#[cfg(test)]
pub(super) mod tests;
pub mod whole;
pub mod work;

pub use ask::How;
pub use flat::solid as by_outline;
pub use carve::{Carve, Plane, Set, Way, What};
pub use form::{Body, Form, Kind};
pub use job::Job;
pub use work::{Ink, Op, Side, Work};

/// A point or a direction, finer than what files have: cutting adds up many small errors.
pub type D3 = [f64; 3];

pub(in crate::model) const STOPPED: &str = "stopped";

pub(super) fn add(a: D3, b: D3) -> D3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub(super) fn sub(a: D3, b: D3) -> D3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(super) fn by(a: D3, k: f64) -> D3 {
    a.map(|v| v * k)
}

pub(super) fn dot(a: D3, b: D3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(super) fn cross(a: D3, b: D3) -> D3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

pub(super) fn unit(a: D3) -> D3 {
    let n = dot(a, a).sqrt();
    if n > 0.0 && n.is_finite() { by(a, 1.0 / n) } else { [0.0, 0.0, 1.0] }
}

pub(super) fn wide(p: super::P3) -> D3 {
    p.map(|v| v as f64)
}

/// Only its shape.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh {
    pub points: Vec<D3>,
    pub faces: Vec<[u32; 3]>,
}

impl Mesh {
    /// The corners of the box it lies in.
    pub fn bounds(&self) -> (D3, D3) {
        self.points.iter().fold(([f64::MAX; 3], [f64::MIN; 3]), |(lo, hi), p| (std::array::from_fn(|i| lo[i].min(p[i])), std::array::from_fn(|i| hi[i].max(p[i]))))
    }

    pub fn moved(&self, m: &Move) -> Mesh {
        let mut faces = self.faces.clone();
        if m.mirrors() {
            faces.iter_mut().for_each(|f| f.swap(1, 2));
        }
        Mesh { points: self.points.iter().map(|p| m.at(*p)).collect(), faces }
    }
}

/// How something is turned, resized and moved. Its directions stand below each other, one for each of
/// the axes before it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Move {
    pub axes: [D3; 3],
    pub to: D3,
}

impl Move {
    pub const NONE: Move = Move { axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], to: [0.0; 3] };

    pub fn scale(k: D3) -> Move {
        Move { axes: [[k[0], 0.0, 0.0], [0.0, k[1], 0.0], [0.0, 0.0, k[2]]], to: [0.0; 3] }
    }

    /// Round an axis against the clock, seen from its tip.
    pub fn turn(axis: D3, degrees: f64) -> Move {
        let (u, (s, c)) = (unit(axis), degrees.to_radians().sin_cos());
        // Quarters come out as quarters.
        let clean = |v: f64| if (v - v.round()).abs() < 1e-12 { v.round() } else { v };
        let (s, c) = (clean(s), clean(c));
        let axes = std::array::from_fn(|i| {
            let e: D3 = std::array::from_fn(|j| (i == j) as u32 as f64);
            add(add(by(e, c), by(cross(u, e), s)), by(u, u[i] * (1.0 - c)))
        });
        Move { axes, to: [0.0; 3] }
    }

    pub fn dir(&self, d: D3) -> D3 {
        std::array::from_fn(|i| (0..3).map(|j| d[j] * self.axes[j][i]).sum())
    }

    pub fn at(&self, p: D3) -> D3 {
        add(self.dir(p), self.to)
    }

    /// As much larger as a piece of it gets.
    pub fn volume(&self) -> f64 {
        dot(self.axes[0], cross(self.axes[1], self.axes[2]))
    }

    pub fn mirrors(&self) -> bool {
        self.volume() < 0.0
    }

    /// Which way a surface faces after it: not where its direction goes, if it gets narrower one way.
    pub fn facing(&self, n: D3) -> D3 {
        let [a, b, c] = self.axes;
        let k = if self.mirrors() { -1.0 } else { 1.0 };
        let of = [cross(b, c), cross(c, a), cross(a, b)];
        unit(std::array::from_fn(|i| k * (0..3).map(|j| n[j] * of[j][i]).sum::<f64>()))
    }

    /// The same around another place.
    pub fn around(self, p: D3) -> Move {
        Move { to: add(self.to, sub(p, self.dir(p))), ..self }
    }
}
