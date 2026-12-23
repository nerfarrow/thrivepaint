//! Moving, turning and stretching: the frame with handles round what is being moved,
//! and the pixels that float over the layer until they are put down.

use crate::blend::{acc_of, lit_of, over, px_of, unlit, BlendMode};
use crate::coverage::Mask;
use crate::document::Document;
use crate::geom::{pt, Affine, Mods, Pt, Rect};
use crate::model::Figure;
use crate::raster::Raster;
use crate::selection::Selection;
use crate::Px;
use std::sync::Arc;

/// Which way a picture is worked out at a size or angle its pixels don't fall on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Sampling {
    Nearest,
    Bilinear,
    #[default]
    Bicubic,
    Lanczos,
}

impl Sampling {
    pub const ALL: [Sampling; 4] = [Sampling::Lanczos, Sampling::Bicubic, Sampling::Bilinear, Sampling::Nearest];

    pub fn label(self) -> &'static str {
        match self {
            Sampling::Nearest => "Nearest Neighbor",
            Sampling::Bilinear => "Bilinear",
            Sampling::Bicubic => "Bicubic",
            Sampling::Lanczos => "Lanczos",
        }
    }
}

/// The box round something being moved: where it started and where it is now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    /// The corners it started with.
    pub from: (Pt, Pt),
    pub centre: Pt,
    /// Stretch across and down; below zero it is mirrored.
    pub sx: f64,
    pub sy: f64,
    pub angle: f64,
    /// What it turns round, as a place in what it started as.
    pub pivot: Pt,
}

/// What part of the frame the pointer has hold of. `Nub` says which side: -1, 0 or 1 each way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Grip {
    Move,
    Turn,
    /// The cross it turns round.
    Pivot,
    Nub(i8, i8),
}

impl Frame {
    pub fn new(from: (Pt, Pt)) -> Frame {
        let centre = from.0.mid(from.1);
        Frame { from, centre, sx: 1.0, sy: 1.0, angle: 0.0, pivot: centre }
    }

    fn size(&self) -> (f64, f64) {
        ((self.from.1.x - self.from.0.x).max(1e-3), (self.from.1.y - self.from.0.y).max(1e-3))
    }

    pub fn affine(&self) -> Affine {
        let c = self.from.0.mid(self.from.1);
        let mut m = Affine::translate(-c.x, -c.y).then(Affine::scale(self.sx, self.sy));
        if self.angle != 0.0 {
            m = m.then(Affine::rotate(self.angle));
        }
        m.then(Affine::translate(self.centre.x, self.centre.y))
    }

    /// Where a handle is. (-1, -1) is the corner that started top left, (0, 0) the middle.
    pub fn nub(&self, i: i8, j: i8) -> Pt {
        let (w, h) = self.size();
        let c = self.from.0.mid(self.from.1);
        self.affine().apply(pt(c.x + i as f64 * w / 2.0, c.y + j as f64 * h / 2.0))
    }

    /// The cross it turns round, where it is now.
    pub fn pivot_at(&self) -> Pt {
        self.affine().apply(self.pivot)
    }

    pub const NUBS: [(i8, i8); 8] = [(-1, -1), (1, -1), (1, 1), (-1, 1), (0, -1), (1, 0), (0, 1), (-1, 0)];

    /// What the pointer would take hold of at `p`; `reach` is how near a handle counts as on it.
    pub fn grip(&self, p: Pt, reach: f64) -> Option<Grip> {
        for (i, j) in Frame::NUBS {
            if self.nub(i, j).dist(p) <= reach {
                return Some(Grip::Nub(i, j));
            }
        }
        if self.pivot_at().dist(p) <= reach {
            return Some(Grip::Pivot);
        }
        let local = self.affine().inverse()?.apply(p);
        let (a, b) = self.from;
        if local.x >= a.x && local.x <= b.x && local.y >= a.y && local.y <= b.y {
            return Some(Grip::Move);
        }
        // A strip round the outside is where it turns; further out is nothing.
        let (wide_x, wide_y) = (reach * 4.0 / self.sx.abs(), reach * 4.0 / self.sy.abs());
        let near = local.x >= a.x - wide_x && local.x <= b.x + wide_x && local.y >= a.y - wide_y && local.y <= b.y + wide_y;
        near.then_some(Grip::Turn)
    }

