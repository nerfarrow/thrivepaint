//! What has been drawn but can still be changed: a shape, a line, a gradient, a fill, a Magic
//! Wand click, a text, a 3D model. The layer is worked out afresh from how it was without it each time, so
//! nothing gets worse by changing it often. It ends when something else is begun.

use crate::brush::{ink_px, Ink};
use crate::coverage::Mask;
use crate::document::Document;
use crate::editor::{Button, DrawMode, Options, Tool};
use crate::flood::{find, Found, Like};
use crate::geom::{pt, Affine, Mods, Pt, Rect};
use crate::gradient::Gradient;
use crate::model::{shape::{Carve, What}, Figure, Spread};
use crate::pattern::Paint;
use crate::raster::{Raster, TILE};
use crate::selection::{Combine, Selection};
use crate::stroke;
use crate::transform::{Frame, Grip};
use crate::Px;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Curve {
    Straight,
    /// Goes through all four points.
    #[default]
    Spline,
    /// The middle two only pull.
    Bezier,
}

impl Curve {
    pub const ALL: [Curve; 3] = [Curve::Straight, Curve::Spline, Curve::Bezier];

    pub fn label(self) -> &'static str {
        match self {
            Curve::Straight => "Straight",
            Curve::Spline => "Spline: goes through every handle",
            Curve::Bezier => "Bézier: the middle handles pull",
        }
    }
}

/// Typed text as pixels, put there by whoever knows about fonts. Alpha is only how much of the
/// pixel a letter covers; how see-through the colour is comes on top.
#[derive(Debug, Default)]
pub struct Stamp {
    /// Where its top left is from the place clicked.
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub px: Vec<Px>,
}

impl Stamp {
    pub fn at(&self, p: Pt) -> Rect {
        let (x, y) = (p.x as i32 + self.x, p.y as i32 + self.y);
        Rect::new(x, y, x + self.w, y + (self.px.len() as i32).checked_div(self.w).unwrap_or(0))
    }
}

#[derive(Clone, Debug, Default)]
pub struct Text {
    /// Where it was clicked: always a whole pixel.
    pub at: Pt,
    pub words: String,
    /// Where typing goes, in bytes.
    pub caret: usize,
    pub stamp: Arc<Stamp>,
    /// The box the lines take up, and the bottom of the caret, both from `at`.
    pub room: (Pt, Pt),
    pub foot: Pt,
    /// How tall the caret is.
    pub tall: f64,
}

/// A fill is found again only when what decides it changed, not for another colour.
pub(crate) type Asked = ((i32, i32), u64, [bool; 4]);

#[derive(Clone, Debug)]
pub enum Item {
    Shape { frame: Frame, right: bool },
    Line { p: [Pt; 4], right: bool },
    Gradient { a: Pt, b: Pt, right: bool },
    Fill { at: Pt, right: bool, global: bool, image: bool, found: Option<(Asked, Arc<Mask>)> },
    Wand { at: Pt, global: bool, how: Combine },
    Text(Text),
    Model(Figure),
    /// A shape on a 3D model, or a cut through it.
    Carve(Box<Carve>),
}

/// What the mouse has hold of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hold {
    /// Drawing it out for the first time.
    New,
    Nub(usize),
    Move,
    Turn,
    /// A 3D model, round and from above.
    Spin,
    Frame(Grip),
    /// Not held but clicked: the two colours change places.
    Swap,
}

#[derive(Clone)]
pub struct Open {
    pub item: Item,
    pub layer: usize,
    /// The layer without it.
    base: Raster,
    /// The 3D model it is painted on, as that was without it. `base` then is what there is to see of
    /// its surface.
    pub(crate) on: Option<Arc<Figure>>,
    /// Where a fill on a model goes.
    pub(crate) spread: Option<((Asked, u64), Option<Arc<Spread>>)>,
    /// What was selected when it was begun.
    pub(crate) only: Option<Arc<Selection>>,
    /// The settings it was last drawn with.
    pub o: Options,
    /// Where it is on the layer.
    touched: Rect,
}

