//! A model that stands on a layer: how it is turned, where it is, what is painted on it, and the
//! pixels that come of it. A layer keeps it as long as it has exactly those pixels. Once something
//! else made pixels of it, it is a layer like any other; going back a step brings the model back.

use super::{front::Front, paint::Paint, see::{draw_all, Bare, Coat, Eye, Part, Style, FAR, VIEWS}, Solid, Up, P3};
use crate::{effect::Stop, geom::{pt, Affine, Mods, Pt, Rect}, open::Hold, raster::Raster};
use std::sync::Arc;

/// What is set for it in the toolbar and the Colors window.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Looks {
    pub style: Style,
    pub perspective: bool,
}

/// The color of what has none of its own, until one is chosen.
pub const GRAY: crate::Px = [200, 200, 200, 255];

impl Default for Looks {
    fn default() -> Looks {
        Looks { style: Style { color: GRAY, own_colors: true, smooth: true, outline: 0.0 }, perspective: true }
    }
}

/// Everything its pixels depend on besides the model itself.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Pose {
    /// The part of the file that shows; `None` is all of it.
    pub group: Option<usize>,
    /// In degrees, as for `Eye`.
    pub turn: f32,
    pub tilt: f32,
    pub roll: f32,
    pub lamp: f32,
    pub mirror: bool,
    pub up: Up,
    /// Where its middle is in the picture, and how many pixels its radius is there.
    pub at: Pt,
    pub size: f64,
    /// Neither moved nor resized since it was made as large as fits: it can be again from another side.
    fits: bool,
    pub looks: Looks,
    /// Of its triangles, only those of this color show; the others hide what lies behind them.
    pub only: Option<crate::Px>,
    /// Not 0: one of the layers that a model's colors were split into, all of them with this number,
    /// which turn, move and change as one.
    pub link: u32,
}

/// What it looks like, as pixels of a picture.
#[derive(Clone)]
pub struct Drawn {
    of: Arc<Solid>,
    paint: Option<Arc<Paint>>,
    px: Raster,
    /// What they show: while a hand turns it that isn't quite where it is by now.
    pose: Pose,
    /// How far it reaches from its middle, in radiuses: left, up, right, down.
    span: [f32; 4],
    /// None of it lies outside the picture.
    whole: bool,
    /// As good as it gets, not only quickly drawn.
    fine: bool,
    /// Its colors without light, until somebody takes them.
    bare: Option<Arc<(Rect, Bare)>>,
}

#[derive(Clone)]
pub struct Figure {
    pub solid: Arc<Solid>,
    part: Part,
    pub pose: Pose,
    pub(super) paint: Option<Arc<Paint>>,
    drawn: Drawn,
    /// Only as it is saved: for each look, whether it shows its own colors and the color it has
    /// otherwise, as the layers it was split into by color show it. None: as its looks say.
    dress: Option<Arc<[(bool, crate::Px)]>>,
}

/// The very same paint, or none on both.
fn alike(a: &Option<Arc<Paint>>, b: &Option<Arc<Paint>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        _ => a.is_none() && b.is_none(),
    }
}

/// How well it is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Detail {
    /// As it stays.
    Fine,
    /// While it moves: quickly, and no better than it can be seen at that zoom (1: every pixel of the picture is one on the screen).
    Rough(f64),
}

/// While it moves no more pixels than these are worked out, and it shows in larger squares if need be.
const ROUGH: f64 = 1_600_000.0;
/// Drawn for a window, no more places than these at rest.
const PLACES: f64 = 40_000_000.0;

/// Part of the picture as a window shows it: `k` of the picture's pixels to one of the window's,
/// the first of these at `from` in the picture, `size` of them.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Screen {
    pub from: Pt,
    pub k: f64,
    pub size: (u32, u32),
}

/// A model drawn for a window: where in the picture these pixels lie, as for `Screen`. `fine` is
/// as good as it gets.
pub struct Shot {
    pub px: Vec<crate::Px>,
    pub from: Pt,
    pub k: f64,
    pub size: (u32, u32),
    pub fine: bool,
}
/// Places looked at across one pixel once it rests.
const FINE: u32 = 4;
/// With Shift it turns in steps of so many degrees.
const STEP: f32 = 15.0;

impl Pose {
    /// Whether it reaches equally far from its middle in both.
    fn same_side(&self, o: &Pose) -> bool {
        let of = |p: &Pose| (p.group, p.turn, p.tilt, p.roll, p.mirror, p.up, p.looks.perspective);
        of(self) == of(o)
    }

