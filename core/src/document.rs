//! A picture: a stack of layers, what is selected in it, and its print size.

use crate::blend::{over_row, px_of, Acc, BlendMode};
use crate::geom::{Affine, Rect};
use crate::model::Figure;
use crate::raster::{Raster, TILE};
use crate::selection::Selection;
use crate::Px;
use rayon::prelude::*;
use std::sync::Arc;

#[derive(Clone)]
pub struct Layer {
    pub name: String,
    pub visible: bool,
    pub opacity: u8,
    pub mode: BlendMode,
    /// Set on the layer a new picture starts with. `.pdn` files carry it.
    pub background: bool,
    pub px: Raster,
    /// The 3D model that was drawn on it. Ask `figure` whether it still is one.
    pub model: Option<Arc<Figure>>,
}

impl Layer {
    pub fn new(name: impl Into<String>, px: Raster) -> Layer {
        Layer { name: name.into(), visible: true, opacity: 255, mode: BlendMode::Normal, background: false, px, model: None }
    }

    pub fn of_model(name: impl Into<String>, f: Figure) -> Layer {
        let px = f.px().clone();
        Layer { model: Some(Arc::new(f)), ..Layer::new(name, px) }
    }

    /// Puts it through `m`, which makes `px` of its pixels, and a 3D model on it likewise. `exact` is
    /// whether the model would have been drawn just so.
    pub fn through(&mut self, m: &Affine, px: Raster, exact: bool) {
        self.model = self.figure().and_then(|f| f.through(m, &px, exact)).map(Arc::new);
        self.px = px;
    }

    /// The 3D model on it, as long as nothing else was drawn there since.
    pub fn figure(&self) -> Option<&Arc<Figure>> {
        self.model.as_ref().filter(|m| m.px().is(&self.px))
    }
}

/// Copying one is cheap: layers and their tiles are shared until changed (see `raster`).
#[derive(Clone)]
pub struct Document {
    pub w: u32,
    pub h: u32,
    /// Bottom first. Never empty.
    pub layers: Vec<Arc<Layer>>,
    pub active: usize,
    pub selection: Option<Arc<Selection>>,
    pub dpi: f64,
    /// What a `.pdn` file said about itself (camera data and such), handed back when saving.
    pub notes: Arc<Vec<(String, String)>>,
    /// Where its top left is, counted from where it was: a picture of nothing but 3D models grows round
    /// them (`ops::make_room`), and the window keeps what it shows where it was.
    pub at: (i32, i32),
}

impl Document {
    pub fn new(w: u32, h: u32, fill: Px) -> Document {
        let mut l = Layer::new("Background", Raster::filled(w, h, fill));
        l.background = true;
        Document::of(w, h, vec![l])
    }

    pub fn of(w: u32, h: u32, layers: Vec<Layer>) -> Document {
        assert!(!layers.is_empty());
        let layers = layers.into_iter().map(Arc::new).collect();
        Document { w, h, layers, active: 0, selection: None, dpi: 96.0, notes: Arc::default(), at: (0, 0) }
    }

    pub fn bounds(&self) -> Rect {
        Rect::sized(self.w, self.h)
    }

    /// Every layer is a 3D model: then the picture is only there to hold them.
    pub fn only_models(&self) -> bool {
        self.layers.iter().all(|l| l.figure().is_some())
    }

    /// Its colour profile, if it has one that can be used; none = sRGB. Kept among the notes, as a `.pdn` file does.
    pub fn profile(&self) -> Option<Vec<u8>> {
        let t = self.notes.iter().filter_map(|(k, v)| crate::files::exif::tag(k, v)).find(|t| t.id == crate::files::exif::ICC)?;
        crate::color::name(&t.data).is_some().then_some(t.data)
    }

    /// Says that its numbers stand for another profile's colours (or sRGB's), without changing one of them.
    pub fn set_profile(&mut self, icc: Option<&[u8]>) {
        use crate::files::exif;
        let icc = icc.filter(|i| !i.is_empty() && crate::color::Known::of(i) != Some(crate::color::Known::Srgb));
        let mut notes: Vec<_> = self.notes.iter().filter(|(k, v)| exif::tag(k, v).is_none_or(|t| t.id != exif::ICC)).cloned().collect();
        if let Some(icc) = icc {
            let key = (0..).map(|n| format!("$exif.tag{n}[0]")).find(|k| notes.iter().all(|(o, _)| o != k)).expect("a free number");
            notes.push((key, exif::note(0, &exif::Tag { id: exif::ICC, kind: 7, data: icc.to_vec() }).1));
        }
        self.notes = Arc::new(notes);
    }

