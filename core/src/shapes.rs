//! The outlines the Shapes tool draws. Each is made at the size asked for, so that round
//! corners and thick lines keep their proportions, and fills the whole box.

use crate::geom::{pt, Pt};
use crate::selection::{ellipse_outline, union};
use std::f64::consts::{PI, TAU};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ShapeKind {
    #[default]
    Rectangle,
    RoundedRectangle,
    Ellipse,
    Diamond,
    Trapezoid,
    Parallelogram,
    Triangle,
    RightTriangle,
    Pentagon,
    Hexagon,
    Heptagon,
    Octagon,
    Star3,
    Star4,
    Star5,
    Star6,
    Arrow,
    NotchedArrow,
    PentagonArrow,
    ChevronArrow,
    RectangleCallout,
    RoundedCallout,
    EllipseCallout,
    CloudCallout,
    Lightning,
    CheckMark,
    Multiply,
    Gear,
    Heart,
}
use ShapeKind::*;

impl ShapeKind {
    /// In groups, as the list shows them.
    pub const GROUPS: [(&'static str, &'static [ShapeKind]); 5] = [
        ("Basic", &[Rectangle, RoundedRectangle, Ellipse, Diamond, Trapezoid, Parallelogram, Triangle, RightTriangle]),
        ("Polygons and Stars", &[Pentagon, Hexagon, Heptagon, Octagon, Star3, Star4, Star5, Star6]),
        ("Arrows", &[Arrow, NotchedArrow, PentagonArrow, ChevronArrow]),
        ("Callouts", &[RectangleCallout, RoundedCallout, EllipseCallout, CloudCallout]),
        ("Symbols", &[Lightning, CheckMark, Multiply, Gear, Heart]),
    ];

    pub fn all() -> impl Iterator<Item = ShapeKind> {
        ShapeKind::GROUPS.into_iter().flat_map(|g| g.1.iter().copied())
    }

    pub fn label(self) -> &'static str {
        match self {
            Rectangle => "Rectangle",
            RoundedRectangle => "Rounded Rectangle",
            Ellipse => "Ellipse",
            Diamond => "Diamond",
            Trapezoid => "Trapezoid",
            Parallelogram => "Parallelogram",
            Triangle => "Triangle",
            RightTriangle => "Right Triangle",
            Pentagon => "Pentagon",
            Hexagon => "Hexagon",
            Heptagon => "Heptagon",
            Octagon => "Octagon",
            Star3 => "Three-Point Star",
            Star4 => "Four-Point Star",
            Star5 => "Five-Point Star",
            Star6 => "Six-Point Star",
            Arrow => "Arrow",
            NotchedArrow => "Notched Arrow",
            PentagonArrow => "Pentagon Arrow",
            ChevronArrow => "Chevron Arrow",
            RectangleCallout => "Rectangular Callout",
            RoundedCallout => "Rounded Rectangle Callout",
            EllipseCallout => "Ellipse Callout",
            CloudCallout => "Cloud Callout",
            Lightning => "Lightning Bolt",
            CheckMark => "Check Mark",
            Multiply => "Multiply",
            Gear => "Gear",
            Heart => "Heart",
        }
    }

    /// The outline in a box this big, its top left at 0, 0. `corner` is how round a Rounded
    /// Rectangle's corners are.
    pub fn outline(self, w: f64, h: f64, corner: f64) -> Vec<Vec<Pt>> {
        // Corners given as parts of the box.
        let of = |v: &[(f64, f64)]| vec![v.iter().map(|(x, y)| pt(x * w, y * h)).collect::<Vec<_>>()];
        let short = w.min(h);
        match self {
            Rectangle => of(&[(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]),
            RoundedRectangle => vec![rounded(0.0, 0.0, w, h, corner)],
            Ellipse => vec![ellipse_outline(pt(0.0, 0.0), pt(w, h))],
            Diamond => of(&[(0.5, 0.0), (1.0, 0.5), (0.5, 1.0), (0.0, 0.5)]),
            Trapezoid => of(&[(0.25, 0.0), (0.75, 0.0), (1.0, 1.0), (0.0, 1.0)]),
            Parallelogram => of(&[(0.25, 0.0), (1.0, 0.0), (0.75, 1.0), (0.0, 1.0)]),
            Triangle => of(&[(0.5, 0.0), (1.0, 1.0), (0.0, 1.0)]),
            RightTriangle => of(&[(0.0, 0.0), (1.0, 1.0), (0.0, 1.0)]),
            Pentagon => fit(star(5, 1.0), w, h),
            Hexagon => fit((0..6).map(|i| round_at(i as f64 / 6.0, 1.0)).collect(), w, h),
            Heptagon => fit(star(7, 1.0), w, h),
            Octagon => fit((0..8).map(|i| round_at((i as f64 + 0.5) / 8.0, 1.0)).collect(), w, h),
            Star3 => fit(star(3, 0.25), w, h),
            Star4 => fit(star(4, 0.38), w, h),
            Star5 => fit(star(5, 0.381966), w, h),
            Star6 => fit(star(6, 0.57735), w, h),
            Arrow => {
                let head = (w - (h * 0.6).min(w)).max(0.0);
                vec![vec![pt(0.0, h * 0.28), pt(head, h * 0.28), pt(head, 0.0), pt(w, h * 0.5), pt(head, h), pt(head, h * 0.72), pt(0.0, h * 0.72)]]
            }
            NotchedArrow => {
                let head = (w - (h * 0.6).min(w)).max(0.0);
                let notch = (h * 0.264).min(head);
                vec![vec![pt(0.0, h * 0.28), pt(head, h * 0.28), pt(head, 0.0), pt(w, h * 0.5), pt(head, h), pt(head, h * 0.72), pt(0.0, h * 0.72), pt(notch, h * 0.5)]]
            }
            PentagonArrow => {
                let head = (w - (h * 0.5).min(w)).max(0.0);
                vec![vec![pt(0.0, 0.0), pt(head, 0.0), pt(w, h * 0.5), pt(head, h), pt(0.0, h)]]
            }
            ChevronArrow => {
                let deep = (h * 0.5).min(w * 0.5);
                vec![vec![pt(0.0, 0.0), pt(w - deep, 0.0), pt(w, h * 0.5), pt(w - deep, h), pt(0.0, h), pt(deep, h * 0.5)]]
            }
            RectangleCallout => with_tail(vec![pt(0.0, 0.0), pt(w, 0.0), pt(w, h * 0.75), pt(0.0, h * 0.75)], w, h),
            RoundedCallout => with_tail(rounded(0.0, 0.0, w, h * 0.75, short * 0.16), w, h),
            EllipseCallout => with_tail(ellipse_outline(pt(0.0, 0.0), pt(w, h * 0.78)), w, h),
            CloudCallout => cloud(w, h),
            Lightning => of(&[(0.39, 0.0), (0.595, 0.28), (0.51, 0.315), (0.78, 0.555), (0.7, 0.59), (1.0, 1.0), (0.46, 0.685), (0.555, 0.64), (0.235, 0.435), (0.35, 0.385), (0.0, 0.18)]),
            CheckMark => of(&[(0.0, 0.56), (0.15, 0.4), (0.36, 0.65), (0.83, 0.0), (1.0, 0.14), (0.38, 1.0)]),
            Multiply => {
                let t = 0.2;
                of(&[(t, 0.0), (0.5, 0.5 - t), (1.0 - t, 0.0), (1.0, t), (0.5 + t, 0.5), (1.0, 1.0 - t), (1.0 - t, 1.0), (0.5, 0.5 + t), (t, 1.0), (0.0, 1.0 - t), (0.5 - t, 0.5), (0.0, t)])
            }
            Gear => gear(w, h),
            Heart => heart(w, h),
        }
    }
}