    /// The whole pixels from `o` to here, if that is all there is between them.
    fn only_moved(&self, o: &Pose) -> Option<(i32, i32)> {
        let d = self.at - o.at;
        let whole = (d.x - d.x.round()).abs() < 1e-6 && (d.y - d.y.round()).abs() < 1e-6 && d.x.abs().max(d.y.abs()) < 1e8;
        (whole && Pose { at: o.at, fits: o.fits, ..*self } == *o).then(|| (d.x.round() as i32, d.y.round() as i32))
    }

    fn box_at(&self, span: [f32; 4]) -> (Pt, Pt) {
        let s = span.map(|v| v as f64 * self.size);
        (self.at + pt(s[0], s[1]), self.at + pt(s[2], s[3]))
    }

    /// Every pixel it can touch, also outside the picture.
    fn reach(&self, span: [f32; 4]) -> Rect {
        let ((a, b), line) = (self.box_at(span), self.looks.style.outline as f64 / 2.0 + 1.0);
        let one = |v: f64| v.clamp(-1e8, 1e8) as i32;
        Rect::new(one((a.x - line).floor()), one((a.y - line).floor()), one((b.x + line).ceil()), one((b.y + line).ceil()))
    }

    /// How it stands after the picture went through `m`. `None` if that stretched it.
    fn through(&self, m: &Affine) -> Option<Pose> {
        let (x, y) = (m.a.hypot(m.b), m.c.hypot(m.d));
        let level = (m.a * m.c + m.b * m.d).abs();
        if !(x > 1e-6 && (y / x - 1.0).abs() < 0.01 && level < 0.01 * x * y) {
            return None;
        }
        let over = m.a * m.d - m.b * m.c < 0.0;
        // How far it turned against the clock; what is mirrored was mirrored first.
        let by = if over { m.b.atan2(-m.a) } else { (-m.b).atan2(m.a) }.to_degrees() as f32;
        let mirror = self.mirror != over;
        let by = if mirror { -by } else { by };
        let mut p = Pose { mirror, roll: round(self.roll + by), lamp: round(self.lamp + by), at: m.apply(self.at), size: self.size * (x * y).sqrt(), fits: self.fits && m.whole_pixel_move().is_none(), ..*self };
        p.looks.style.outline *= (x * y).sqrt() as f32;
        Some(p)
    }
}

/// What a color is called, roughly, as a layer of that color is named.
fn color_word(c: crate::Px) -> &'static str {
    if c == super::solid::NO_TONE {
        return "No Color";
    }
    let [r, g, b] = [c[0], c[1], c[2]].map(|v| v as f32 / 255.0);
    let (hi, lo) = (r.max(g).max(b), r.min(g).min(b));
    if hi - lo < 0.12 || (hi - lo) / hi < 0.15 {
        return if hi > 0.85 { "White" } else if hi < 0.2 { "Black" } else { "Gray" };
    }
    let d = hi - lo;
    let h = 60.0 * if hi == r { ((g - b) / d).rem_euclid(6.0) } else if hi == g { (b - r) / d + 2.0 } else { (r - g) / d + 4.0 };
    match h {
        h if !(15.0..345.0).contains(&h) => if d / hi < 0.5 && hi > 0.7 { "Pink" } else { "Red" },
        h if h < 45.0 => if hi < 0.6 { "Brown" } else { "Orange" },
        h if h < 70.0 => "Yellow",
        h if h < 165.0 => "Green",
        h if h < 255.0 => "Blue",
        h if h < 290.0 => "Purple",
        _ => "Pink",
    }
}

/// From -180 to 180.
fn round(degrees: f32) -> f32 {
    let d = (degrees + 180.0).rem_euclid(360.0) - 180.0;
    if d <= -180.0 { 180.0 } else { d }
}

impl std::fmt::Debug for Figure {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        self.pose.fmt(f)
    }
}

impl Drawn {
    pub fn pixels(&self) -> Vec<crate::Px> {
        self.px.to_pixels()
    }
}

impl Figure {
    /// As large as fits a picture of that size, seen from the corner. Nothing is drawn yet.
    pub fn new(solid: Arc<Solid>, picture: (u32, u32), looks: Looks) -> Figure {
        let (_, turn, tilt) = VIEWS[0];
        let part = solid.part(None);
        let pose = Pose { group: None, turn, tilt, roll: 0.0, lamp: 0.0, mirror: false, up: solid.up, at: pt(0.0, 0.0), size: 1.0, fits: true, looks, only: None, link: 0 };
        let nothing = Drawn { of: solid.clone(), paint: None, px: Raster::new(picture.0, picture.1), pose, span: [0.0; 4], whole: true, fine: false, bare: None };
        let mut f = Figure { solid, part, pose, paint: None, drawn: nothing, dress: None };
        f.drawn.span = f.eye(pt(0.0, 0.0), 1.0, (2, 2)).span(&f.solid, &f.part);
        f.fit(picture);
        f
    }