    pub fn layer(&self) -> &Layer {
        &self.layers[self.active]
    }

    pub fn layer_mut(&mut self) -> &mut Layer {
        Arc::make_mut(&mut self.layers[self.active])
    }

    /// The picture as it looks, for the pixels of `area`, `stride` pixels from one row to the next.
    pub fn compose(&self, area: Rect, out: &mut [Px], stride: usize) {
        self.compose_of(&self.layers, area, out, stride);
    }

    /// The same for several areas at once.
    pub fn compose_many(&self, areas: &[Rect]) -> Vec<Vec<Px>> {
        areas
            .par_iter()
            .map(|r| {
                let mut px = vec![[0; 4]; (r.w() * r.h()) as usize];
                self.compose(*r, &mut px, r.w() as usize);
                px
            })
            .collect()
    }

    /// Areas of the picture at one `k`th of their size, every pixel the average of `k` by `k`: what
    /// a view from far off needs. An area begins at whole multiples of `k`; at its other edges what
    /// is there counts.
    pub fn compose_small(&self, areas: &[Rect], k: usize) -> Vec<Vec<Px>> {
        if k == 1 {
            return self.compose_many(areas);
        }
        areas
            .par_iter()
            .map(|area| {
                let (w, h) = (area.w() as usize, area.h() as usize);
                let wide = w.div_ceil(k);
                let mut out = vec![[0; 4]; wide * h.div_ceil(k)];
                // So many rows of it at once that whole rows of tiles are read.
                let rows = (TILE / k).max(1);
                out.par_chunks_mut(wide * rows).enumerate().for_each_init(
                    || (vec![[0; 4]; w * rows * k], vec![[0; 4]; wide]),
                    |(buf, sums), (i, to)| {
                        let y = area.y0 + (i * rows * k) as i32;
                        let strip = Rect::new(area.x0, y, area.x1, (y + (rows * k) as i32).min(area.y1));
                        self.compose(strip, buf, w);
                        for (to, from) in to.chunks_mut(wide).zip(buf[..w * strip.h() as usize].chunks(w * k)) {
                            shrink(from, w, k, sums, to);
                        }
                    },
                );
                out
            })
            .collect()
    }

    fn compose_of(&self, layers: &[Arc<Layer>], area: Rect, out: &mut [Px], stride: usize) {
        let area = area.and(self.bounds());
        let Some(first) = layers.first() else { return };
        let mut acc = [[0.0f32; 4]; TILE];
        for i in first.px.tiles_in(area) {
            let tile = first.px.tile_rect(i);
            let r = tile.and(area);
            let n = r.w() as usize;
            let stack: Vec<_> = layers
                .iter()
                .filter(|l| l.visible && l.opacity > 0)
                .filter_map(|l| l.px.tile(i).map(|t| (t, l.mode, l.opacity as f32 / 255.0)))
                .collect();
            for y in r.y0..r.y1 {
                let to = &mut out[(y - area.y0) as usize * stride + (r.x0 - area.x0) as usize..][..n];
                let from = (y - tile.y0) as usize * TILE + (r.x0 - tile.x0) as usize;
                if let [(t, BlendMode::Normal, 1.0)] = stack[..] {
                    to.copy_from_slice(&t[from..][..n]);
                    continue;
                }
                let acc: &mut [Acc] = &mut acc[..n];
                acc.fill([0.0; 4]);
                for (t, mode, k) in &stack {
                    over_row(*mode, acc, &t[from..][..n], *k);
                }
                for (o, a) in to.iter_mut().zip(acc.iter()) {
                    *o = px_of(*a);
                }
            }
        }
    }

    /// The whole picture in one layer's worth of pixels.
    pub fn flat(&self) -> Raster {
        self.flat_of(&self.layers)
    }

    pub fn flat_of(&self, layers: &[Arc<Layer>]) -> Raster {
        let mut out = vec![[0; 4]; self.w as usize * self.h as usize];
        let (w, h) = (self.w as i32, self.h as i32);
        out.par_chunks_mut(self.w as usize * TILE).enumerate().for_each(|(i, rows)| {
            let y = (i * TILE) as i32;
            self.compose_of(layers, Rect::new(0, y, w, (y + TILE as i32).min(h)), rows, w as usize);
        });
        Raster::from_pixels(self.w, self.h, &out)
    }