    /// The frame after dragging `grip` from `start` to `p`, given how it was when the drag began.
    /// Shift: straight moves, 15-degree turns, and the same shape while stretching.
    /// Alt: stretches both ways from the middle.
    pub fn dragged(&self, grip: Grip, start: Pt, p: Pt, mods: Mods) -> Frame {
        let steady = mods.shift;
        let mut f = *self;
        match grip {
            Grip::Move => {
                let mut d = p - start;
                if steady {
                    if d.x.abs() > d.y.abs() { d.y = 0.0 } else { d.x = 0.0 }
                }
                f.centre = self.centre + pt(d.x.round(), d.y.round());
            }
            Grip::Turn => {
                let round = self.pivot_at();
                let at = |q: Pt| (q.y - round.y).atan2(q.x - round.x);
                f.angle = self.angle + at(p) - at(start);
                if steady {
                    let step = 15f64.to_radians();
                    f.angle = (f.angle / step).round() * step;
                }
                f.centre = round + Affine::rotate(f.angle - self.angle).apply(self.centre - round);
            }
            Grip::Pivot => {
                if let Some(back) = self.affine().inverse() {
                    f.pivot = back.apply(p);
                }
            }
            Grip::Nub(i, j) => {
                let (w, h) = self.size();
                // What stays put: the corner across, or with Alt the middle.
                let (hold, k) = if mods.alt { (self.centre, 2.0) } else { (self.nub(-i, -j), 1.0) };
                let back = Affine::rotate(-self.angle);
                // From there to the pointer, as if it weren't turned.
                let mut d = back.apply(p - start) + back.apply(self.nub(i, j) - hold);
                if self.angle == 0.0 {
                    // Not turned: the edges land on whole pixels.
                    d = pt((hold.x + d.x).round() - hold.x, (hold.y + d.y).round() - hold.y);
                }
                if i != 0 {
                    f.sx = d.x * k * i as f64 / w;
                }
                if j != 0 {
                    f.sy = d.y * k * j as f64 / h;
                }
                if steady {
                    let (kx, ky) = (f.sx / self.sx, f.sy / self.sy);
                    let k = if i == 0 { ky } else if j == 0 { kx } else if kx.abs() > ky.abs() { kx } else { ky };
                    (f.sx, f.sy) = (self.sx * k, self.sy * k);
                }
                let least = |s: f64, size: f64| if s.abs() * size < 1.0 { s.signum() / size } else { s };
                (f.sx, f.sy) = (least(f.sx, w), least(f.sy, h));
                if mods.alt {
                    return f;
                }
                let reach = Affine::rotate(self.angle).apply(pt(i as f64 * f.sx * w / 2.0, j as f64 * f.sy * h / 2.0));
                f.centre = hold + reach;
            }
        }
        f
    }
}

/// Pixels lifted off a layer (or pasted): still loose, so they can be moved again.
#[derive(Clone)]
pub struct Floating {
    /// Which layer they belong to.
    pub layer: usize,
    /// The layer without them.
    pub base: Raster,
    /// The layer as it was before they were lifted, to put back exactly if they end up where they were.
    whole: Option<Raster>,
    pixels: Arc<Pixels>,
    pub frame: Frame,
    /// The selection as it was when they were lifted.
    selection: Option<Arc<Selection>>,
    /// The 3D model they are, if that is all there was and all of it was lifted.
    model: Option<Arc<Figure>>,
    /// The one whose surface they lie on, as it was without them.
    pub(crate) on: Option<Arc<Figure>>,
    /// Pixels are mixed as light when resampled (Paint.NET's "Gamma Corrected"), not as the
    /// numbers they are stored as.
    pub linear: bool,
}

struct Pixels {
    /// Where the top left pixel was.
    at: (i32, i32),
    w: i32,
    h: i32,
    px: Vec<Px>,
}

impl Floating {
    /// What is selected of the layer being worked on.
    pub fn of(doc: &Document) -> Floating {
        let model = doc.layer().figure().filter(|_| doc.selection.is_none()).cloned();
        Floating { model, ..Floating::lift(doc.active, &doc.layer().px, doc.selection.clone()) }
    }

    /// The model where it is now, `px` being what its layer looks like.
    pub fn model(&self, px: &Raster) -> Option<Arc<Figure>> {
        let m = self.frame.affine();
        self.model.as_ref()?.through(&m, px, m.whole_pixel_move().is_some()).map(Arc::new)
    }

