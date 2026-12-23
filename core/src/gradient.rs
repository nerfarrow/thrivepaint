//! From one colour to another, between two points, in seven shapes.

use crate::blend::{acc_of, px_of, Acc, BlendMode};
use crate::brush::{ink_px, Ink};
use crate::coverage::Mask;
use crate::geom::{Pt, Rect};
use crate::raster::{Raster, TILE};
use crate::Px;
use std::f64::consts::{PI, TAU};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Kind {
    #[default]
    Linear,
    Reflected,
    Diamond,
    Radial,
    Conical,
    SpiralRight,
    SpiralLeft,
}

impl Kind {
    pub const ALL: [Kind; 7] = [Kind::Linear, Kind::Reflected, Kind::Diamond, Kind::Radial, Kind::Conical, Kind::SpiralRight, Kind::SpiralLeft];

    pub fn label(self) -> &'static str {
        match self {
            Kind::Linear => "Linear",
            Kind::Reflected => "Linear (reflected)",
            Kind::Diamond => "Diamond",
            Kind::Radial => "Radial",
            Kind::Conical => "Conical",
            Kind::SpiralRight => "Spiral (clockwise)",
            Kind::SpiralLeft => "Spiral (counter-clockwise)",
        }
    }
}

/// What happens past the ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Repeat {
    #[default]
    No,
    Wrapped,
    Reflected,
}

impl Repeat {
    pub const ALL: [Repeat; 3] = [Repeat::No, Repeat::Wrapped, Repeat::Reflected];