    /// A small version of one layer or of all of it, for thumbnails: at most `size` pixels either way.
    pub fn thumb(&self, layer: Option<usize>, size: u32) -> (u32, u32, Vec<Px>) {
        let k = (size as f64 / self.w.max(self.h) as f64).min(1.0);
        let (w, h) = (((self.w as f64 * k).round() as u32).max(1), ((self.h as f64 * k).round() as u32).max(1));
        let one = layer.map(|i| {
            let mut l = (*self.layers[i]).clone();
            (l.visible, l.opacity, l.mode) = (true, 255, BlendMode::Normal);
            vec![Arc::new(l)]
        });
        let layers = one.as_ref().unwrap_or(&self.layers);
        let mut out = vec![[0; 4]; (w * h) as usize];
        // Up to 4x4 samples in each small pixel: plenty at this size and the same cost for any picture.
        let n = ((1.0 / k).ceil() as i32).clamp(1, 4);
        out.par_chunks_mut(w as usize).enumerate().for_each(|(ty, row)| {
            let mut one = [[0u8; 4]];
            for (tx, o) in row.iter_mut().enumerate() {
                let mut sum = [0.0f32; 4];
                for s in 0..n * n {
                    let at = |t: usize, s: i32| ((t as f64 + (s as f64 + 0.5) / n as f64) / k) as i32;
                    let (x, y) = (at(tx, s % n).min(self.w as i32 - 1), at(ty, s / n).min(self.h as i32 - 1));
                    self.compose_of(layers, Rect::new(x, y, x + 1, y + 1), &mut one, 1);
                    let a = crate::blend::acc_of(one[0]);
                    for c in 0..4 {
                        sum[c] += a[c] / (n * n) as f32;
                    }
                }
                *o = px_of(sum);
            }
        });
        // As it looks: in sRGB.
        if let Some(c) = crate::color::Convert::new(self.profile().as_deref(), None) {
            c.run(&mut out);
        }
        (w, h, out)
    }

    /// A layer name that isn't taken: "Layer 2", "Layer 3", …
    pub fn fresh_name(&self) -> String {
        (self.layers.len() + 1..)
            .map(|n| format!("Layer {n}"))
            .find(|n| self.layers.iter().all(|l| l.name != *n))
            .expect("there is always a next number")
    }
}

/// One row of pixels out of up to `k` rows of `w`, each the average of `k` by `k`. Pixels weigh in
/// with how opaque they are.
fn shrink(from: &[Px], w: usize, k: usize, sums: &mut [[u32; 4]], to: &mut [Px]) {
    sums.fill([0; 4]);
    for row in from.chunks(w) {
        for (s, few) in sums.iter_mut().zip(row.chunks(k)) {
            for p in few {
                let a = p[3] as u32;
                *s = [s[0] + p[0] as u32 * a, s[1] + p[1] as u32 * a, s[2] + p[2] as u32 * a, s[3] + a];
            }
        }
    }
    let high = from.len() / w;
    for (x, (o, s)) in to.iter_mut().zip(sums.iter()).enumerate() {
        let (a, n) = (s[3], (high * k.min(w - x * k)) as u32);
        let part = |v: u32, of: u32| ((v + of / 2) / of) as u8;
        *o = if a == 0 { [0; 4] } else { [part(s[0], a), part(s[1], a), part(s[2], a), part(a, n)] };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_far_off_pixels_are_averages() {
        let (w, h) = (301u32, 203u32);
        let px: Vec<Px> = (0..w * h).map(|i| [(i * 7) as u8, (i / w * 3) as u8, (i % w) as u8, if i % 5 == 0 { 0 } else { (i * 13) as u8 }]).collect();
        let doc = Document::of(w, h, vec![Layer::new("", Raster::from_pixels(w, h, &px))]);
        for k in [1, 2, 4, 8, 64] {
            let area = Rect::new(128, 64, w as i32, h as i32);
            let small = &doc.compose_small(&[area], k)[0];
            let wide = (area.w() as usize).div_ceil(k);
            assert_eq!(small.len(), wide * (area.h() as usize).div_ceil(k));
            for (i, got) in small.iter().enumerate() {
                let (x, y) = (128 + i % wide * k, 64 + i / wide * k);
                let few: Vec<[f64; 4]> =
                    (y..(y + k).min(h as usize)).flat_map(|y| (x..(x + k).min(w as usize)).map(move |x| (x, y))).map(|(x, y)| px[y * w as usize + x].map(f64::from)).collect();
                let a: f64 = few.iter().map(|p| p[3]).sum();
                let want = [0, 1, 2].map(|c| if a == 0.0 { 0.0 } else { few.iter().map(|p| p[c] * p[3]).sum::<f64>() / a });
                if k > 1 || a > 0.0 {
                    assert!((0..3).all(|c| (want[c] - got[c] as f64).abs() <= 0.51) && (a / few.len() as f64 - got[3] as f64).abs() <= 0.51, "{k}, {x}, {y}: {got:?}, not {want:?}");
                }
            }
        }
    }
}