    /// Takes what is selected (or, with nothing selected, all of it) off a layer.
    pub fn lift(layer: usize, from: &Raster, selection: Option<Arc<Selection>>) -> Floating {
        let mask = selection.as_ref().map(|s| s.mask());
        let area = mask.map_or(from.bounds(), |m| m.area);
        let mut base = from.clone();
        let mut px = vec![[0; 4]; (area.w() * area.h()) as usize];
        for (y, row) in (area.y0..).zip(px.chunks_mut(area.w().max(1) as usize)) {
            from.read_row(area.x0, y, row);
            if let Some(m) = mask {
                for (x, p) in (area.x0..).zip(row) {
                    p[3] = (p[3] as u32 * m.get(x, y) as u32 / 255) as u8;
                }
            }
        }
        base.edit(area, |x, y, row| {
            for (x, p) in (x..).zip(row) {
                let left = 255 - mask.map_or(255, |m| m.get(x, y)) as u32;
                p[3] = (p[3] as u32 * left / 255) as u8;
                if p[3] == 0 {
                    *p = [0; 4];
                }
            }
        });
        base.tidy(area);
        let frame = match &selection {
            Some(s) => Frame::new(s.extent()),
            None => Frame::new((pt(0.0, 0.0), pt(from.w as f64, from.h as f64))),
        };
        let pixels = Arc::new(Pixels { at: (area.x0, area.y0), w: area.w(), h: area.h(), px });
        Floating { layer, base, whole: Some(from.clone()), pixels, frame, selection, model: None, on: None, linear: true }
    }

    /// Something pasted: loose from the start, its top left at `at`.
    pub fn pasted(layer: usize, onto: &Raster, at: (i32, i32), w: u32, h: u32, px: Vec<Px>) -> Floating {
        let (w, h) = (w as i32, h as i32);
        let r = Rect::new(at.0, at.1, at.0 + w, at.1 + h);
        Floating {
            layer,
            base: onto.clone(),
            whole: None,
            pixels: Arc::new(Pixels { at, w, h, px }),
            frame: Frame::new((pt(r.x0 as f64, r.y0 as f64), pt(r.x1 as f64, r.y1 as f64))),
            selection: Selection::rect(r, onto.bounds()).map(Arc::new),
            model: None,
            on: None,
            linear: true,
        }
    }

    /// On the surface of a 3D model.
    pub(crate) fn onto(self, model: Arc<Figure>) -> Floating {
        Floating { on: Some(model), ..self }
    }

    /// From here on it is a copy that moves: what is there now stays on the layer.
    pub fn leave_copy(&mut self, how: Sampling) {
        self.base = self.put_down(how);
        self.whole = None;
        self.model = None;
    }

    /// The selection, moved along.
    pub fn selection(&self) -> Option<Arc<Selection>> {
        let s = self.selection.as_ref()?;
        s.moved(self.frame.affine()).map(Arc::new)
    }

    pub fn tile_ptrs(&self) -> impl Iterator<Item = usize> + '_ {
        self.base.tile_ptrs().chain(self.whole.iter().flat_map(|w| w.tile_ptrs()))
    }

    /// The part of the layer the pixels touch where they are now.
    pub fn landing(&self) -> Rect {
        let (p, m) = (&self.pixels, self.frame.affine());
        let corner = |x: i32, y: i32| m.apply(pt((p.at.0 + x) as f64, (p.at.1 + y) as f64));
        Rect::around([corner(0, 0), corner(p.w, 0), corner(p.w, p.h), corner(0, p.h)]).grow(2)
    }

    /// The layer with the pixels on it, as they are now.
    pub fn put_down(&self, how: Sampling) -> Raster {
        let m = self.frame.affine();
        if let (Some(whole), Some((0, 0))) = (&self.whole, m.whole_pixel_move()) {
            return whole.clone();
        }
        let mut out = self.base.clone();
        let p = &*self.pixels;
        let area = self.landing();
        let lit = self.linear;
        if let Some((dx, dy)) = m.whole_pixel_move() {
            let to = Rect::new(p.at.0 + dx, p.at.1 + dy, p.at.0 + dx + p.w, p.at.1 + dy + p.h);
            out.edit(to, |x, y, row| {
                let from = ((y - to.y0) * p.w + x - to.x0) as usize;
                for (o, s) in row.iter_mut().zip(&p.px[from..]) {
                    *o = px_of(over(BlendMode::Normal, acc_of(*o), *s, 1.0));
                }
            });
        } else if let Some(back) = m.inverse() {
            // Made smaller: look at several spots inside each pixel, or lines would drop out.
            let spots = |k: f64| if how == Sampling::Nearest { 1 } else { (1.0 / k.abs().max(0.05)).ceil().clamp(1.0, 8.0) as i32 };
            let (nx, ny) = (spots(self.frame.sx), spots(self.frame.sy));
            let n = (nx * ny) as f32;
            out.edit(area, |x, y, row| {
                for (x, o) in (x..).zip(row) {
                    let mut sum = [0.0f32; 4];
                    for s in 0..nx * ny {
                        let at = pt(x as f64 + ((s % nx) as f64 + 0.5) / nx as f64, y as f64 + ((s / nx) as f64 + 0.5) / ny as f64);
                        let q = back.apply(at);
                        let c = p.sample(q.x - p.at.0 as f64, q.y - p.at.1 as f64, how, lit);
                        for i in 0..4 {
                            sum[i] += c[i] / n;
                        }
                    }
                    if lit {
                        sum = unlit(sum);
                    }
                    if sum[3] > 0.0 {
                        let u = acc_of(*o);
                        *o = px_of(std::array::from_fn(|i| sum[i] + u[i] * (1.0 - sum[3].min(1.0))));
                    }
                }
            });
        }
        out.tidy(area);
        out
    }
}

