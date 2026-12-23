//! Things done to the whole picture: flipping, turning, resizing, cropping, flattening.

use crate::blend::{acc_of, lit_of, px_of, unlit, BlendMode};
use crate::document::{Document, Layer};
use crate::geom::{pt, Affine, Rect};
use crate::raster::Raster;
use crate::transform::{keep_inside, weight, Sampling};
use crate::Px;
use rayon::prelude::*;
use std::sync::Arc;

/// Every layer put through `f`, which does what `by` says; the picture takes the size that comes out.
fn each_layer(doc: &mut Document, by: Affine, exact: bool, f: impl Fn(&Raster) -> Raster) {
    for l in &mut doc.layers {
        let px = f(&l.px);
        Arc::make_mut(l).through(&by, px, exact);
    }
    (doc.w, doc.h) = (doc.layers[0].px.w, doc.layers[0].px.h);
}

/// Builds a picture of `w` by `h` by asking where each pixel comes from.
fn pick(src: &Raster, w: u32, h: u32, from: impl Fn(i32, i32) -> (i32, i32) + Sync) -> Raster {
    let all = src.to_pixels();
    let sw = src.w as i32;
    let mut out = vec![[0; 4]; w as usize * h as usize];
    out.par_chunks_mut(w.max(1) as usize).enumerate().for_each(|(y, row)| {
        for (x, o) in row.iter_mut().enumerate() {
            let (sx, sy) = from(x as i32, y as i32);
            *o = all[(sy * sw + sx) as usize];
        }
    });
    Raster::from_pixels(w, h, &out)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    FlipAcross,
    FlipDown,
    Right,
    Left,
    Half,
}

impl Turn {
    /// As the history calls it, for the picture and for a layer alike.
    pub fn name(self) -> &'static str {
        match self {
            Turn::FlipAcross => "Flip Horizontal",
            Turn::FlipDown => "Flip Vertical",
            Turn::Right => "Rotate 90° Clockwise",
            Turn::Left => "Rotate 90° Counter-Clockwise",
            Turn::Half => "Rotate 180°",
        }
    }
}

fn turned(src: &Raster, t: Turn) -> Raster {
    let (w, h) = (src.w as i32, src.h as i32);
    match t {
        Turn::FlipAcross => pick(src, src.w, src.h, |x, y| (w - 1 - x, y)),
        Turn::FlipDown => pick(src, src.w, src.h, |x, y| (x, h - 1 - y)),
        Turn::Half => pick(src, src.w, src.h, |x, y| (w - 1 - x, h - 1 - y)),
        Turn::Right => pick(src, src.h, src.w, |x, y| (y, h - 1 - x)),
        Turn::Left => pick(src, src.h, src.w, |x, y| (w - 1 - y, x)),
    }
}

impl Turn {
    /// What it does to a picture of that size.
    fn affine(self, (w, h): (u32, u32)) -> Affine {
        let (w, h) = (w as f64, h as f64);
        let m = |a, b, c, d, e, f| Affine { a, b, c, d, e, f };
        match self {
            Turn::FlipAcross => m(-1.0, 0.0, 0.0, 1.0, w, 0.0),
            Turn::FlipDown => m(1.0, 0.0, 0.0, -1.0, 0.0, h),
            Turn::Half => m(-1.0, 0.0, 0.0, -1.0, w, h),
            Turn::Right => m(0.0, 1.0, -1.0, 0.0, h, 0.0),
            Turn::Left => m(0.0, -1.0, 1.0, 0.0, 0.0, w),
        }
    }
}

/// Flips or turns every layer, and the selection with it.
pub fn turn(doc: &mut Document, t: Turn) {
    let by = t.affine((doc.w, doc.h));
    each_layer(doc, by, true, |r| turned(r, t));
    let clip = doc.bounds();
    doc.selection = doc.selection.take().and_then(|s| s.moved(by)?.reclipped(clip)).map(Arc::new);
}

/// Flips just the layer being worked on.
pub fn turn_layer(doc: &mut Document, t: Turn) {
    let by = t.affine((doc.w, doc.h));
    let l = doc.layer_mut();
    l.through(&by, turned(&l.px, t), true);
}

pub fn resize(doc: &mut Document, w: u32, h: u32, how: Sampling, lit: bool) {
    let by = Affine::scale(w as f64 / doc.w as f64, h as f64 / doc.h as f64);
    each_layer(doc, by, false, |r| resized(r, w, h, how, lit));
    let clip = doc.bounds();
    doc.selection = doc.selection.take().and_then(|s| s.moved(by)?.reclipped(clip)).map(Arc::new);
}

