//! Brush strokes. A stroke first collects how much paint covers each pixel, then the layer is
//! worked out afresh from how it was before the stroke. So crossing your own line with a
//! half-see-through colour doesn't make it darker until you let go and start another.

use crate::blend::{acc_of, over, px_of, BlendMode};
use crate::coverage::Mask;
use crate::flood::Like;
use crate::pattern::Fill;
use crate::geom::{pt, Pt, Rect};
use crate::raster::{Raster, TILE};
use crate::Px;
use rayon::prelude::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tip {
    /// Across, in pixels; parts of a pixel count.
    pub size: f64,
    /// 0 is soft all the way in, 1 has a crisp edge.
    pub hardness: f64,
    /// How far apart the dabs are, as a part of the size.
    pub spacing: f64,
    pub smooth: bool,
    /// The line runs as a curve through the places the pointer was ("Smoothed path"); off, it
    /// goes straight from one to the next, as the mouse or pen reported them.
    pub spline: bool,
}

/// What a stroke does to the pixels it covers.
#[derive(Clone, Copy, Debug)]
pub enum Ink {
    Paint(Px, BlendMode),
    /// Puts the colour there, see-through part included, instead of laying it over.
    Overwrite(Px),
    /// Takes away this much alpha, 1 being all of it.
    Erase(f32),
    /// Pixels like this color move towards `to`, each keeping what sets it apart.
    Recolor { like: Like, from: Px, to: Px },
}

/// Where a stroke takes its pixels from instead of using one colour, and how far off that is.
pub struct Source {
    pub px: Raster,
    pub by: (i32, i32),
    /// How see-through the copy is.
    pub alpha: u8,
}

/// How a pixel comes out when `k` of it is covered.
#[inline]
pub fn ink_px(ink: Ink, under: Px, k: f32) -> Px {
    if k <= 0.0 {
        return under;
    }
    match ink {
        // By far the most of any fill.
        Ink::Paint(c, BlendMode::Normal) if k >= 1.0 && c[3] == 255 => c,
        Ink::Paint(c, mode) => px_of(over(mode, acc_of(under), c, k)),
        Ink::Overwrite(c) => {
            if k >= 1.0 {
                return c;
            }
            let (u, c) = (acc_of(under), acc_of(c));
            px_of(std::array::from_fn(|i| u[i] + (c[i] - u[i]) * k))
        }
        Ink::Erase(much) => {
            match (under[3] as f32 * (1.0 - k * much) + 0.5) as u8 {
                0 => [0; 4],
                a => [under[0], under[1], under[2], a],
            }
        }
        Ink::Recolor { like, from, to } => {
            if !like.is(under) {
                return under;
            }
            let c: Px = std::array::from_fn(|i| (under[i] as i32 + to[i] as i32 - from[i] as i32).clamp(0, 255) as u8);
            ink_px(Ink::Overwrite(c), under, k)
        }
    }
}

pub struct Stroke {
    tip: Tip,
    w: i32,
    tw: usize,
    cover: Vec<Option<Box<[u8]>>>,
    clip: Rect,
    /// Everywhere this stroke has been.
    pub touched: Rect,
    points: Vec<Pt>,
    /// How hard a pen pressed at each of them: 1 for a mouse.
    pressed: Vec<f64>,
    /// How far the line has got, how hard it was pressed there, and how far it is to the next dab.
    end: Pt,
    end_pressed: f64,
    to_next: f64,
    /// Where the ink goes: on the pattern's dots. In between `gaps`, or nothing.
    fill: Fill,
    gaps: Option<Ink>,
}

/// Dabs closer together than this are drawn as one unbroken line: no bumps, and faster.
const UNBROKEN: f64 = 0.25;

impl Stroke {
    pub fn new(tip: Tip, w: u32, h: u32) -> Stroke {
        let (tw, th) = ((w as usize).div_ceil(TILE), (h as usize).div_ceil(TILE));
        Stroke {
            tip,
            w: w as i32,
            tw,
            cover: vec![None; tw * th],
            clip: Rect::sized(w, h),
            touched: Rect::EMPTY,
            points: vec![],
            pressed: vec![],
            end: Pt::default(),
            end_pressed: 1.0,
            to_next: 0.0,
            fill: Fill(0),
            gaps: None,
        }
    }