impl Pixels {
    #[inline]
    fn at(&self, x: i32, y: i32, lit: bool) -> [f32; 4] {
        if x < 0 || y < 0 || x >= self.w || y >= self.h {
            return [0.0; 4];
        }
        let p = self.px[(y * self.w + x) as usize];
        if lit { lit_of(p) } else { acc_of(p) }
    }

    fn sample(&self, x: f64, y: f64, how: Sampling, lit: bool) -> [f32; 4] {
        if x < -2.0 || y < -2.0 || x > self.w as f64 + 2.0 || y > self.h as f64 + 2.0 {
            return [0.0; 4];
        }
        if how == Sampling::Nearest {
            return self.at(x.floor() as i32, y.floor() as i32, lit);
        }
        let (fx, fy) = ((x - 0.5).floor(), (y - 0.5).floor());
        let (tx, ty) = (x - 0.5 - fx, y - 0.5 - fy);
        let (ix, iy) = (fx as i32, fy as i32);
        let reach = match how {
            Sampling::Bilinear => 1,
            Sampling::Bicubic => 2,
            _ => 3,
        };
        let mut out = [0.0f32; 4];
        for j in 1 - reach..=reach {
            let wy = weight(how, j as f64 - ty);
            for i in 1 - reach..=reach {
                let k = (wy * weight(how, i as f64 - tx)) as f32;
                let c = self.at(ix + i, iy + j, lit);
                for n in 0..4 {
                    out[n] += c[n] * k;
                }
            }
        }
        // The sharper ones overshoot; colour can't be more than its alpha.
        out[3] = out[3].clamp(0.0, 1.0);
        for n in 0..3 {
            out[n] = out[n].clamp(0.0, out[3]);
        }
        out
    }
}

/// How much a pixel `d` away counts.
pub fn weight(how: Sampling, d: f64) -> f64 {
    let d = d.abs();
    match how {
        Sampling::Nearest => (d <= 0.5) as u8 as f64,
        Sampling::Bilinear => (1.0 - d).max(0.0),
        // Catmull-Rom.
        Sampling::Bicubic if d < 1.0 => (1.5 * d - 2.5) * d * d + 1.0,
        Sampling::Bicubic if d < 2.0 => ((-0.5 * d + 2.5) * d - 4.0) * d + 2.0,
        Sampling::Lanczos if d < 1e-9 => 1.0,
        Sampling::Lanczos if d < 3.0 => {
            let p = std::f64::consts::PI * d;
            3.0 * p.sin() * (p / 3.0).sin() / (p * p)
        }
        _ => 0.0,
    }
}