const STEP: f64 = 15.0;

/// `p` moved so that the line from `from` runs at a multiple of fifteen degrees.
pub(crate) fn steady(from: Pt, p: Pt) -> Pt {
    let d = p - from;
    let step = STEP.to_radians();
    let angle = (d.y.atan2(d.x) / step).round() * step;
    let len = d.x * angle.cos() + d.y * angle.sin();
    pt(from.x + len * angle.cos(), from.y + len * angle.sin())
}

impl Item {
    pub fn tool(&self) -> Tool {
        match self {
            Item::Shape { .. } => Tool::Shapes,
            Item::Line { .. } => Tool::Line,
            Item::Gradient { .. } => Tool::Gradient,
            Item::Fill { .. } => Tool::PaintBucket,
            Item::Wand { .. } => Tool::MagicWand,
            Item::Text(_) => Tool::Text,
            Item::Model(_) => Tool::Model,
            Item::Carve(c) => if matches!(c.what, What::Cut { .. }) { Tool::Cut } else { Tool::Solid },
        }
    }

    /// What a step that changed it is called.
    pub fn step(&self, hold: Option<Hold>) -> &'static str {
        match (self, hold) {
            (Item::Shape { .. }, Some(Hold::Frame(Grip::Nub(..)))) => "Resize Shape",
            (Item::Shape { .. }, Some(Hold::Frame(Grip::Turn))) => "Rotate Shape",
            (Item::Shape { .. }, Some(Hold::Frame(Grip::Pivot))) => "Move Rotation Point",
            (Item::Shape { .. }, Some(_)) => "Move Shape",
            (Item::Shape { .. }, None) => "Change Shape",
            (Item::Line { .. }, Some(Hold::Nub(_))) => "Bend Line",
            (Item::Line { .. }, Some(Hold::Turn)) => "Rotate Line",
            (Item::Line { .. }, Some(_)) => "Move Line",
            (Item::Line { .. }, None) => "Change Line",
            (Item::Gradient { .. }, Some(_)) => "Move Gradient",
            (Item::Gradient { .. }, None) => "Change Gradient",
            (Item::Fill { .. }, Some(_)) => "Move Fill",
            (Item::Fill { .. }, None) => "Change Fill",
            (Item::Wand { .. }, Some(_)) => "Move Magic Wand",
            (Item::Wand { .. }, None) => "Change Magic Wand",
            (Item::Text(_), Some(_)) => "Move Text",
            (Item::Text(_), None) => "Change Text",
            (Item::Model(_), Some(Hold::Spin)) => "Turn 3D Model",
            (Item::Model(_), Some(Hold::Turn)) => "Roll 3D Model",
            (Item::Model(_), Some(Hold::Nub(_))) => "Resize 3D Model",
            (Item::Model(_), Some(_)) => "Move 3D Model",
            (Item::Model(_), None) => "Change 3D Model",
            (Item::Carve(_), Some(Hold::Spin)) => "Turn 3D Model",
            (Item::Carve(c), hold) => match (&c.what, hold) {
                (What::Cut { .. }, Some(Hold::Nub(_))) => "Turn 3D Cut",
                (What::Cut { .. }, Some(_)) => "Move 3D Cut",
                (What::Cut { .. }, None) => "Change 3D Cut",
                (What::Shape(_), Some(Hold::Nub(_))) => "Resize 3D Shape",
                (What::Shape(_), Some(Hold::Turn)) => "Turn 3D Shape",
                (What::Shape(_), Some(_)) => "Move 3D Shape",
                (What::Shape(_), None) => "Change 3D Shape",
            },
        }
    }

    /// The points that can be dragged one by one. A shape has a frame instead.
    pub fn nubs(&self) -> Vec<Pt> {
        match self {
            Item::Line { p, .. } => p.to_vec(),
            Item::Model(f) => f.corners().map_or(vec![], |c| c.to_vec()),
            Item::Carve(c) => c.nubs(),
            _ => vec![],
        }
    }

    pub fn ends(&self) -> Option<(Pt, Pt)> {
        match self {
            Item::Gradient { a, b, .. } => Some((*a, *b)),
            _ => None,
        }
    }

    pub fn frame(&self) -> Option<&Frame> {
        match self {
            Item::Shape { frame, .. } => Some(frame),
            _ => None,
        }
    }

    /// The place a fill or a wand starts looking from.
    pub fn origin(&self) -> Option<Pt> {
        match self {
            Item::Fill { at, .. } | Item::Wand { at, .. } => Some(*at),
            _ => None,
        }
    }

    /// The middle of the square with arrows that moves all of it. `reach` is how near counts as on it.
    pub fn handle(&self, reach: f64) -> Pt {
        let off = pt(reach * 2.6, reach * 2.6);
        off + match self {
            Item::Shape { frame, .. } => {
                let c = Frame::NUBS.map(|(i, j)| frame.nub(i, j));
                pt(c.iter().map(|p| p.x).fold(f64::MIN, f64::max), c.iter().map(|p| p.y).fold(f64::MIN, f64::max))
            }
            Item::Line { p, .. } => p[3],
            Item::Gradient { b, .. } => *b,
            Item::Fill { at, .. } | Item::Wand { at, .. } => *at,
            Item::Text(t) => t.at + t.foot,
            Item::Model(f) => f.corners().map_or(f.pose.at, |c| c[2]),
            Item::Carve(c) => c.corner(),
        }
    }

    pub fn moved(&self, by: Pt) -> Item {
        let by = pt(by.x.round(), by.y.round());
        let mut to = self.clone();
        match &mut to {
            Item::Shape { frame, .. } => frame.centre = frame.centre + by,
            Item::Line { p, .. } => p.iter_mut().for_each(|p| *p = *p + by),
            Item::Gradient { a, b, .. } => (*a, *b) = (*a + by, *b + by),
            Item::Fill { at, .. } | Item::Wand { at, .. } => *at = *at + by,
            Item::Text(t) => t.at = t.at + by,
            Item::Model(f) => f.pose.shift(by),
            Item::Carve(c) => **c = c.shifted(by),
        }
        to
    }

    /// As it is after dragging from `start` to `p`, this being how it was before the drag.
    pub fn dragged(&self, hold: Hold, start: Pt, p: Pt, m: Mods, o: &Options) -> Item {
        let mut to = self.clone();
        match (&mut to, hold) {
            (Item::Carve(c), _) => **c = c.dragged(hold, start, p, m),
            (_, Hold::Move) => return self.moved(p - start),
            (Item::Model(f), _) => f.pose = f.dragged(hold, start, p, m),
            (Item::Shape { frame, .. }, Hold::New) => *frame = Frame::new(box_between(start, p, m)),
            (Item::Shape { frame, .. }, Hold::Frame(g)) => *frame = frame.dragged(g, start, p, m),
            (Item::Line { p: q, .. }, Hold::New) => {
                let a = on_pixel(start, o.tip.size);
                let b = on_pixel(if m.shift { steady(start, p) } else { p }, o.tip.size);
                let a = if m.alt { a + a - b } else { a };
                *q = [a, a.lerp(b, 1.0 / 3.0), a.lerp(b, 2.0 / 3.0), b];
            }
            (Item::Line { p: q, .. }, Hold::Nub(i)) => {
                let to = q[i] + p - start;
                q[i] = on_pixel(if m.shift { steady(q[if i == 0 { 1 } else { i - 1 }], to) } else { to }, o.tip.size);
            }
            (Item::Line { p: q, .. }, Hold::Turn) => {
                let (lo, hi) = extent(q);
                let c = lo.mid(hi);
                let at = |q: Pt| (q.y - c.y).atan2(q.x - c.x);
                let mut angle = at(p) - at(start);
                if m.shift {
                    let step = STEP.to_radians();
                    angle = (angle / step).round() * step;
                }
                q.iter_mut().for_each(|p| *p = c + Affine::rotate(angle).apply(*p - c));
            }
            (Item::Gradient { a, b, .. }, Hold::New) => {
                *a = start;
                *b = if m.shift { steady(start, p) } else { p };
            }
            (Item::Gradient { a, b, .. }, Hold::Nub(i)) => {
                let (held, other) = if i == 0 { (a, *b) } else { (b, *a) };
                let to = *held + p - start;
                *held = if m.shift { steady(other, to) } else { to };
            }
            _ => {}
        }
        to
    }
}