    /// Ink only on a pattern's dots, and `gaps` (if any) in between.
    pub fn patterned(self, fill: Fill, gaps: Option<Ink>) -> Stroke {
        Stroke { fill, gaps, ..self }
    }

    /// The next place the pointer was. Returns what changed.
    ///
    /// Smoothed, the line runs through every point as a centripetal Catmull-Rom spline, which
    /// takes the corners out of a fast hand's movement without overshooting where the points
    /// bunch up. It needs the point after to draw up to a point, so it is a point behind.
    pub fn to(&mut self, p: Pt) -> Rect {
        self.to_pressed(p, 1.0)
    }

    /// The same from a pen pressed this hard, 0 to 1: the tip is that part of its size.
    pub fn to_pressed(&mut self, p: Pt, pressed: f64) -> Rect {
        let pressed = if pressed.is_finite() { pressed.clamp(0.0, 1.0) } else { 1.0 };
        let n = self.points.len();
        if n > 0 && self.points[n - 1] == p {
            self.pressed[n - 1] = pressed;
            return Rect::EMPTY;
        }
        self.points.push(p);
        self.pressed.push(pressed);
        match self.points[..] {
            [only] => {
                (self.end, self.end_pressed) = (only, pressed);
                let size = self.size(pressed);
                self.to_next = self.tip.spacing * size;
                self.dab(only, only, size)
            }
            _ if !self.tip.spline => self.line(p, pressed),
            [_, _] => Rect::EMPTY,
            _ => self.spline(n - 1),
        }
    }

    /// From point `i - 1` to point `i`, as the spline through them and their neighbours. The
    /// first and the last point get a neighbour mirrored from the one on their other side.
    fn spline(&mut self, i: usize) -> Rect {
        let n = self.points.len();
        let (p1, p2) = (self.points[i - 1], self.points[i]);
        let p0 = if i >= 2 { self.points[i - 2] } else { p1 + (p1 - p2) };
        let p3 = if i + 1 < n { self.points[i + 1] } else { p2 + (p2 - p1) };
        let (k1, k2) = (self.pressed[i - 1], self.pressed[i]);
        // How far apart the points are, square-rooted, sets how fast the curve runs past each.
        let step = |a: Pt, b: Pt| a.dist(b).sqrt().max(1e-6);
        let t1 = step(p0, p1);
        let t2 = t1 + step(p1, p2);
        let t3 = t2 + step(p2, p3);
        let pieces = (p1.dist(p2) / 2.0).ceil().clamp(1.0, 64.0) as usize;
        let mut r = Rect::EMPTY;
        for j in 1..=pieces {
            let s = j as f64 / pieces as f64;
            let t = t1 + (t2 - t1) * s;
            let a1 = p0.lerp(p1, t / t1);
            let a2 = p1.lerp(p2, (t - t1) / (t2 - t1));
            let a3 = p2.lerp(p3, (t - t2) / (t3 - t2));
            let b1 = a1.lerp(a2, t / t2);
            let b2 = a2.lerp(a3, (t - t1) / (t3 - t1));
            let at = if j == pieces { p2 } else { b1.lerp(b2, (t - t1) / (t2 - t1)) };
            r = r.or(self.line(at, k1 + (k2 - k1) * s));
        }
        r
    }

    /// How big the tip is, pressed this hard.
    fn size(&self, pressed: f64) -> f64 {
        self.tip.size * pressed
    }

    /// The pointer let go: the last piece, which waited for a point after it.
    pub fn finish(&mut self) -> Rect {
        match self.points.len() {
            n if n > 1 && self.tip.spline => self.spline(n - 1),
            _ => Rect::EMPTY,
        }
    }