    /// Seen in a picture that is `w` by `h` and begins at `from`, with `k` pixels to each of its own.
    fn eye(&self, from: Pt, k: f64, (w, h): (u32, u32)) -> Eye {
        let p = &self.pose;
        let half = w.min(h) as f64 / 2.0;
        let shift = (((p.at.x - from.x) / k - w as f64 / 2.0) / half, (h as f64 / 2.0 - (p.at.y - from.y) / k) / half);
        Eye { turn: p.turn, tilt: p.tilt, roll: p.roll, lamp: p.lamp, mirror: p.mirror, up: p.up, perspective: p.looks.perspective, zoom: (p.size / k / half) as f32, shift: (shift.0 as f32, shift.1 as f32) }
    }

    /// What was drawn is this shape, not the one it had before.
    fn drawn_whole(&self) -> bool {
        Arc::ptr_eq(&self.drawn.of, &self.solid)
    }

    fn span(&self) -> [f32; 4] {
        if self.drawn.pose.same_side(&self.pose) && self.drawn_whole() {
            self.drawn.span
        } else {
            self.eye(pt(0.0, 0.0), 1.0, (2, 2)).span(&self.solid, &self.part)
        }
    }

    /// How many triangles there are in the part that shows, and how wide, deep and high that is.
    pub fn shows(&self) -> (usize, P3) {
        (self.part.faces.len(), self.part.size)
    }

    pub(super) fn faces(&self) -> std::ops::Range<usize> {
        self.part.faces.clone()
    }

    /// Where any point of it is in the picture, and how near.
    pub(super) fn placer(&self) -> impl Fn(P3) -> P3 + Send + Sync + use<> {
        let b = self.px().bounds();
        self.eye(pt(0.0, 0.0), 1.0, (b.w() as u32, b.h() as u32)).placer(&self.part, b.w() as f32, b.h() as f32)
    }

    /// From a point of it to the one who looks.
    pub(super) fn out(&self, p: P3) -> P3 {
        let near = self.eye(pt(0.0, 0.0), 1.0, (2, 2)).axes()[2];
        if !self.pose.looks.perspective {
            return near;
        }
        let c = self.part.centre;
        super::solid::unit(std::array::from_fn(|i| c[i] + near[i] * FAR * self.part.radius - p[i]))
    }

    /// A model that stands where this one does, in that part of the picture.
    pub(super) fn patch(&self, s: &Solid, r: Rect, fine: u32, coat: Option<Coat>) -> Option<Vec<crate::Px>> {
        let size = (r.w() as u32, r.h() as u32);
        let part = Part { faces: 0..s.faces.len(), ..self.part.clone() };
        let eye = self.eye(pt(r.x0 as f64, r.y0 as f64), 1.0, size);
        Some(draw_all(s, &part, &eye, &self.pose.looks.style, coat, size, (fine, false), self.pose.only, &Stop::default())?.0)
    }

    /// That is what it looks like the way it stands now, if only roughly.
    pub(super) fn looks_so(&mut self, px: Raster) {
        let span = self.eye(pt(0.0, 0.0), 1.0, (2, 2)).span(&self.solid, &self.part);
        let reach = self.pose.reach(span);
        let whole = reach.and(px.bounds()) == reach;
        self.drawn = Drawn { of: self.solid.clone(), paint: self.paint.clone(), px, pose: self.pose, span, whole, fine: false, bare: None };
    }

    pub(super) fn middle(&self) -> P3 {
        self.part.centre
    }

    pub(super) fn radius(&self) -> f32 {
        self.part.radius
    }

    /// Where its points are in a picture of that size that begins at `from`.
    pub(super) fn places(&self, from: Pt, size: (u32, u32)) -> Vec<P3> {
        self.eye(from, 1.0, size).places(&self.solid, &self.part, size.0 as f32, size.1 as f32)
    }

    /// The same model seen the same way with the same paint on it, in as large a picture.
    pub fn same(&self, o: &Figure) -> bool {
        Arc::ptr_eq(&self.solid, &o.solid) && self.pose == o.pose && alike(&self.paint, &o.paint) && self.px().bounds() == o.px().bounds()
    }

    /// With other paint on it. `px` is what it looks like then, near enough.
    pub(super) fn wearing(&self, paint: Option<Arc<Paint>>, px: Raster) -> Figure {
        let drawn = Drawn { paint: paint.clone(), px, fine: false, bare: None, ..self.drawn.clone() };
        Figure { paint, drawn, ..self.clone() }
    }