fn extent(p: &[Pt]) -> (Pt, Pt) {
    p.iter().fold((p[0], p[0]), |(a, b), p| (pt(a.x.min(p.x), a.y.min(p.y)), pt(b.x.max(p.x), b.y.max(p.y))))
}

/// The box a shape is drawn in: whole pixels, both the first and the last one in it.
fn box_between(a: Pt, b: Pt, m: Mods) -> (Pt, Pt) {
    let (mut w, mut h) = (b.x - a.x, b.y - a.y);
    if m.shift {
        let n = w.abs().max(h.abs());
        (w, h) = (n.copysign(w), n.copysign(h));
    }
    let from = if m.alt { pt(a.x - w, a.y - h) } else { a };
    let to = pt(a.x + w, a.y + h);
    let side = |p: f64, q: f64| {
        let (lo, hi) = (p.min(q).floor(), p.max(q).ceil());
        (lo, hi.max(lo + 1.0))
    };
    let ((x0, x1), (y0, y1)) = (side(from.x, to.x), side(from.y, to.y));
    // Rounding outwards on one side and not on the other can make a square one pixel off.
    if m.shift {
        let n = (x1 - x0).max(y1 - y0);
        return (pt(x0, y0), pt(x0 + n, y0 + n));
    }
    (pt(x0, y0), pt(x1, y1))
}