    fn line(&mut self, to: Pt, to_pressed: f64) -> Rect {
        let from = std::mem::replace(&mut self.end, to);
        let from_pressed = std::mem::replace(&mut self.end_pressed, to_pressed);
        let (a, b) = (self.size(from_pressed), self.size(to_pressed));
        if self.tip.spacing <= UNBROKEN {
            // A pen pressed harder or softer along the way: in pieces that each change little.
            let n = ((a - b).abs() / 0.25).ceil().clamp(1.0, 32.0) as usize;
            if n == 1 {
                return self.dab(from, to, (a + b) / 2.0);
            }
            let mut r = Rect::EMPTY;
            for i in 0..n {
                let (t0, t1) = (i as f64 / n as f64, (i + 1) as f64 / n as f64);
                r = r.or(self.dab(from.lerp(to, t0), from.lerp(to, t1), a + (b - a) * (t0 + t1) / 2.0));
            }
            return r;
        }
        let len = from.dist(to);
        let mut r = Rect::EMPTY;
        let mut at = self.to_next;
        while at <= len {
            let t = at / len;
            let size = if a == b { a } else { a + (b - a) * t };
            r = r.or(self.dab(from.lerp(to, t), from.lerp(to, t), size));
            at += (self.tip.spacing * size).max(0.5);
        }
        self.to_next = at - len;
        r
    }