/// Across first, then down, each new pixel a weighing of the old ones it covers. `lit`: weighed
/// as light, so a fine black and white pattern made smaller stays as bright (gamma correction).
pub fn resized(src: &Raster, w: u32, h: u32, how: Sampling, lit: bool) -> Raster {
    let (sw, sh) = (src.w as usize, src.h as usize);
    if how == Sampling::Nearest {
        return pick(src, w, h, |x, y| {
            let at = |v: i32, n: u32, s: usize| (((v as f64 + 0.5) * s as f64 / n as f64) as i32).min(s as i32 - 1);
            (at(x, w, sw), at(y, h, sh))
        });
    }
    let (wx, wy) = (Weights::new(sw, w as usize, how), Weights::new(sh, h as usize, how));
    let mut mid = vec![[0.0f32; 4]; w as usize * sh];
    mid.par_chunks_mut(w as usize).enumerate().for_each(|(y, row)| {
        let mut line = vec![[0u8; 4]; sw];
        src.read_row(0, y as i32, &mut line);
        let line: Vec<_> = line.into_iter().map(if lit { lit_of } else { acc_of }).collect();
        for (x, o) in row.iter_mut().enumerate() {
            let (from, ks) = wx.of(x);
            for (c, k) in line[from..].iter().zip(ks) {
                for i in 0..4 {
                    o[i] += c[i] * k;
                }
            }
        }
    });
    let mut out: Vec<Px> = vec![[0; 4]; w as usize * h as usize];
    out.par_chunks_mut(w as usize).enumerate().for_each(|(y, row)| {
        let (from, ks) = wy.of(y);
        let mut sum = vec![[0.0f32; 4]; row.len()];
        for (j, k) in ks.iter().enumerate() {
            for (s, c) in sum.iter_mut().zip(&mid[(from + j) * w as usize..]) {
                for i in 0..4 {
                    s[i] += c[i] * k;
                }
            }
        }
        for (o, s) in row.iter_mut().zip(sum) {
            let a = s[3].clamp(0.0, 1.0);
            let s = if lit { unlit([s[0].clamp(0.0, a), s[1].clamp(0.0, a), s[2].clamp(0.0, a), a]) } else { s };
            *o = px_of([s[0].clamp(0.0, a), s[1].clamp(0.0, a), s[2].clamp(0.0, a), a]);
        }
    });
    Raster::from_pixels(w, h, &out)
}

/// For each new pixel, which old ones count and how much.
struct Weights {
    from: Vec<usize>,
    k: Vec<f32>,
    n: usize,
}

impl Weights {
    fn new(old: usize, new: usize, how: Sampling) -> Weights {
        let ratio = old as f64 / new as f64;
        // Making it smaller, each new pixel takes in as many old ones as it covers.
        let wide = ratio.max(1.0);
        let reach = match how {
            Sampling::Nearest => 0.5,
            Sampling::Bilinear => 1.0,
            Sampling::Bicubic => 2.0,
            Sampling::Lanczos => 3.0,
        } * wide;
        let n = ((reach * 2.0).ceil() as usize + 1).min(old);
        let (mut from, mut k) = (Vec::with_capacity(new), Vec::with_capacity(new * n));
        for i in 0..new {
            let mid = (i as f64 + 0.5) * ratio;
            let first = ((mid - reach).floor().max(0.0) as usize).min(old - n);
            let ws: Vec<f64> = (first..first + n).map(|j| weight(how, (j as f64 + 0.5 - mid) / wide)).collect();
            let sum: f64 = ws.iter().sum();
            from.push(first);
            k.extend(ws.iter().map(|w| (w / sum) as f32));
        }
        Weights { from, k, n }
    }
    fn of(&self, i: usize) -> (usize, &[f32]) {
        (self.from[i], &self.k[i * self.n..][..self.n])
    }
}

/// Makes the picture bigger or smaller round what is in it. `anchor` is where the old picture
/// sits in the new one, 0 to 2 each way (0 = left or top, 1 = middle, 2 = right or bottom).
pub fn canvas_size(doc: &mut Document, w: u32, h: u32, anchor: (u8, u8), fill: Px) {
    let off = |new: u32, old: u32, a: u8| (new as i32 - old as i32) * a as i32 / 2;
    let (dx, dy) = (off(w, doc.w, anchor.0), off(h, doc.h, anchor.1));
    place(doc, w, h, dx, dy, fill);
}

/// As large as a picture grows to hold its 3D models.
const MOST_ROOM: i32 = 16_384;

/// A picture of nothing but 3D models grows round them, so that none is cut off at its edge however it
/// is turned (`Figure::room`). `exact`: it becomes just that large, also smaller. The models keep their
/// size when they are seen from another side. Says whether the picture changed.
pub fn make_room(doc: &mut Document, exact: bool) -> bool {
    if !doc.only_models() {
        return false;
    }
    for l in &mut doc.layers {
        if l.figure().is_some_and(|f| !f.keeps_size()) {
            let l = Arc::make_mut(l);
            if let Some(f) = l.model.as_mut() {
                Arc::make_mut(f).keep_size();
            }
        }
    }
    let rooms = doc.layers.iter().filter_map(|l| l.figure()).fold(Rect::EMPTY, |r, f| r.or(f.room()));
    grow_to(doc, if exact { rooms } else { rooms.or(doc.bounds()) })
}