/// Where the middle of a line this wide goes so that its edges fall between pixels.
fn on_pixel(p: Pt, width: f64) -> Pt {
    if width.round() as i64 % 2 == 1 {
        pt(p.x.floor() + 0.5, p.y.floor() + 0.5)
    } else {
        pt(p.x.round(), p.y.round())
    }
}

/// The line as short straight bits.
pub fn curve(p: &[Pt; 4], how: Curve) -> Vec<Pt> {
    let bezier = |a: Pt, b: Pt, c: Pt, d: Pt, out: &mut Vec<Pt>| {
        let n = ((a.dist(b) + b.dist(c) + c.dist(d)) / 3.0).sqrt().ceil().clamp(6.0, 400.0) as usize * 2;
        for i in 1..=n {
            let t = i as f64 / n as f64;
            let (ab, bc, cd) = (a.lerp(b, t), b.lerp(c, t), c.lerp(d, t));
            out.push(ab.lerp(bc, t).lerp(bc.lerp(cd, t), t));
        }
    };
    match how {
        Curve::Straight => p.to_vec(),
        Curve::Bezier => {
            let mut v = vec![p[0]];
            bezier(p[0], p[1], p[2], p[3], &mut v);
            v
        }
        Curve::Spline => {
            let mut v = vec![p[0]];
            for i in 0..3usize {
                // Each point is left in the direction its neighbours lie.
                let (before, after) = (p[i.saturating_sub(1)], p[(i + 2).min(3)]);
                let third = |d: Pt| pt(d.x / 6.0, d.y / 6.0);
                bezier(p[i], p[i] + third(p[i + 1] - before), p[i + 1] - third(after - p[i]), p[i + 1], &mut v);
            }
            v
        }
    }
}

/// How far `p` is from a line of straight bits.
fn away(p: Pt, line: &[Pt]) -> f64 {
    line.windows(2)
        .map(|w| {
            let d = w[1] - w[0];
            let len2 = d.x * d.x + d.y * d.y;
            let t = if len2 > 0.0 { (((p.x - w[0].x) * d.x + (p.y - w[0].y) * d.y) / len2).clamp(0.0, 1.0) } else { 0.0 };
            w[0].lerp(w[1], t).dist(p)
        })
        .fold(f64::MAX, f64::min)
}