    /// The tip, this big, dragged straight from `a` to `b`.
    fn dab(&mut self, a: Pt, b: Pt, size: f64) -> Rect {
        let tip = Tip { size, ..self.tip };
        let r = size / 2.0;
        let far = pt(r + 1.0, r + 1.0);
        let area = Rect::around([a - far, a + far, b - far, b + far]).and(self.clip);
        if area.is_empty() {
            return Rect::EMPTY;
        }
        let profile = Profile::of(tip);
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let len2 = dx * dx + dy * dy;
        let (tw, ty0) = (self.tw, area.y0 as usize / TILE);
        let rows = ty0 * tw..((area.y1 as usize - 1) / TILE + 1) * tw;
        self.cover[rows].par_iter_mut().enumerate().for_each(|(i, slot)| {
            let (ox, oy) = (((i % tw) * TILE) as i32, ((ty0 + i / tw) * TILE) as i32);
            let t = Rect::new(ox, oy, ox + TILE as i32, oy + TILE as i32).and(area);
            if t.is_empty() {
                return;
            }
            let cov = slot.get_or_insert_with(|| vec![0; TILE * TILE].into_boxed_slice());
            for y in t.y0..t.y1 {
                let py = y as f64 + 0.5 - a.y;
                let row = &mut cov[(y - oy) as usize * TILE + (t.x0 - ox) as usize..][..t.w() as usize];
                for (x, c) in row.iter_mut().enumerate() {
                    let px = (t.x0 + x as i32) as f64 + 0.5 - a.x;
                    let k = if len2 > 0.0 { ((px * dx + py * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
                    let (ex, ey) = (px - k * dx, py - k * dy);
                    *c = (*c).max(profile.at(ex * ex + ey * ey));
                }
            }
        });
        self.touched = self.touched.or(area);
        area
    }

    /// One whole pixel, for the pencil.
    pub fn pixel(&mut self, x: i32, y: i32) {
        if !self.clip.contains(x, y) {
            return;
        }
        let (ux, uy) = (x as usize, y as usize);
        let cov = self.cover[uy / TILE * self.tw + ux / TILE].get_or_insert_with(|| vec![0; TILE * TILE].into_boxed_slice());
        cov[uy % TILE * TILE + ux % TILE] = 255;
        self.touched = self.touched.or(Rect::new(x, y, x + 1, y + 1));
    }

    /// A line of whole pixels from the last point to `p`, for the pencil.
    pub fn pixels_to(&mut self, p: Pt) -> Rect {
        let to = (p.x.floor() as i32, p.y.floor() as i32);
        let from = self.points.last().map_or(to, |q| (q.x.floor() as i32, q.y.floor() as i32));
        self.points.push(p);
        let n = (to.0 - from.0).abs().max((to.1 - from.1).abs());
        for i in 0..=n {
            let t = if n == 0 { 0.0 } else { i as f64 / n as f64 };
            let at = |a: i32, b: i32| (a as f64 + (b - a) as f64 * t).round() as i32;
            self.pixel(at(from.0, to.0), at(from.1, to.1));
        }
        Rect::around([Pt { x: from.0 as f64, y: from.1 as f64 }, Pt { x: to.0 as f64, y: to.1 as f64 }]).or(Rect::new(to.0, to.1, to.0 + 1, to.1 + 1)).grow(1).and(self.clip)
    }

    fn read_row(&self, x: i32, y: i32, out: &mut [u8]) {
        // Only ever asked for a piece inside one tile (`Raster::edit` hands those out).
        let (ux, uy) = (x as usize, y as usize);
        match &self.cover[uy / TILE * self.tw + ux / TILE] {
            Some(c) => out.copy_from_slice(&c[uy % TILE * TILE + ux % TILE..][..out.len()]),
            None => out.fill(0),
        }
        debug_assert!(x + out.len() as i32 <= self.w);
    }

    /// Works out `area` of the layer again from how it was before the stroke.
    pub fn apply(&self, to: &mut Raster, before: &Raster, area: Rect, ink: Ink, only: Option<&Mask>) {
        self.apply_from(to, before, area, ink, only, None)
    }

    /// The same, with the ink's colour coming from somewhere else in the picture.
    pub fn apply_from(&self, to: &mut Raster, before: &Raster, area: Rect, ink: Ink, only: Option<&Mask>, source: Option<&Source>) {
        to.edit(area, |x, y, row| {
            let (mut cov, mut sel, mut old) = ([0u8; TILE], [255u8; TILE], [[0u8; 4]; TILE]);
            let n = row.len();
            self.read_row(x, y, &mut cov[..n]);
            if let Some(m) = only {
                m.read_row(x, y, &mut sel[..n]);
            }
            before.read_row(x, y, &mut old[..n]);
            if let Some(s) = source {
                let mut from = [[0u8; 4]; TILE];
                s.px.read_row(x + s.by.0, y + s.by.1, &mut from[..n]);
                for i in 0..n {
                    let c = from[i];
                    let c = [c[0], c[1], c[2], (c[3] as u32 * s.alpha as u32 / 255) as u8];
                    let ink = match ink {
                        Ink::Paint(_, mode) => Ink::Paint(c, mode),
                        _ => Ink::Overwrite(c),
                    };
                    row[i] = ink_px(ink, old[i], cov[i] as f32 * sel[i] as f32 / 65025.0);
                }
                return;
            }
            if self.fill == Fill(0) {
                for i in 0..n {
                    row[i] = ink_px(ink, old[i], cov[i] as f32 * sel[i] as f32 / 65025.0);
                }
                return;
            }
            for i in 0..n {
                let k = cov[i] as f32 * sel[i] as f32 / 65025.0;
                row[i] = match (self.fill.on(x + i as i32, y), self.gaps) {
                    (true, _) => ink_px(ink, old[i], k),
                    (false, Some(gaps)) => ink_px(gaps, old[i], k),
                    (false, None) => old[i],
                };
            }
        });
    }
}

/// Coverage by distance from the middle of the tip.
struct Profile {
    /// Full up to here, nothing from `end` on.
    start: f64,
    end: f64,
    top: f64,
    soft: bool,
    smooth: bool,
}

impl Profile {
    fn of(t: Tip) -> Profile {
        let r = t.size / 2.0;
        if !t.smooth {
            return Profile { start: r, end: r, top: 1.0, soft: false, smooth: false };
        }
        // The edge is never narrower than a pixel, or it would be jagged.
        let fall = (r * (1.0 - t.hardness)).max(1.0);
        // A line thinner than a pixel is a fainter line a pixel wide.
        let thin = t.size.min(1.0);
        let end = r.max(0.5) + 0.5;
        Profile { start: end - fall, end, top: thin, soft: fall > 1.5, smooth: true }
    }

    #[inline(always)]
    fn at(&self, d2: f64) -> u8 {
        if d2 >= self.end * self.end {
            return 0;
        }
        if !self.smooth {
            return 255;
        }
        let d = d2.sqrt();
        let t = if d <= self.start { 1.0 } else { (self.end - d) / (self.end - self.start) };
        let t = if self.soft { t * t * (3.0 - 2.0 * t) } else { t };
        (t.min(1.0) * self.top * 255.0 + 0.5) as u8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tip(size: f64, hardness: f64) -> Tip {
        Tip { size, hardness, spacing: 0.15, smooth: true, spline: true }
    }

    fn draw(tip: Tip, ink: Ink, points: &[Pt]) -> Raster {
        let base = Raster::filled(300, 200, [255; 4]);
        let mut s = Stroke::new(tip, 300, 200);
        for p in points {
            s.to(*p);
        }
        s.finish();
        let mut out = base.clone();
        s.apply(&mut out, &base, s.touched, ink, None);
        out
    }

    #[test]
    fn smoothed_curves_through_the_points_and_raw_goes_straight() {
        let ink = Ink::Paint([0, 0, 0, 255], BlendMode::Normal);
        let points = [pt(30.5, 150.5), pt(150.5, 30.5), pt(270.5, 150.5)];
        let dark = |r: &Raster, x: i32, y: i32| r.get(x, y)[0] < 128;
        for spline in [true, false] {
            let r = draw(Tip { spline, ..tip(3.0, 1.0) }, ink, &points);
            assert!(dark(&r, 150, 30) && dark(&r, 30, 150) && dark(&r, 270, 150), "through every point: {spline}");
            // Half way up the first leg the straight line is at y 90; the curve bows out over it.
            assert_eq!(dark(&r, 90, 90), !spline, "{spline}");
            assert_eq!((50..88).any(|y| dark(&r, 90, y)), spline, "{spline}");
        }
    }

    #[test]
    fn a_pattern_puts_the_other_color_between_its_dots_or_leaves_them() {
        let base = Raster::filled(300, 200, [0, 0, 255, 255]);
        let fill = Fill::all().find(|f| f.label() == "Forward Diagonal").unwrap();
        let stroke = |gaps| {
            let mut s = Stroke::new(tip(20.0, 1.0), 300, 200).patterned(fill, gaps);
            s.to(pt(50.0, 100.0));
            s.to(pt(250.0, 100.0));
            s.finish();
            s
        };
        // The brush: its color on the dots (x and y alike, by eights), the other one between.
        let s = stroke(Some(Ink::Paint([255; 4], BlendMode::Normal)));
        let mut out = base.clone();
        s.apply(&mut out, &base, s.touched, Ink::Paint([0, 0, 0, 255], BlendMode::Normal), None);
        assert_eq!((out.get(96, 96), out.get(97, 96), out.get(96, 130)), ([0, 0, 0, 255], [255; 4], [0, 0, 255, 255]));
        // The eraser: only on the dots.
        let s = stroke(None);
        let mut out = base.clone();
        s.apply(&mut out, &base, s.touched, Ink::Erase(1.0), None);
        assert_eq!((out.get(96, 96), out.get(97, 96)), ([0; 4], [0, 0, 255, 255]));
    }

    #[test]
    fn crossing_itself_stays_one_shade() {
        let ink = Ink::Paint([0, 0, 0, 128], BlendMode::Normal);
        let r = draw(tip(20.0, 1.0), ink, &[pt(50.0, 100.0), pt(250.0, 100.0), pt(250.0, 101.0), pt(50.0, 100.0)]);
        assert_eq!(r.get(150, 100), [127, 127, 127, 255]);
        assert_eq!(r.get(150, 130), [255; 4]);
    }

    #[test]
    fn as_wide_as_asked() {
        for size in [1.0, 2.0, 7.5, 40.0] {
            let r = draw(tip(size, 1.0), Ink::Paint([0, 0, 0, 255], BlendMode::Normal), &[pt(20.0, 100.0), pt(280.0, 100.0)]);
            let dark: f64 = (0..200).map(|y| 1.0 - r.get(150, y)[0] as f64 / 255.0).sum();
            assert!((dark - size).abs() < 0.1, "{size} came out {dark}");
        }
    }

    #[test]
    fn softer_is_softer_and_hard_edges_are_hard() {
        let ink = Ink::Paint([0, 0, 0, 255], BlendMode::Normal);
        let at = |h: f64, y: i32| draw(tip(80.0, h), ink, &[pt(20.0, 100.0), pt(280.0, 100.0)]).get(150, y)[0];
        assert!(at(0.1, 70) > 150 && at(0.5, 75) < 150);
        assert_eq!((at(1.0, 62), at(1.0, 58)), (0, 255));
        let hard = Tip { smooth: false, ..tip(9.0, 0.3) };
        let r = draw(hard, ink, &[pt(20.0, 20.0), pt(280.0, 170.0)]);
        assert!(r.to_pixels().iter().all(|p| p[0] == 0 || p[0] == 255));
    }

    #[test]
    fn rubbing_out_keeps_the_colour_under_it() {
        let r = draw(tip(20.0, 1.0), Ink::Erase(0.5), &[pt(20.0, 100.0), pt(280.0, 100.0)]);
        assert_eq!(r.get(150, 100), [255, 255, 255, 128]);
    }

    fn pressed(tip: Tip, points: &[(Pt, f64)]) -> Raster {
        let base = Raster::filled(300, 200, [255; 4]);
        let mut s = Stroke::new(tip, 300, 200);
        for (p, k) in points {
            s.to_pressed(*p, *k);
        }
        s.finish();
        let mut out = base.clone();
        s.apply(&mut out, &base, s.touched, Ink::Paint([0, 0, 0, 255], BlendMode::Normal), None);
        out
    }

    fn width(r: &Raster, x: i32) -> f64 {
        (0..200).map(|y| 1.0 - r.get(x, y)[0] as f64 / 255.0).sum()
    }

    #[test]
    fn a_pen_pressed_hard_is_as_a_mouse() {
        let line = [pt(20.0, 100.0), pt(120.0, 60.0), pt(280.0, 130.0)];
        for t in [tip(12.0, 0.5), Tip { spacing: 1.5, ..tip(12.0, 1.0) }] {
            let mouse = draw(t, Ink::Paint([0, 0, 0, 255], BlendMode::Normal), &line);
            let pen = pressed(t, &line.map(|p| (p, 1.0)));
            assert!(mouse.to_pixels() == pen.to_pixels());
        }
    }

    #[test]
    fn pressing_harder_draws_wider() {
        // Along a straight line, from barely touching to all the way.
        let points: Vec<(Pt, f64)> = (0..=26).map(|i| (pt(20.0 + i as f64 * 10.0, 100.0), 0.2 + 0.8 * i as f64 / 26.0)).collect();
        let r = pressed(tip(40.0, 1.0), &points);
        for (x, size) in [(30, 40.0 * (0.2 + 0.8 * 10.0 / 260.0)), (150, 40.0 * (0.2 + 0.8 * 130.0 / 260.0)), (270, 40.0 * (0.2 + 0.8 * 250.0 / 260.0))] {
            let w = width(&r, x);
            assert!((w - size).abs() < 1.0, "at {x}: {w}, not {size}");
        }
        // The edge is smooth: no step anywhere bigger than the pressure's own.
        let ws: Vec<f64> = (40..260).map(|x| width(&r, x)).collect();
        assert!(ws.windows(2).all(|w| (w[1] - w[0]) > -0.05 && (w[1] - w[0]) < 0.6), "{ws:?}");
        // Spaced dabs follow it too.
        let t = Tip { spacing: 1.5, ..tip(20.0, 1.0) };
        let r = pressed(t, &[(pt(20.0, 100.0), 0.25), (pt(280.0, 100.0), 1.0)]);
        let tall = |x: i32| (0..200).filter(|&y| r.get(x, y)[0] < 128).count();
        let most = (200..=280).map(tall).max().unwrap_or(0);
        assert!((tall(20) as i32 - 5).abs() <= 1 && most > 15, "{} {most}", tall(20));
    }

    #[test]
    fn dabs_when_far_apart() {
        let t = Tip { spacing: 2.0, ..tip(10.0, 1.0) };
        let r = draw(t, Ink::Paint([0, 0, 0, 255], BlendMode::Normal), &[pt(20.0, 100.0), pt(280.0, 100.0)]);
        assert_eq!((r.get(20, 100)[0], r.get(40, 100)[0], r.get(30, 100)[0]), (0, 0, 255));
    }
}