    /// There is more to it than its shape: colors from its file, one that was picked, or paint.
    pub fn has_colors(&self) -> bool {
        self.paint.is_some() || (0..self.solid.looks.len().max(1)).any(|i| {
            let (own, c) = self.wears(i);
            c != GRAY || own && self.solid.colored()
        })
    }

    /// Whether a look shows the colors its file gives it, and the color it has otherwise.
    pub(super) fn wears(&self, look: usize) -> (bool, crate::Px) {
        let style = &self.pose.looks.style;
        self.dress.as_ref().and_then(|d| d.get(look).copied()).unwrap_or((style.own_colors, style.color))
    }

    /// Something is painted on it.
    pub fn is_painted(&self) -> bool {
        self.paint.is_some()
    }

    /// The addresses of what it and its paint take up in memory, and how much each is.
    pub fn ptrs(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        let paint = self.paint.iter().flat_map(|p| p.piece_ptrs()).map(|p| (p, size_of::<super::paint::Piece>()));
        paint.chain([(Arc::as_ptr(&self.solid) as usize, self.solid.bytes())])
    }

    /// The same model with another shape, until it is drawn with the pixels it had. `still` is whether what
    /// was left of it stays where it is seen, or else it is as large as before.
    pub(super) fn reshaped(&self, solid: Arc<Solid>, paint: Option<Arc<Paint>>, group: Option<usize>, picture: (u32, u32), still: bool) -> Figure {
        let mut f = Figure { part: solid.part(group), solid, paint, ..self.clone() };
        f.pose.group = group;
        if still {
            f.stand_like(self);
        } else if f.pose.fits {
            f.fit(picture);
        }
        f
    }

    /// Seen as `o` is, of which it is another shape: what both have is in the same place in the picture.
    pub(crate) fn stand_like(&mut self, o: &Figure) {
        self.pose = Pose { group: self.pose.group, ..o.pose };
        let (was, now) = (&o.part, &mut self.part);
        {
            let d = super::solid::sub(now.centre, was.centre);
            let far = super::solid::dot(d, d).sqrt() + now.radius;
            if (now.centre, now.radius) == (was.centre, was.radius) {
                return;
            }
            if far < was.radius * 1.25 && now.radius > was.radius * 0.4 {
                (now.centre, now.radius) = (was.centre, was.radius);
            } else {
                // Seen from another distance then, so it only comes close.
                let (at, grow) = o.see(now.centre.map(|v| v as f64));
                let size = o.pose.size * grow * now.radius as f64 / was.radius as f64;
                self.pose.at = at;
                self.pose.resize(size, at);
            }
        }
    }

    /// Right, up and towards the one who looks, in what the model's points are in.
    pub(super) fn axes(&self) -> [[f64; 3]; 3] {
        self.eye(pt(0.0, 0.0), 1.0, (2, 2)).axes().map(|a| a.map(|v| v as f64))
    }

    /// Where a point of the model is in the picture, and how much larger it is there than in its middle.
    pub(super) fn see(&self, p: [f64; 3]) -> (Pt, f64) {
        let (c, r) = (self.part.centre, self.part.radius as f64);
        let d: [f64; 3] = std::array::from_fn(|i| (p[i] - c[i] as f64) / r);
        let [x, y, z] = self.axes().map(|a| a[0] * d[0] + a[1] * d[1] + a[2] * d[2]);
        let grow = self.grow(z);
        (pt(self.pose.at.x + x * grow * self.pose.size, self.pose.at.y - y * grow * self.pose.size), grow)
    }

    fn grow(&self, z: f64) -> f64 {
        if self.pose.looks.perspective { FAR as f64 / (FAR as f64 - z).max(0.1) } else { 1.0 }
    }

    /// The other way: the point seen there that is as near as `like` is.
    pub(super) fn under(&self, p: Pt, like: [f64; 3]) -> [f64; 3] {
        let (c, r) = (self.part.centre.map(|v| v as f64), self.part.radius as f64);
        let [right, up, near] = self.axes();
        let z = (0..3).map(|i| (like[i] - c[i]) / r * near[i]).sum::<f64>();
        let k = r / (self.grow(z) * self.pose.size);
        let (x, y) = ((p.x - self.pose.at.x) * k, (self.pose.at.y - p.y) * k);
        std::array::from_fn(|i| c[i] + right[i] * x + up[i] * y + near[i] * z * r)
    }

    // ---- drawing ----