impl Open {
    pub fn new(item: Item, doc: &Document, o: &Options) -> Open {
        Open { item, layer: doc.active, base: doc.layer().px.clone(), on: None, spread: None, only: doc.selection.clone(), o: o.clone(), touched: Rect::EMPTY }
    }

    /// On the surface of a 3D model, which is what `bare` shows of it.
    pub(crate) fn onto(self, model: Arc<Figure>, bare: &Raster) -> Open {
        Open { base: bare.clone(), on: Some(model), ..self }
    }

    /// The model on the layer being worked on. That layer has nothing else on it.
    pub fn figure(f: &Figure, doc: &Document) -> Open {
        let o = Options { model: f.pose.looks, ..Options::default() };
        Open { base: Raster::new(doc.w, doc.h), only: None, ..Open::new(Item::Model(f.clone()), doc, &o) }
    }

    pub fn tile_ptrs(&self) -> impl Iterator<Item = usize> + '_ {
        self.base.tile_ptrs()
    }

    /// A model that is only kept for this.
    pub fn beneath(&self) -> Option<&Figure> {
        match &self.item {
            Item::Carve(c) => Some(&c.base),
            _ => None,
        }
    }

    /// What pressing the button at `p` takes hold of. `None` is nothing: something new starts there.
    pub fn hold(&self, p: Pt, b: Button, reach: f64) -> Option<Hold> {
        let right = b == Button::Right;
        if let Item::Model(f) = &self.item {
            return Some(f.hold(p, right, reach));
        }
        if let Item::Carve(c) = &self.item {
            return c.hold(p, right, reach);
        }
        if let Some((a, b)) = self.item.ends() {
            if let Some(i) = [b, a].iter().position(|q| q.dist(p) <= reach) {
                return Some(if right { Hold::Swap } else { Hold::Nub(1 - i) });
            }
        }
        if let Some(i) = self.item.nubs().iter().rposition(|q| q.dist(p) <= reach) {
            return Some(Hold::Nub(i));
        }
        let h = self.item.handle(reach);
        if (p.x - h.x).abs() <= reach && (p.y - h.y).abs() <= reach {
            return Some(Hold::Move);
        }
        match &self.item {
            Item::Shape { frame, .. } => match frame.grip(p, reach)? {
                Grip::Move | Grip::Turn | Grip::Pivot if right => Some(Hold::Frame(Grip::Turn)),
                g => Some(Hold::Frame(g)),
            },
            Item::Line { p: q, .. } => {
                let (lo, hi) = extent(q);
                let wide = reach * 4.0;
                if right {
                    let near = p.x > lo.x - wide && p.x < hi.x + wide && p.y > lo.y - wide && p.y < hi.y + wide;
                    return near.then_some(Hold::Turn);
                }
                (away(p, &curve(q, self.o.curve)) <= reach.max(self.o.tip.size / 2.0)).then_some(Hold::Move)
            }
            _ => None,
        }
    }

    /// What the layer looks like with it, the way it is now, and where that changed. The wand changes
    /// what is selected instead, and a model stands on its layer already.
    pub fn draw(&mut self, doc: &mut Document) -> (Option<Raster>, Rect) {
        if let Item::Model(f) = &mut self.item {
            // Its pixels take longer than a hand waits: `Editor::undrawn` asks for them.
            f.pose.looks = self.o.model;
            f.follow();
            return (None, stand(doc, self.layer, f));
        }
        if let Item::Carve(_) = &self.item {
            // That takes longer still: `Editor::carve`.
            return (None, Rect::EMPTY);
        }
        let was = self.touched;
        let o = self.o.clone();
        let mut px = self.base.clone();
        let only = self.only.clone();
        let only = only.as_deref().map(|s| s.mask());
        let room = only.map_or(px.bounds(), |m| m.area);
        let all = px.bounds();
        let colors = |right: bool| if right { (o.secondary, o.primary) } else { (o.primary, o.secondary) };
        let ink = |c: Px| o.blend.map_or(Ink::Overwrite(c), |m| Ink::Paint(c, m));
        self.touched = Rect::EMPTY;
        let mut fill = |px: &mut Raster, cover: &Mask, with: Paint| {
            let area = cover.area.and(room);
            px.edit(area, |x, y, row| {
                let (mut cov, mut sel) = ([0u8; TILE], [255u8; TILE]);
                let n = row.len();
                cover.read_row(x, y, &mut cov[..n]);
                if let Some(m) = only {
                    m.read_row(x, y, &mut sel[..n]);
                }
                for i in 0..n {
                    if cov[i] > 0 {
                        row[i] = ink_px(ink(with.at(x + i as i32, y)), row[i], cov[i] as f32 * sel[i] as f32 / 65025.0);
                    }
                }
            });
            self.touched = self.touched.or(area);
        };
        let solid = |c: Px| Paint { fill: Default::default(), front: c, back: c };
        match &mut self.item {
            Item::Shape { frame, right } => {
                let (first, second) = colors(*right);
                let lined = o.draw != DrawMode::Filled;
                let (w, h) = ((frame.from.1.x - frame.from.0.x) * frame.sx.abs(), (frame.from.1.y - frame.from.0.y) * frame.sy.abs());
                // The line runs inside the box.
                let width = if lined { o.tip.size.min(w).min(h) } else { 0.0 };
                let back = pt((width - w) / 2.0, (width - h) / 2.0);
                let turn = Affine::translate(back.x, back.y)
                    .then(Affine::scale(frame.sx.signum(), frame.sy.signum()))
                    .then(if frame.angle == 0.0 { Affine::IDENTITY } else { Affine::rotate(frame.angle) })
                    .then(Affine::translate(frame.centre.x, frame.centre.y));
                let corner = (o.corner - width / 2.0).max(0.0);
                let rings: Vec<Vec<Pt>> = o.shape.outline((w - width).max(0.01), (h - width).max(0.01), corner).into_iter().map(|r| r.into_iter().map(|p| turn.apply(p)).collect()).collect();
                if o.draw != DrawMode::Outline {
                    let front = if o.draw == DrawMode::Filled { first } else { second };
                    let back = if o.draw == DrawMode::Filled { second } else { first };
                    fill(&mut px, &Mask::fill(&rings, all, o.tip.smooth), Paint { fill: o.fill, front, back });
                }
                if lined {
                    // A box that is all line has nothing left to go round.
                    let lines: Vec<Vec<Pt>> = rings.iter().flat_map(|r| stroke::outline(r, true, width, o.dash, Default::default(), false)).collect();
                    let with = if o.draw == DrawMode::Outline { Paint { fill: o.fill, front: first, back: second } } else { solid(first) };
                    fill(&mut px, &Mask::fill(&lines, all, o.tip.smooth), with);
                }
            }
            Item::Line { p, right } => {
                let (front, back) = colors(*right);
                let lines = stroke::outline(&curve(p, o.curve), false, o.tip.size, o.dash, o.caps, true);
                fill(&mut px, &Mask::fill(&lines, all, o.tip.smooth), Paint { fill: o.fill, front, back });
            }
            Item::Gradient { a, b, right } => {
                let (from, to) = colors(*right);
                let g = Gradient { a: *a, b: *b, kind: o.gradient, repeat: o.repeat, from, to, fade: o.fade, smooth: o.tip.smooth };
                if a.dist(*b) > 0.0 {
                    g.draw(&mut px, &self.base, room, o.blend, only);
                    self.touched = room;
                }
            }
            Item::Fill { at, right, global, image, found } => {
                let (front, back) = colors(*right);
                let at = (at.x.floor() as i32, at.y.floor() as i32);
                let asked = (at, o.tolerance.to_bits(), [o.global | *global, o.pick_all | *image, o.straight, o.tip.smooth]);
                if found.as_ref().is_none_or(|f| f.0 != asked) {
                    let f = look(doc, self.layer, &self.base, at, &o, asked.2[0], asked.2[1], only);
                    *found = Some((asked, Arc::new(f.map_or(Mask::default(), |f| f.mask(o.tip.smooth)))));
                }
                let cover = found.as_ref().expect("just looked").1.clone();
                fill(&mut px, &cover, Paint { fill: o.fill, front, back });
            }
            Item::Wand { at, global, how } => {
                let at = (at.x.floor() as i32, at.y.floor() as i32);
                let f = look(doc, self.layer, &self.base, at, &o, o.global | *global, o.pick_all, None);
                let new = f.and_then(|f| Selection::found(&f, all));
                doc.selection = Selection::combine(self.only.as_deref(), new, *how, all).map(Arc::new);
                return (None, Rect::EMPTY);
            }
            Item::Text(t) => {
                let r = t.stamp.at(t.at);
                let alpha = o.primary[3];
                let area = r.and(room);
                px.edit(area, |x, y, row| {
                    let from = (y - r.y0) as usize * t.stamp.w as usize + (x - r.x0) as usize;
                    for ((x, under), s) in (x..).zip(row).zip(&t.stamp.px[from..]) {
                        if s[3] > 0 {
                            let k = s[3] as f32 * only.map_or(255, |m| m.get(x, y)) as f32 / 65025.0;
                            *under = ink_px(ink([s[0], s[1], s[2], alpha]), *under, k);
                        }
                    }
                });
                self.touched = area;
            }
            Item::Model(_) | Item::Carve(_) => {}
        }
        px.tidy(self.touched);
        (Some(px), was.or(self.touched))
    }
}