    pub fn label(self) -> &'static str {
        match self {
            Repeat::No => "No repeat",
            Repeat::Wrapped => "Repeat wrapped",
            Repeat::Reflected => "Repeat reflected",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Gradient {
    pub a: Pt,
    pub b: Pt,
    pub kind: Kind,
    pub repeat: Repeat,
    pub from: Px,
    pub to: Px,
    /// Only fades what is there, by the two colours' alpha.
    pub fade: bool,
    pub smooth: bool,
}

impl Gradient {
    /// How far along a place is, before repeating.
    #[inline]
    fn raw(&self, x: f64, y: f64) -> f64 {
        let (dx, dy) = (self.b.x - self.a.x, self.b.y - self.a.y);
        let len2 = (dx * dx + dy * dy).max(1e-9);
        let (px, py) = (x - self.a.x, y - self.a.y);
        let along = (px * dx + py * dy) / len2;
        let across = (py * dx - px * dy) / len2;
        let turn = || across.atan2(along);
        match self.kind {
            Kind::Linear => along,
            Kind::Reflected => along.abs(),
            Kind::Diamond => along.abs() + across.abs(),
            Kind::Radial => along.hypot(across),
            Kind::Conical => turn().abs() / PI,
            Kind::SpiralRight => along.hypot(across) - turn().rem_euclid(TAU) / TAU,
            Kind::SpiralLeft => along.hypot(across) - (-turn()).rem_euclid(TAU) / TAU,
        }
    }

    /// How far from the first colour to the second a place is.
    #[inline]
    pub fn at(&self, x: f64, y: f64) -> f64 {
        let t = self.raw(x, y);
        match self.repeat {
            Repeat::No => t.clamp(0.0, 1.0),
            Repeat::Wrapped => t.rem_euclid(1.0),
            Repeat::Reflected => 1.0 - (t.rem_euclid(2.0) - 1.0).abs(),
        }
    }

    /// The same, with the hard edges of a repeat or a spiral smoothed.
    #[inline]
    fn soft(&self, x: f64, y: f64) -> f64 {
        let t = self.at(x, y);
        if !self.smooth || self.repeat == Repeat::No && !matches!(self.kind, Kind::SpiralRight | Kind::SpiralLeft) {
            return t;
        }
        let far = [(-0.5, -0.5), (0.5, -0.5), (-0.5, 0.5), (0.5, 0.5)].iter().any(|(i, j)| (self.at(x + i, y + j) - t).abs() > 0.2);
        if !far {
            return t;
        }
        (0..16).map(|i| self.at(x + (i % 4) as f64 / 4.0 - 0.375, y + (i / 4) as f64 / 4.0 - 0.375)).sum::<f64>() / 16.0
    }

    /// Draws it over `area` of a layer that is as it was in `base`.
    pub fn draw(&self, to: &mut Raster, base: &Raster, area: Rect, mode: Option<BlendMode>, only: Option<&Mask>) {
        let (c0, c1) = (acc_of(self.from), acc_of(self.to));
        // Nothing shows through: no blending to do.
        let plain = !self.fade && self.from[3] == 255 && self.to[3] == 255 && matches!(mode, None | Some(BlendMode::Normal));
        let (p0, p1) = (self.from.map(f32::from), self.to.map(f32::from));
        to.edit(area, |x, y, row| {
            let (mut sel, mut old) = ([255u8; TILE], [[0u8; 4]; TILE]);
            let n = row.len();
            if let Some(m) = only {
                m.read_row(x, y, &mut sel[..n]);
            }
            base.read_row(x, y, &mut old[..n]);
            for i in 0..n {
                let k = sel[i] as f32 / 255.0;
                if k == 0.0 {
                    row[i] = old[i];
                    continue;
                }
                let xi = x + i as i32;
                let t = self.soft(xi as f64 + 0.5, y as f64 + 0.5) as f32;
                // A touch of noise, or wide ones show bands.
                let noise = if self.smooth && t > 0.0 && t < 1.0 { grain(xi, y) / 255.0 } else { 0.0 };
                if plain && k >= 1.0 {
                    let c = |j: usize| (p0[j] + (p1[j] - p0[j]) * t + noise * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
                    row[i] = [c(0), c(1), c(2), 255];
                } else if self.fade {
                    let (a0, a1) = (self.from[3] as f32 / 255.0, 1.0 - self.to[3] as f32 / 255.0);
                    let much = (a0 + (a1 - a0) * t) * k + 1.0 - k;
                    let a = (old[i][3] as f32 * much + noise * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
                    row[i] = if a == 0 { [0; 4] } else { [old[i][0], old[i][1], old[i][2], a] };
                } else {
                    let c: Acc = std::array::from_fn(|j| (c0[j] + (c1[j] - c0[j]) * t + if j < 3 { noise } else { 0.0 }).max(0.0));
                    let c = px_of(c);
                    row[i] = ink_px(mode.map_or(Ink::Overwrite(c), |m| Ink::Paint(c, m)), old[i], k);
                }
            }
        });
        to.tidy(area);
    }
}

/// Noise from -0.5 to 0.5 that is the same every time.
#[inline]
fn grain(x: i32, y: i32) -> f32 {
    // Interleaved gradient noise (Jimenez): even over small areas, so it doesn't look dirty.
    let v = 0.06711056 * x as f32 + 0.00583715 * y as f32;
    (52.982918 * v.fract()).fract() - 0.5
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::pt;

    const K: Px = [0, 0, 0, 255];
    const W: Px = [255; 4];

    fn go(kind: Kind, repeat: Repeat, fade: bool) -> Raster {
        let base = Raster::filled(200, 200, [200, 100, 50, 255]);
        let mut r = base.clone();
        let g = Gradient { a: pt(100.0, 100.0), b: pt(150.0, 100.0), kind, repeat, from: K, to: W, fade, smooth: true };
        g.draw(&mut r, &base, base.bounds(), Some(BlendMode::Normal), None);
        r
    }

    #[test]
    fn seven_shapes() {
        let near = |p: Px, v: i32| (p[0] as i32 - v).abs() <= 4;
        let r = go(Kind::Linear, Repeat::No, false);
        assert!(r.get(20, 5) == K && r.get(180, 190) == W && near(r.get(125, 30), 130), "{:?}", r.get(125, 30));
        let r = go(Kind::Reflected, Repeat::No, false);
        assert!(near(r.get(75, 30), 125) && r.get(20, 30) == W);
        let r = go(Kind::Diamond, Repeat::No, false);
        assert!(near(r.get(112, 112), 128) && near(r.get(100, 125), 130));
        let r = go(Kind::Radial, Repeat::No, false);
        assert!(near(r.get(100, 125), 130) && r.get(140, 140) == W);
        let r = go(Kind::Conical, Repeat::No, false);
        assert!(near(r.get(199, 100), 0) && near(r.get(100, 199), 127) && near(r.get(5, 100), 254));
        // Wrapped starts over, reflected comes back.
        assert!(near(go(Kind::Linear, Repeat::Wrapped, false).get(160, 50), 54));
        assert!(near(go(Kind::Linear, Repeat::Reflected, false).get(160, 50), 201));
        let (l, r) = (go(Kind::SpiralLeft, Repeat::No, false), go(Kind::SpiralRight, Repeat::No, false));
        assert!((20..180).all(|x| l.get(x, 70)[0].abs_diff(r.get(x, 129)[0]) < 6));
    }

    #[test]
    fn fading_only_takes_alpha() {
        let r = go(Kind::Linear, Repeat::No, true);
        assert_eq!((r.get(50, 50), r.get(190, 50)), ([200, 100, 50, 255], [0; 4]));
        let p = r.get(125, 50);
        assert!(p[..3] == [200, 100, 50] && p[3].abs_diff(125) < 4, "{p:?}");
    }
}