    /// Draws it for a picture of that size. `None` if it was stopped.
    pub fn draw(&self, (w, h): (u32, u32), detail: Detail, stop: &Stop) -> Option<Drawn> {
        let (pose, span, all) = (self.pose, self.span(), Rect::sized(w, h));
        let reach = pose.reach(span);
        let area = reach.and(all);
        let mut px = Raster::new(w, h);
        let mut bare = (detail == Detail::Fine).then(|| Arc::new((Rect::EMPTY, Bare { seen: vec![], own: vec![], all: vec![] })));
        if !area.is_empty() {
            let k = match detail {
                Detail::Fine => 1.0,
                Detail::Rough(zoom) => (area.w() as f64 * area.h() as f64 / ROUGH).sqrt().max(1.0 / zoom.max(0.01)).max(1.0),
            };
            let size = ((area.w() as f64 / k).ceil() as u32, (area.h() as f64 / k).ceil() as u32);
            let mut style = pose.looks.style;
            style.outline /= k as f32;
            let eye = self.eye(pt(area.x0 as f64, area.y0 as f64), k, size);
            let coat = self.paint.as_deref().map(|p| move |f: usize, t: [f32; 3], _: (f64, f64)| p.on(f).then(|| p.at(f, t)));
            let (small, b) = draw_all(&self.solid, &self.part, &eye, &style, coat.as_ref().map(|c| c as Coat), size, if detail == Detail::Fine { (FINE, true) } else { (1, false) }, pose.only, stop)?;
            bare = b.map(|b| Arc::new((area, b)));
            let place = |i: i32, n: u32| (((i as f64 + 0.5) / k) as usize).min(n as usize - 1);
            px.edit(area, |x, y, row| {
                let from = &small[place(y - area.y0, size.1) * size.0 as usize..];
                if k == 1.0 {
                    row.copy_from_slice(&from[(x - area.x0) as usize..][..row.len()]);
                } else {
                    row.iter_mut().enumerate().for_each(|(i, o)| *o = from[place(x - area.x0 + i as i32, size.0)]);
                }
            });
            px.tidy(area);
        }
        Some(Drawn { of: self.solid.clone(), paint: self.paint.clone(), px, pose, span, whole: reach.and(all) == reach, fine: detail == Detail::Fine, bare })
    }

    /// What it looks like in a window: drawn for the window's own pixels, so that it is sharp at
    /// any zoom and can be seen past the picture's edge, not the picture's pixels made larger. Only
    /// where it can be however it is turned. `quick` while it moves. `None` if it was stopped.
    pub fn shoot(&self, screen: Screen, quick: bool, stop: &Stop) -> Option<Shot> {
        let Screen { from, k, size: (w, h) } = screen;
        let room = self.room();
        let at = |v: i32, o: f64| (v as f64 - o) / k;
        let (x0, y0) = (at(room.x0, from.x).floor().max(0.0), at(room.y0, from.y).floor().max(0.0));
        let (x1, y1) = (at(room.x1, from.x).ceil().min(w as f64), at(room.y1, from.y).ceil().min(h as f64));
        let from = from + pt(x0 * k, y0 * k);
        if x1 <= x0 || y1 <= y0 {
            return Some(Shot { px: vec![], from, k, size: (0, 0), fine: true });
        }
        let size = ((x1 - x0) as u32, (y1 - y0) as u32);
        let mut style = self.pose.looks.style;
        #[cfg(feature = "gpu")]
        {
            style.outline /= k as f32;
            if super::card::can(&self.solid, &style, self.paint.is_some()) {
                // Each pixel of the window from four by four places once it rests.
                let over = if quick || (size.0 as u64 * size.1 as u64) > 8_000_000 { 1 } else { 2 };
                match super::card::draw(&self.solid, &self.part, &self.eye(from, k, size), &style, size, over, self.pose.only, stop) {
                    Ok(px) => return Some(Shot { px, from, k, size, fine: !quick }),
                    Err(crate::card::Not::Stopped) => return None,
                    Err(crate::card::Not::Here) => {}
                }
            }
            style.outline *= k as f32;
        }
        let pixels = size.0 as f64 * size.1 as f64;
        let (k, fine) = if quick { (k * (pixels / ROUGH).sqrt().max(1.0), 1) } else { (k, ((PLACES / pixels).sqrt() as u32).clamp(1, FINE)) };
        let size = ((x1 - x0) * screen.k / k).ceil().max(1.0) as u32;
        let size = (size, (((y1 - y0) * screen.k / k).ceil().max(1.0)) as u32);
        style.outline /= k as f32;
        let coat = self.paint.as_deref().map(|p| move |f: usize, t: [f32; 3], _: (f64, f64)| p.on(f).then(|| p.at(f, t)));
        let eye = self.eye(from, k, size);
        let (px, _) = draw_all(&self.solid, &self.part, &eye, &style, coat.as_ref().map(|c| c as Coat), size, (fine, false), self.pose.only, stop)?;
        Some(Shot { px, from, k, size, fine: !quick })
    }