/// A place on a circle round 0, 0, `turn` being how far round from the right (1 is all the way).
fn round_at(turn: f64, r: f64) -> Pt {
    let (s, c) = (turn * TAU).sin_cos();
    pt(r * c, r * s)
}

/// Points at the top and then every n-th of the way round, with dents `inner` out between them.
fn star(n: usize, inner: f64) -> Vec<Pt> {
    (0..n)
        .flat_map(|i| {
            let at = |k: f64| k / n as f64 - 0.25;
            let tip = round_at(at(i as f64), 1.0);
            if inner < 1.0 { vec![tip, round_at(at(i as f64 + 0.5), inner)] } else { vec![tip] }
        })
        .collect()
}

/// Stretched to fill the box.
fn fit(v: Vec<Pt>, w: f64, h: f64) -> Vec<Vec<Pt>> {
    let (mut a, mut b) = (pt(f64::MAX, f64::MAX), pt(f64::MIN, f64::MIN));
    for p in &v {
        a = pt(a.x.min(p.x), a.y.min(p.y));
        b = pt(b.x.max(p.x), b.y.max(p.y));
    }
    vec![v.into_iter().map(|p| pt((p.x - a.x) / (b.x - a.x) * w, (p.y - a.y) / (b.y - a.y) * h)).collect()]
}

/// Adds the bit of an ellipse round `c` from one angle to another, 1 being all the way round.
fn arc(to: &mut Vec<Pt>, c: Pt, rx: f64, ry: f64, from: f64, till: f64) {
    let n = ((rx.max(ry).max(1.0) * 100.0).sqrt() * 2.3 * (till - from).abs()).ceil().clamp(3.0, 2000.0) as usize;
    for i in 0..=n {
        let p = round_at(from + (till - from) * i as f64 / n as f64, 1.0);
        to.push(pt(c.x + p.x * rx, c.y + p.y * ry));
    }
}