/// A selection's mask kept on a picture: used by tools that only touch what is selected.
pub fn keep_inside(px: &mut Raster, mask: &Mask) {
    px.edit(px.bounds(), |x, y, row| {
        for (x, p) in (x..).zip(row) {
            p[3] = (p[3] as u32 * mask.get(x, y) as u32 / 255) as u8;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Px = [255, 0, 0, 255];
    const SHIFT: Mods = Mods { shift: true, ctrl: false, alt: false };

    fn card() -> Raster {
        let mut r = Raster::filled(100, 100, [255; 4]);
        r.edit(Rect::new(20, 20, 40, 30), |_, _, row| row.fill(RED));
        r
    }

    fn lift() -> Floating {
        Floating::lift(0, &card(), Selection::rect(Rect::new(20, 20, 40, 30), Rect::sized(100, 100)).map(Arc::new))
    }

    #[test]
    fn whole_moves_are_exact_and_back_is_untouched() {
        let mut f = lift();
        assert_eq!(f.put_down(Sampling::Bicubic).to_pixels(), card().to_pixels());
        f.frame = f.frame.dragged(Grip::Move, pt(25.0, 25.0), pt(55.4, 64.6), Mods::default());
        let r = f.put_down(Sampling::Bicubic);
        assert_eq!((r.get(50, 60), r.get(69, 69), r.get(70, 69), r.get(25, 25)), (RED, RED, [255; 4], [0; 4]));
        assert_eq!(f.selection().unwrap().bounds(), Rect::new(50, 60, 70, 70));
    }

    #[test]
    fn stretching_holds_the_other_corner() {
        let f0 = lift().frame;
        let f = f0.dragged(Grip::Nub(1, 1), pt(40.0, 30.0), pt(60.0, 40.0), Mods::default());
        assert_eq!((f.nub(-1, -1), f.nub(1, 1)), (pt(20.0, 20.0), pt(60.0, 40.0)));
        let f = f0.dragged(Grip::Nub(1, 1), pt(40.0, 30.0), pt(60.0, 31.0), SHIFT);
        assert_eq!((f.sx, f.sy), (2.0, 2.0));
        // Past the other side it comes out mirrored.
        let f = f0.dragged(Grip::Nub(1, 0), pt(40.0, 25.0), pt(10.0, 25.0), Mods::default());
        assert_eq!((f.nub(-1, 0), f.nub(1, 0)), (pt(20.0, 25.0), pt(10.0, 25.0)));
        let mut l = lift();
        l.frame = f0.dragged(Grip::Nub(1, 1), pt(40.0, 30.0), pt(60.0, 40.0), Mods::default());
        for how in Sampling::ALL {
            let r = l.put_down(how);
            let close = |p: Px, q: Px| (0..4).all(|i| p[i].abs_diff(q[i]) < 4);
            assert!(close(r.get(40, 30), RED) && close(r.get(70, 30), [255; 4]), "{how:?} {:?}", r.get(40, 30));
        }
    }

    #[test]
    fn turning_a_quarter() {
        let mut l = lift();
        l.frame = l.frame.dragged(Grip::Turn, pt(50.0, 25.0), pt(30.2, 60.0), SHIFT);
        assert!((l.frame.angle.to_degrees() - 90.0).abs() < 1e-9);
        let r = l.put_down(Sampling::Bilinear);
        assert_eq!((r.get(30, 16), r.get(30, 34), r.get(22, 25)), (RED, RED, [0; 4]));
        assert_eq!(l.frame.grip(l.frame.nub(0, 1), 3.0), Some(Grip::Nub(0, 1)));
        assert_eq!(l.frame.grip(pt(30.0, 25.0), 3.0), Some(Grip::Pivot));
        assert_eq!(l.frame.grip(pt(32.0, 31.0), 1.0), Some(Grip::Move));
        assert_eq!(l.frame.grip(pt(30.0, 39.0), 1.5), Some(Grip::Turn));
        assert_eq!(l.frame.grip(pt(90.0, 90.0), 3.0), None);
        // Round another point: a quarter turn about the bottom right corner.
        let f = lift().frame.dragged(Grip::Pivot, pt(30.0, 25.0), pt(40.0, 30.0), Mods::default());
        let f = f.dragged(Grip::Turn, pt(50.0, 30.0), pt(40.0, 40.0), SHIFT);
        assert!(f.nub(1, 1).dist(pt(40.0, 30.0)) < 1e-9 && f.nub(-1, -1).dist(pt(50.0, 10.0)) < 1e-9);
        // From the middle, with Alt.
        let alt = Mods { alt: true, ..Mods::default() };
        let f = lift().frame.dragged(Grip::Nub(1, 1), pt(40.0, 30.0), pt(50.0, 35.0), alt);
        assert_eq!((f.nub(-1, -1), f.nub(1, 1)), (pt(10.0, 15.0), pt(50.0, 35.0)));
    }
}