/// The picture becomes `need`, a rectangle in its pixels as they are now; what is in it stays where it is.
/// Not past `MOST_ROOM`. Says whether it changed.
pub fn grow_to(doc: &mut Document, need: Rect) -> bool {
    if need.is_empty() || need == doc.bounds() || need.w() > MOST_ROOM || need.h() > MOST_ROOM {
        return false;
    }
    let (dx, dy) = (-need.x0, -need.y0);
    place(doc, need.w() as u32, need.h() as u32, dx, dy, [0; 4]);
    doc.at = (doc.at.0 - dx, doc.at.1 - dy);
    true
}

/// `px` in a picture `w` by `h`, with what was at its top left at `dx`, `dy`.
pub(crate) fn moved(px: &Raster, (w, h): (u32, u32), dx: i32, dy: i32, fill: Option<Px>) -> Raster {
    let old = Rect::new(dx, dy, dx + px.w as i32, dy + px.h as i32);
    let mut out = match fill {
        Some(c) => Raster::filled(w, h, c),
        None => Raster::new(w, h),
    };
    out.edit(old, |x, y, row| px.read_row(x - dx, y - dy, row));
    out.tidy(Rect::sized(w, h));
    out
}

/// The picture becomes `w` by `h`, with what was at its top left at `dx`, `dy`.
fn place(doc: &mut Document, w: u32, h: u32, dx: i32, dy: i32, fill: Px) {
    let by = Affine::translate(dx as f64, dy as f64);
    for l in &mut doc.layers {
        let l = Arc::make_mut(l);
        let out = moved(&l.px, (w, h), dx, dy, l.background.then_some(fill));
        l.through(&by, out, true);
    }
    (doc.w, doc.h) = (w, h);
    let clip = doc.bounds();
    doc.selection = doc.selection.take().and_then(|s| s.moved(by)?.reclipped(clip)).map(Arc::new);
}

/// Cuts the picture down to what is selected. Says whether there was anything to cut to.
pub fn crop(doc: &mut Document) -> bool {
    let Some(s) = doc.selection.clone() else { return false };
    let mask = s.mask();
    let a = mask.area;
    if a.is_empty() {
        return false;
    }
    // All of what is left was selected: a 3D model stays one.
    let square = (a.y0..a.y1).all(|y| (a.x0..a.x1).all(|x| mask.get(x, y) == 255));
    for l in &mut doc.layers {
        let l = Arc::make_mut(l);
        if !square {
            l.model = None;
            keep_inside(&mut l.px, mask);
        }
        let mut out = Raster::new(a.w() as u32, a.h() as u32);
        out.edit(out.bounds(), |x, y, row| l.px.read_row(x + a.x0, y + a.y0, row));
        out.tidy(out.bounds());
        l.through(&Affine::translate(-a.x0 as f64, -a.y0 as f64), out, true);
    }
    (doc.w, doc.h) = (a.w() as u32, a.h() as u32);
    doc.selection = None;
    true
}

pub fn flatten(doc: &mut Document) {
    let mut l = Layer::new("Background", doc.flat());
    l.background = true;
    doc.layers = vec![Arc::new(l)];
    doc.active = 0;
}

/// Puts the layer being worked on onto the one below it.
pub fn merge_down(doc: &mut Document) -> bool {
    let i = doc.active;
    if i == 0 {
        return false;
    }
    // The lower one keeps its own opacity and mode, so only its pixels go in.
    let mut under = (*doc.layers[i - 1]).clone();
    let kept = (under.visible, under.opacity, under.mode);
    (under.visible, under.opacity, under.mode) = (true, 255, BlendMode::Normal);
    under.px = doc.flat_of(&[Arc::new(under.clone()), doc.layers[i].clone()]);
    (under.visible, under.opacity, under.mode) = kept;
    doc.layers[i - 1] = Arc::new(under);
    doc.layers.remove(i);
    doc.active = i - 1;
    true
}

/// The selected part of some pixels, cut to size: what goes on the clipboard.
pub fn cut_out(doc: &Document, px: &Raster) -> (u32, u32, Vec<Px>) {
    let whole = || (px.w, px.h, px.to_pixels());
    let Some(s) = &doc.selection else { return whole() };
    let (m, a) = (s.mask(), s.mask().area);
    if a.is_empty() {
        return whole();
    }
    let mut out = vec![[0; 4]; (a.w() * a.h()) as usize];
    for (y, row) in (a.y0..).zip(out.chunks_mut(a.w() as usize)) {
        px.read_row(a.x0, y, row);
        for (x, p) in (a.x0..).zip(row) {
            p[3] = (p[3] as u32 * m.get(x, y) as u32 / 255) as u8;
        }
    }
    (a.w() as u32, a.h() as u32, out)
}