    /// Whether that is a drawing of this model, for a picture as large as this one.
    pub fn fits(&self, d: &Drawn) -> bool {
        Arc::ptr_eq(&d.of, &self.solid) && alike(&d.paint, &self.paint) && d.px.bounds() == self.px().bounds()
    }

    /// From now on this is what it looks like. If that is how it stands now and well drawn, it can be
    /// painted on.
    pub fn show(&mut self, mut d: Drawn) -> Option<Front> {
        let bare = d.bare.take();
        self.drawn = d;
        let (area, bare) = Arc::into_inner(bare?).filter(|_| self.done())?;
        Some(Front::new(self.clone(), area, bare))
    }

    pub fn px(&self) -> &Raster {
        &self.drawn.px
    }

    /// Its pixels show it the way it stands now, if only roughly.
    pub fn up_to_date(&self) -> bool {
        self.drawn.pose == self.pose && self.drawn_whole() && alike(&self.drawn.paint, &self.paint)
    }

    pub fn done(&self) -> bool {
        self.drawn.fine && self.up_to_date()
    }

    /// Where its pixels can be used again after it was only moved, they go there.
    pub(crate) fn follow(&mut self) {
        let d = &self.drawn;
        let Some((dx, dy)) = self.pose.only_moved(&d.pose).filter(|by| *by != (0, 0) && self.drawn_whole()) else { return };
        let all = d.px.bounds();
        let to = self.pose.reach(d.span);
        let mut px = Raster::new(d.px.w, d.px.h);
        px.edit(to, |x, y, row| d.px.read_row(x - dx, y - dy, row));
        px.tidy(to);
        self.drawn = Drawn { px, pose: self.pose, whole: to.and(all) == to, fine: d.fine && d.whole, bare: None, ..d.clone() };
    }

    /// The same in a picture that grew: it and what it looked like `by` whole pixels further on, in `px`, which
    /// is what it looked like moved there. That doesn't show what was outside the picture before, so it is
    /// drawn again.
    pub(crate) fn moved_by(&self, by: Pt, px: Raster) -> Figure {
        let mut f = self.clone();
        f.pose.at = f.pose.at + by;
        f.drawn.pose.at = f.drawn.pose.at + by;
        (f.drawn.px, f.drawn.fine, f.drawn.whole, f.drawn.bare) = (px, false, false, None);
        f
    }

    /// Goes on with the pixels of `o`, the same one a moment ago, if those it has are of no use here.
    pub(crate) fn go_on_from(&mut self, o: &Figure) {
        if self.pose.only_moved(&self.drawn.pose).is_none() {
            self.drawn = o.drawn.clone();
        }
    }

    /// The same after its layer went through `m` and looks like `px`. `exact` is whether it would have
    /// been drawn just so. `None` if it was stretched: a model can't be.
    pub fn through(&self, m: &Affine, px: &Raster, exact: bool) -> Option<Figure> {
        let pose = self.pose.through(m)?;
        let mut to = Figure { pose, ..self.clone() };
        let span = to.span();
        let (reach, all) = (pose.reach(span), px.bounds());
        // All there is to see of it now was in the picture before.
        let inside = || {
            let Some(back) = m.inverse() else { return false };
            let was = self.drawn.px.bounds();
            [(all.x0, all.y0), (all.x1, all.y1)].map(|(x, y)| back.apply(pt(x as f64, y as f64))).iter().all(|p| {
                p.x > was.x0 as f64 - 0.01 && p.x < was.x1 as f64 + 0.01 && p.y > was.y0 as f64 - 0.01 && p.y < was.y1 as f64 + 0.01
            })
        };
        let fine = exact && self.done() && (self.drawn.whole || inside());
        to.drawn = Drawn { px: px.clone(), pose, span, whole: reach.and(all) == reach, fine, bare: None, ..self.drawn.clone() };
        Some(to)
    }

    // ---- taking hold of it ----

    /// The corners of the box round it, the top left one first. Not known while it is being turned.
    pub fn corners(&self) -> Option<[Pt; 4]> {
        let (a, b) = (self.drawn.pose.same_side(&self.pose) && self.drawn_whole()).then(|| self.pose.box_at(self.drawn.span))?;
        Some([a, pt(b.x, a.y), b, pt(a.x, b.y)])
    }