fn rounded(x0: f64, y0: f64, x1: f64, y1: f64, r: f64) -> Vec<Pt> {
    let r = r.min((x1 - x0) / 2.0).min((y1 - y0) / 2.0);
    if r <= 0.01 {
        return vec![pt(x0, y0), pt(x1, y0), pt(x1, y1), pt(x0, y1)];
    }
    let mut v = vec![];
    for (c, from) in [(pt(x0 + r, y0 + r), 0.5), (pt(x1 - r, y0 + r), 0.75), (pt(x1 - r, y1 - r), 0.0), (pt(x0 + r, y1 - r), 0.25)] {
        arc(&mut v, c, r, r, from, from + 0.25);
    }
    v
}

/// A speech bubble: the body, and a tail to the bottom left.
fn with_tail(body: Vec<Pt>, w: f64, h: f64) -> Vec<Vec<Pt>> {
    union(&[clockwise(body), clockwise(vec![pt(w * 0.16, h * 0.6), pt(w * 0.42, h * 0.6), pt(w * 0.42, h * 0.745), pt(w * 0.14, h), pt(w * 0.16, h * 0.7)])])
}

fn clockwise(mut v: Vec<Pt>) -> Vec<Pt> {
    let twice: f64 = (0..v.len()).map(|i| (v[i], v[(i + 1) % v.len()])).map(|(a, b)| a.x * b.y - b.x * a.y).sum();
    if twice < 0.0 {
        v.reverse();
    }
    v
}

fn cloud(w: f64, h: f64) -> Vec<Vec<Pt>> {
    // Round the middle of the cloud, overlapping, then two smaller ones trailing off.
    let puffs = [
        (0.2, 0.36, 0.2, 0.2), (0.37, 0.2, 0.19, 0.2), (0.59, 0.19, 0.17, 0.19), (0.78, 0.27, 0.16, 0.18), (0.85, 0.46, 0.15, 0.19),
        (0.68, 0.6, 0.18, 0.17), (0.44, 0.62, 0.19, 0.17), (0.22, 0.54, 0.16, 0.17), (0.5, 0.4, 0.3, 0.25),
    ];
    let ring = |(x, y, rx, ry): (f64, f64, f64, f64)| ellipse_outline(pt((x - rx) * w, (y - ry) * h), pt((x + rx) * w, (y + ry) * h));
    let mut v = union(&puffs.map(ring));
    v.push(ring((0.24, 0.84, 0.06, 0.055)));
    v.push(ring((0.14, 0.96, 0.04, 0.04)));
    v
}

fn gear(w: f64, h: f64) -> Vec<Vec<Pt>> {
    const TEETH: usize = 8;
    let (c, rx, ry) = (pt(w / 2.0, h / 2.0), w / 2.0, h / 2.0);
    let mut v = vec![];
    for i in 0..TEETH {
        let at = |k: f64| (i as f64 + k) / TEETH as f64 - 0.25;
        arc(&mut v, c, rx, ry, at(-0.17), at(0.17));
        arc(&mut v, c, rx * 0.76, ry * 0.76, at(0.27), at(0.73));
    }
    // The hole runs the other way round.
    vec![v, ellipse_outline(pt(c.x - rx * 0.36, c.y - ry * 0.36), pt(c.x + rx * 0.36, c.y + ry * 0.36)).into_iter().rev().collect()]
}

fn heart(w: f64, h: f64) -> Vec<Vec<Pt>> {
    let n = ((w.max(h).max(1.0) * 100.0).sqrt() * 2.0).ceil().clamp(40.0, 4000.0) as usize;
    let v = (0..n)
        .map(|i| {
            let t = i as f64 / n as f64 * TAU - PI;
            pt(16.0 * t.sin().powi(3), -(13.0 * t.cos() - 5.0 * (2.0 * t).cos() - 2.0 * (3.0 * t).cos() - (4.0 * t).cos()))
        })
        .collect();
    fit(v, w, h)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coverage::Mask;
    use crate::geom::Rect;

    #[test]
    fn every_shape_fills_its_box() {
        assert_eq!(ShapeKind::all().count(), 29);
        for s in ShapeKind::all() {
            for (w, h) in [(120.0, 80.0), (60.0, 150.0)] {
                let o = s.outline(w, h, 10.0);
                let b = Rect::around(o.iter().flatten().copied());
                let near = |a: i32, b: f64| (a as f64 - b).abs() <= 1.5;
                assert!(b.x0.abs() <= 1 && b.y0.abs() <= 1 && near(b.x1, w) && near(b.y1, h), "{s:?} {w}×{h}: {b:?}");
                let m = Mask::fill(&o, Rect::sized(200, 200), true);
                let full: f64 = (0..200).flat_map(|y| (0..200).map(move |x| (x, y))).map(|(x, y)| m.get(x, y) as f64 / 255.0).sum();
                assert!(full > w * h * 0.15 && full <= w * h + 1.0, "{s:?} covers {full} of {}", w * h);
            }
        }
        let gear = Mask::fill(&Gear.outline(100.0, 100.0, 0.0), Rect::sized(100, 100), true);
        assert_eq!((gear.get(50, 50), gear.get(50, 20)), (0, 255));
    }
}