/// The middle of a rectangle, for putting things there.
pub fn middle(r: Rect) -> crate::geom::Pt {
    pt((r.x0 + r.x1) as f64 / 2.0, (r.y0 + r.y1) as f64 / 2.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::selection::Selection;

    fn doc() -> Document {
        let px: Vec<Px> = (0..200 * 150).map(|i| [(i % 200) as u8, (i / 200) as u8, 7, 255]).collect();
        let mut d = Document::of(200, 150, vec![Layer::new("a", Raster::from_pixels(200, 150, &px)), Layer::new("b", Raster::new(200, 150))]);
        d.selection = Selection::rect(Rect::new(10, 20, 60, 40), d.bounds()).map(Arc::new);
        d
    }

    #[test]
    fn turning_round_and_back() {
        let d0 = doc();
        for (a, b) in [(Turn::Right, Turn::Left), (Turn::FlipAcross, Turn::FlipAcross), (Turn::FlipDown, Turn::FlipDown), (Turn::Half, Turn::Half)] {
            let mut d = d0.clone();
            turn(&mut d, a);
            if a == Turn::Right {
                assert_eq!((d.w, d.h, d.layers[0].px.get(149, 0)), (150, 200, [0, 0, 7, 255]));
                assert_eq!(d.selection.as_ref().unwrap().bounds(), Rect::new(110, 10, 130, 60));
            }
            turn(&mut d, b);
            assert_eq!(d.layers[0].px.to_pixels(), d0.layers[0].px.to_pixels(), "{a:?}");
            assert_eq!(d.selection.unwrap().bounds(), Rect::new(10, 20, 60, 40), "{a:?}");
        }
    }

    #[test]
    fn gamma_corrected_keeps_a_pattern_as_bright() {
        let px: Vec<Px> = (0..64).map(|i| if (i % 8 + i / 8) % 2 == 0 { [0, 0, 0, 255] } else { [255; 4] }).collect();
        let r = Raster::from_pixels(8, 8, &px);
        let (plain, lit) = (resized(&r, 4, 4, Sampling::Bilinear, false).get(1, 1), resized(&r, 4, 4, Sampling::Bilinear, true).get(1, 1));
        // Half the numbers is 128; half the light is what sRGB calls 188.
        assert!((plain[0] as i32 - 128).abs() <= 2 && (lit[0] as i32 - 188).abs() <= 2, "{plain:?} {lit:?}");
        assert_eq!(resized(&Raster::filled(9, 5, [10, 200, 30, 255]), 4, 3, Sampling::Lanczos, true).get(2, 1), [10, 200, 30, 255]);
    }

    #[test]
    fn resizing_keeps_flat_colour_flat() {
        let r = Raster::filled(333, 77, [10, 200, 30, 255]);
        for how in Sampling::ALL {
            for (w, h) in [(50, 20), (700, 300), (1, 1), (333, 500)] {
                let o = resized(&r, w, h, how, false);
                assert!(o.to_pixels().iter().all(|p| *p == [10, 200, 30, 255]), "{how:?} {w}x{h}");
            }
        }
        // A see-through pixel's colour must not bleed into its neighbours.
        let half: Vec<Px> = (0..64).map(|i| if i % 8 < 4 { [255, 0, 0, 255] } else { [0, 255, 0, 0] }).collect();
        let o = resized(&Raster::from_pixels(8, 8, &half), 32, 32, Sampling::Bicubic, false);
        assert!(o.to_pixels().iter().all(|p| p[3] == 0 || p[1] == 0));
    }

    #[test]
    fn canvas_crop_and_merge() {
        let mut d = doc();
        canvas_size(&mut d, 300, 250, (1, 2), [1, 2, 3, 255]);
        assert_eq!((d.layers[0].px.get(50, 100), d.layers[0].px.get(49, 100)), ([0, 0, 7, 255], [0; 4]));
        assert_eq!(d.selection.as_ref().unwrap().bounds(), Rect::new(60, 120, 110, 140));
        assert!(crop(&mut d));
        assert_eq!((d.w, d.h, d.layers[0].px.get(0, 0)), (50, 20, [10, 20, 7, 255]));
        d.active = 1;
        d.layer_mut().px = Raster::filled(50, 20, [255, 255, 255, 128]);
        d.layer_mut().opacity = 0;
        assert!(merge_down(&mut d));
        assert_eq!((d.layers.len(), d.layers[0].px.get(0, 0)), (1, [10, 20, 7, 255]));
    }
}