    pub fn hold(&self, p: Pt, right: bool, reach: f64) -> Hold {
        if let Some(c) = self.corners() {
            if let Some(i) = c.iter().position(|q| q.dist(p) <= reach) {
                return Hold::Nub(i);
            }
            let h = c[2] + pt(reach * 2.6, reach * 2.6);
            if (p.x - h.x).abs() <= reach && (p.y - h.y).abs() <= reach {
                return Hold::Move;
            }
        }
        if right { Hold::Turn } else { Hold::Spin }
    }

    /// As it stands after dragging from `start` to `p`, this being how it was before the drag.
    pub fn dragged(&self, hold: Hold, start: Pt, p: Pt, m: Mods) -> Pose {
        let mut to = self.pose;
        let steps = |v: f32| if m.shift { (v / STEP).round() * STEP } else { v };
        match hold {
            Hold::Spin => {
                // What is nearest goes along with the hand, also when it lies on its side.
                let k = (1f64.to_degrees() / self.pose.size).clamp(0.05, 2.0);
                let d = p - start;
                let (dx, dy) = ((if to.mirror { -d.x } else { d.x } * k) as f32, (d.y * k) as f32);
                let (s, c) = to.roll.to_radians().sin_cos();
                to.turn = round(steps(to.turn + dx * c + dy * s));
                to.tilt = steps(to.tilt + dy * c - dx * s).clamp(-90.0, 90.0);
            }
            Hold::Turn => {
                let at = |q: Pt| (to.at.y - q.y).atan2(q.x - to.at.x);
                let by = (at(p) - at(start)).to_degrees() as f32;
                to.roll = round(steps(to.roll + if to.mirror { -by } else { by }));
            }
            Hold::Nub(i) => {
                let Some(c) = self.corners() else { return to };
                // The corner across stays, with Alt the middle.
                let hold = if m.alt { c[0].mid(c[2]) } else { c[(i + 2) % 4] };
                let (long, d) = (c[i % 4] - hold, c[i % 4] + p - start - hold);
                let k = (d.x * long.x + d.y * long.y) / (long.x * long.x + long.y * long.y).max(1e-9);
                to.resize(self.pose.size * k, hold);
            }
            _ => {}
        }
        to
    }

    /// The most a point of it can be from its middle on the picture, in radiuses, from whichever side it is seen:
    /// further than one only where what is near is larger (`FAR / (FAR - z)`, largest at `z = 1 / FAR`).
    fn farthest(&self) -> f64 {
        let far = FAR as f64;
        if self.pose.looks.perspective { far / (far * far - 1.0).sqrt() } else { 1.0 }
    }

    /// The square round its middle that it stays inside however it is turned, in the picture's pixels.
    pub fn room(&self) -> Rect {
        let r = self.pose.size * self.farthest() + self.pose.looks.style.outline as f64 / 2.0 + 2.0;
        let one = |v: f64| v.clamp(-1e8, 1e8) as i32;
        let a = self.pose.at;
        Rect::new(one((a.x - r).floor()), one((a.y - r).floor()), one((a.x + r).ceil()), one((a.y + r).ceil()))
    }

    /// As large as fits however it is turned, in the middle.
    pub fn fit_room(&mut self, (w, h): (u32, u32)) {
        let line = self.pose.looks.style.outline as f64 / 2.0 + 2.0;
        let size = (w.min(h) as f64 / 2.0 - line) / self.farthest();
        (self.pose.size, self.pose.fits) = (size.clamp(LEAST, MOST), false);
        self.pose.at = pt(w as f64 / 2.0, h as f64 / 2.0);
    }

    /// From now on it keeps its size when it is seen from another side, rather than being made as large as fits.
    pub fn keep_size(&mut self) {
        self.pose.fits = false;
    }

    pub fn keeps_size(&self) -> bool {
        !self.pose.fits
    }

    /// As large as fits, in the middle.
    pub fn fit(&mut self, (w, h): (u32, u32)) {
        let s = self.span().map(|v| v as f64);
        let (w, h) = (w as f64, h as f64);
        let size = (0.92 * w / (s[2] - s[0]).max(1e-6)).min(0.92 * h / (s[3] - s[1]).max(1e-6));
        (self.pose.size, self.pose.fits) = (size.clamp(LEAST, MOST), true);
        self.pose.at = pt(w / 2.0 - self.pose.size * (s[0] + s[2]) / 2.0, h / 2.0 - self.pose.size * (s[1] + s[3]) / 2.0);
    }

    // ---- its colors as layers ----