/// Puts a model on its layer, the way it was last drawn, and the layers linked to it follow.
/// Returns what has to be looked at again.
pub(crate) fn stand(doc: &mut Document, layer: usize, f: &Figure) -> Rect {
    let l = Arc::make_mut(&mut doc.layers[layer]);
    l.model = Some(Arc::new(f.clone()));
    let was = std::mem::replace(&mut l.px, f.px().clone());
    was.changed_from(f.px()).or(follow_link(doc, layer))
}

/// The layers linked to the model on this one become what it is, each with its own color shown.
pub(crate) fn follow_link(doc: &mut Document, layer: usize) -> Rect {
    let Some(f) = doc.layers[layer].figure().filter(|f| f.pose.link != 0).cloned() else { return Rect::EMPTY };
    let mut r = Rect::EMPTY;
    for j in (0..doc.layers.len()).filter(|j| *j != layer) {
        let Some(g) = doc.layers[j].figure().and_then(|g| g.mate(&f)) else { continue };
        let l = Arc::make_mut(&mut doc.layers[j]);
        let was = std::mem::replace(&mut l.px, g.px().clone());
        r = r.or(was.changed_from(g.px()));
        l.model = Some(Arc::new(g));
    }
    r
}

/// The pixels like the one at `at`, on the layer or in the whole picture. `None` outside it.
#[allow(clippy::too_many_arguments)]
fn look(doc: &Document, layer: usize, base: &Raster, at: (i32, i32), o: &Options, global: bool, image: bool, within: Option<&Mask>) -> Option<Found> {
    if !doc.bounds().contains(at.0, at.1) || within.is_some_and(|m| m.get(at.0, at.1) == 0) {
        return None;
    }
    let found = if image {
        let mut clean = doc.clone();
        Arc::make_mut(&mut clean.layers[layer]).px = base.clone();
        let mut one = [[0; 4]];
        clean.compose(Rect::new(at.0, at.1, at.0 + 1, at.1 + 1), &mut one, 1);
        let like = Like::new(one[0], o.tolerance, o.straight);
        find(doc.w, doc.h, |y, out| clean.compose(Rect::new(0, y, doc.w as i32, y + 1), out, doc.w as usize), at, like, global, within)
    } else {
        let like = Like::new(base.get(at.0, at.1), o.tolerance, o.straight);
        find(doc.w, doc.h, |y, out| base.read_row(0, y, out), at, like, global, within)
    };
    (!found.is_empty()).then_some(found)
}