    /// The colors it can be split into layers by, as the part that shows has them (in the order its
    /// triangles first do), each with a name for its layer.
    pub fn tones(&self) -> Vec<(crate::Px, String)> {
        let s = &self.solid;
        let mut tones: Vec<crate::Px> = vec![];
        for f in &s.faces[self.part.faces.clone()] {
            let t = s.tone(f.look as usize);
            if self.pose.only.is_none_or(|o| o == t) && !tones.contains(&t) {
                tones.push(t);
            }
        }
        let words: Vec<&str> = tones.iter().map(|t| color_word(*t)).collect();
        tones.iter().zip(&words).map(|(t, w)| {
            // Two grays are told apart by what they are.
            let name = if words.iter().filter(|o| *o == w).count() > 1 && *t != super::solid::NO_TONE { format!("{w} #{:02X}{:02X}{:02X}", t[0], t[1], t[2]) } else { w.to_string() };
            (*t, name)
        }).collect()
    }

    /// The same, as the layer that shows only that color, of the ones with that number.
    pub fn of_tone(&self, tone: crate::Px, link: u32) -> Figure {
        let mut f = self.clone();
        (f.pose.only, f.pose.link) = (Some(tone), link);
        f
    }

    /// What it is after `o`, another of the layers it is linked to, was changed: the same model with the
    /// same paint, standing as `o` does, but still with its own color shown and its own looks. `None` if
    /// it isn't linked to `o` or is that already.
    pub(crate) fn mate(&self, o: &Figure) -> Option<Figure> {
        let p = &self.pose;
        if p.link == 0 || p.link != o.pose.link {
            return None;
        }
        let pose = Pose { only: p.only, looks: Looks { style: p.looks.style, ..o.pose.looks }, ..o.pose };
        if Arc::ptr_eq(&self.solid, &o.solid) && alike(&self.paint, &o.paint) && pose == *p {
            return None;
        }
        let mut f = Figure { solid: o.solid.clone(), part: o.part.clone(), pose, paint: o.paint.clone(), drawn: self.drawn.clone(), dress: None };
        f.follow();
        Some(f)
    }

    /// The whole of it as it is saved, where it was split into layers by color: each of its file's
    /// colors as the one of `mates`, the layers it is linked to, that shows that color has it; what none of
    /// them shows, as it has it itself.
    pub(crate) fn dressed(&self, mates: &[&Figure]) -> Figure {
        let s = &self.solid;
        let mates: Vec<&Figure> = mates.iter().copied().filter(|m| self.pose.link != 0 && m.pose.link == self.pose.link && Arc::ptr_eq(&m.solid, s)).collect();
        let dress = (0..s.looks.len()).map(|i| {
            let by = mates.iter().find(|m| m.pose.only == Some(s.tone(i))).copied().unwrap_or(self);
            (by.pose.looks.style.own_colors, by.pose.looks.style.color)
        }).collect();
        let mut f = Figure { dress: Some(dress), ..self.clone() };
        (f.pose.only, f.pose.link) = (None, 0);
        f
    }

    /// Shows one part of it, or all.
    pub fn choose(&mut self, group: Option<usize>) {
        self.pose.group = group.filter(|g| *g < self.solid.groups.len());
        self.part = self.solid.part(self.pose.group);
    }

    /// Seen another way, and again as large as fits if it was.
    pub fn show_so(&mut self, picture: (u32, u32), f: impl FnOnce(&mut Figure)) {
        f(self);
        if self.pose.fits {
            self.fit(picture);
        }
    }

    pub fn look_from(&mut self, turn: f32, tilt: f32, roll: f32) {
        (self.pose.turn, self.pose.tilt, self.pose.roll, self.pose.lamp) = (round(turn), tilt.clamp(-90.0, 90.0), round(roll), 0.0);
    }
}

/// How small and how large it can get: its radius in pixels.
const LEAST: f64 = 2.0;
const MOST: f64 = 200_000.0;

impl Pose {
    pub(crate) fn shift(&mut self, by: Pt) {
        (self.at, self.fits) = (self.at + by, false);
    }

    /// Larger or smaller, with what is at `hold` staying there.
    pub fn resize(&mut self, size: f64, hold: Pt) {
        let size = if size.is_finite() { size.clamp(LEAST, MOST) } else { self.size };
        let k = size / self.size;
        self.at = pt(hold.x + (self.at.x - hold.x) * k, hold.y + (self.at.y - hold.y) * k);
        (self.size, self.fits) = (size, false);
    }

    /// Its number among the views that have a name.
    pub fn view(&self) -> Option<usize> {
        VIEWS.iter().position(|v| round(v.1 - self.turn).abs() < 0.01 && (v.2 - self.tilt).abs() < 0.01 && round(self.roll).abs() < 0.01)
    }
}
