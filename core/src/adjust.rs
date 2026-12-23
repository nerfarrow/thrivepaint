//! The Adjustments menu: every pixel made another color by a rule, over the layer or over what is
//! selected of it. The rules were measured in the before and after pictures of Paint.NET's manual;
//! where those don't say, it says so here.
//!
//! Numbers are as people see them in the windows: -100 to 100 and so on. Colors are taken as they
//! are stored (sRGB), from 0 to 255, as Paint.NET does in all of these.

use crate::{Px, blur, coverage::Mask, document::Document, geom::Rect, raster::{Raster, TILE}, selection::Selection};
use rayon::prelude::*;
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, PartialEq)]
pub enum Adjust {
    AutoLevel,
    BlackAndWhite,
    BrightnessContrast { brightness: f32, contrast: f32 },
    Curves(Curves),
    Exposure(f32),
    HighlightsShadows { highlights: f32, shadows: f32, clarity: f32, radius: f32 },
    HueSaturation { hue: f32, saturation: f32, lightness: f32 },
    InvertAlpha,
    InvertColors,
    Levels([Level; 3]),
    /// How many values red, green, blue and alpha keep. 0: that one stays as it is.
    Posterize([u16; 4]),
    Sepia(f32),
    TemperatureTint { temperature: f32, tint: f32 },
}

/// One channel of Levels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Level {
    /// What becomes the darkest and the brightest.
    pub from: (u8, u8),
    pub gamma: f32,
    /// How dark and how bright those then are.
    pub to: (u8, u8),
}

impl Default for Level {
    fn default() -> Level {
        Level { from: (0, 255), gamma: 1.0, to: (0, 255) }
    }
}

impl Level {
    pub fn at(&self, v: f32) -> f32 {
        let (lo, hi) = (self.from.0 as f32, self.from.1 as f32);
        let (a, b) = (self.to.0 as f32, self.to.1 as f32);
        a + (b - a) * ((v - lo) / (hi - lo).max(1.0)).clamp(0.0, 1.0).powf(self.gamma)
    }
}

/// The points of one curve: in, out. From left to right, no two above each other.
pub type Points = Vec<(u8, u8)>;

#[derive(Clone, Debug, PartialEq)]
pub enum Curves {
    Luminosity(Points),
    Rgb([Points; 3]),
}

pub const STRAIGHT: [(u8, u8); 2] = [(0, 0), (255, 255)];

/// The curve through some points, at each of `FINE` steps from 0 to 255. It runs on level before
/// the first one and after the last one.
pub fn curve(p: &[(u8, u8)]) -> Vec<f32> {
    let p: Vec<(f64, f64)> = p.iter().map(|p| (p.0 as f64, p.1 as f64)).collect();
    let n = p.len();
    if n == 0 {
        return (0..=FINE).map(|i| i as f32 * 255.0 / FINE as f32).collect();
    }
    // A natural cubic spline: how much it bends at each point, nothing at either end.
    let (mut bend, mut c) = (vec![0.0; n], vec![0.0; n]);
    for i in 1..n.max(2) - 1 {
        let (a, b) = (p[i].0 - p[i - 1].0, p[i + 1].0 - p[i].0);
        let d = 6.0 * ((p[i + 1].1 - p[i].1) / b - (p[i].1 - p[i - 1].1) / a);
        let k = 2.0 * (a + b) - a * c[i - 1];
        c[i] = b / k;
        bend[i] = (d - a * bend[i - 1]) / k;
    }
    for i in (1..n.max(2) - 1).rev() {
        bend[i] -= c[i] * bend[i + 1];
    }
    let mut k = 0;
    (0..=FINE)
        .map(|i| {
            let x = i as f64 * 255.0 / FINE as f64;
            if x <= p[0].0 {
                return p[0].1 as f32;
            }
            if x >= p[n - 1].0 {
                return p[n - 1].1 as f32;
            }
            while x > p[k + 1].0 {
                k += 1;
            }
            let h = p[k + 1].0 - p[k].0;
            let (a, b) = ((p[k + 1].0 - x) / h, (x - p[k].0) / h);
            let y = a * p[k].1 + b * p[k + 1].1 + ((a * a * a - a) * bend[k] + (b * b * b - b) * bend[k + 1]) * h * h / 6.0;
            y.clamp(0.0, 255.0) as f32
        })
        .collect()
}

/// Tables that go by how bright a pixel is have four steps for every value.
pub const FINE: usize = 4 * 255;

/// How bright a color looks.
pub fn grey(p: Px) -> f32 {
    0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32
}

fn fine(l: f32) -> usize {
    (l * (FINE as f32 / 255.0) + 0.5) as usize
}

fn byte(v: f32) -> u8 {
    // As a number turned into a smaller one stops at its ends.
    (v + 0.5) as u8
}

fn table(f: impl Fn(f32) -> f32) -> [u8; 256] {
    std::array::from_fn(|i| byte(f(i as f32)))
}

impl Adjust {
    /// As it is called in the history.
    pub fn name(&self) -> &'static str {
        match self {
            Adjust::AutoLevel => "Auto-Level",
            Adjust::BlackAndWhite => "Black and White",
            Adjust::BrightnessContrast { .. } => "Brightness / Contrast",
            Adjust::Curves(_) => "Curves",
            Adjust::Exposure(_) => "Exposure",
            Adjust::HighlightsShadows { .. } => "Highlights / Shadows",
            Adjust::HueSaturation { .. } => "Hue / Saturation",
            Adjust::InvertAlpha => "Invert Alpha",
            Adjust::InvertColors => "Invert Colors",
            Adjust::Levels(_) => "Levels",
            Adjust::Posterize(_) => "Posterize",
            Adjust::Sepia(_) => "Sepia",
            Adjust::TemperatureTint { .. } => "Temperature / Tint",
        }
    }

    /// What becomes of a color goes by what is round about it.
    pub fn looks_round(&self) -> bool {
        matches!(self, Adjust::HighlightsShadows { .. })
    }

    /// It changes no color at all, set like this.
    pub fn nothing(&self) -> bool {
        match self {
            Adjust::BrightnessContrast { brightness, contrast } => (*brightness, *contrast) == (0.0, 0.0),
            Adjust::Curves(Curves::Luminosity(p)) => p[..] == STRAIGHT,
            Adjust::Curves(Curves::Rgb(p)) => p.iter().all(|p| p[..] == STRAIGHT),
            Adjust::Exposure(v) => *v == 0.0,
            Adjust::HighlightsShadows { highlights, shadows, clarity, .. } => (*highlights, *shadows, *clarity) == (0.0, 0.0, 0.0),
            Adjust::HueSaturation { hue, saturation, lightness } => (*hue, *saturation, *lightness) == (0.0, 100.0, 0.0),
            Adjust::Levels(l) => *l == [Level::default(); 3],
            Adjust::Posterize(n) => *n == [0; 4],
            Adjust::TemperatureTint { temperature, tint } => (*temperature, *tint) == (0.0, 0.0),
            Adjust::AutoLevel | Adjust::BlackAndWhite | Adjust::InvertAlpha | Adjust::InvertColors | Adjust::Sepia(_) => false,
        }
    }
}

/// How many pixels have each value, for red, green and blue.
#[derive(Clone, Debug, PartialEq)]
pub struct Histogram(pub [[u32; 256]; 3]);

impl Histogram {
    fn none() -> Histogram {
        Histogram([[0; 256]; 3])
    }

    /// The same pixels after Levels.
    pub fn after(&self, l: &[Level; 3]) -> Histogram {
        let mut h = Histogram::none();
        for k in 0..3 {
            let t = table(|v| l[k].at(v));
            for (v, n) in self.0[k].iter().enumerate() {
                h.0[k][t[v] as usize] += n;
            }
        }
        h
    }

    /// The average color.
    pub fn mean(&self) -> [f32; 3] {
        self.0.map(|h| {
            let n: f64 = h.iter().map(|n| *n as f64).sum();
            if n == 0.0 { 127.5 } else { (h.iter().enumerate().map(|(v, n)| v as f64 * *n as f64).sum::<f64>() / n) as f32 }
        })
    }

    /// What Auto sets: each channel from its darkest to its brightest but for one pixel in two
    /// hundred at either end, and its average in the middle.
    pub fn auto(&self) -> [Level; 3] {
        let mean = self.mean();
        std::array::from_fn(|k| {
            let h = &self.0[k];
            let all: u64 = h.iter().map(|n| *n as u64).sum();
            let at = |share: f64| {
                let mut seen = 0;
                h.iter().position(|n| {
                    seen += *n as u64;
                    seen as f64 >= share * all as f64 && seen > 0
                })
            };
            let (Some(lo), Some(hi)) = (at(0.005), at(0.995)) else { return Level::default() };
            if hi <= lo {
                return Level::default();
            }
            let m = (mean[k] - lo as f32) / (hi - lo) as f32;
            let gamma = if m > 0.0 && m < 1.0 { (0.5f32.ln() / m.ln()).clamp(0.1, 10.0) } else { 1.0 };
            Level { from: (lo as u8, hi as u8), gamma, to: (0, 255) }
        })
    }
}

/// How bright it is round about each pixel of a part of the picture.
struct Soft {
    area: Rect,
    radius: f32,
    v: Vec<f32>,
}

/// What is adjusted: a layer as it was, and how much of it. Trying out settings always starts here.
pub struct Subject {
    pub(crate) px: Raster,
    selection: Option<Arc<Selection>>,
    pub(crate) area: Rect,
    /// Kept while only the other sliders move.
    soft: Mutex<Option<Arc<Soft>>>,
}

impl Subject {
    pub fn of(doc: &Document) -> Subject {
        let selection = doc.selection.clone();
        let area = selection.as_ref().map_or(doc.bounds(), |s| s.mask().area);
        Subject { px: doc.layer().px.clone(), selection, area, soft: Mutex::default() }
    }

    /// All of some pixels.
    pub fn all(px: Raster) -> Subject {
        Subject { area: px.bounds(), px, selection: None, soft: Mutex::default() }
    }

    /// The same part of a layer that has these pixels.
    pub fn but(self, px: Raster) -> Subject {
        Subject { px, ..self }
    }

    pub fn before(&self) -> &Raster {
        &self.px
    }

    pub(crate) fn mask(&self) -> Option<&Mask> {
        self.selection.as_deref().map(|s| s.mask())
    }

    /// The colors there are, not counting what can't be seen.
    pub fn histogram(&self) -> Histogram {
        let mask = self.mask();
        self.px
            .tiles_in(self.area)
            .into_par_iter()
            .filter_map(|i| self.px.tile(i).map(|t| (self.px.tile_rect(i), t)))
            .fold(Histogram::none, |mut h, (all, t)| {
                let r = all.and(self.area);
                let mut cov = [255u8; TILE];
                for y in r.y0..r.y1 {
                    let row = &t[(y - all.y0) as usize * TILE + (r.x0 - all.x0) as usize..][..r.w() as usize];
                    if let Some(m) = mask {
                        m.read_row(r.x0, y, &mut cov[..row.len()]);
                    }
                    for (p, k) in row.iter().zip(&cov) {
                        if p[3] > 0 && *k > 127 {
                            (0..3).for_each(|c| h.0[c][p[c] as usize] += 1);
                        }
                    }
                }
                h
            })
            .reduce(Histogram::none, |mut a, b| {
                a.0.as_flattened_mut().iter_mut().zip(b.0.as_flattened()).for_each(|(a, b)| *a += b);
                a
            })
    }

    /// The layer with the adjustment.
    pub fn with(&self, a: &Adjust) -> Raster {
        if a.nothing() {
            return self.px.clone();
        }
        match a {
            Adjust::AutoLevel => self.with(&Adjust::Levels(self.histogram().auto())),
            Adjust::BlackAndWhite => self.each(|p| {
                let l = byte(grey(p));
                [l, l, l, p[3]]
            }),
            Adjust::BrightnessContrast { brightness, contrast } => {
                // Below 0 the manual shows nothing: evenly down to one grey at -100.
                let k = if *contrast > 0.0 { 100.0 / (100.0 - contrast).max(0.1) } else { (100.0 + contrast) / 100.0 };
                let b = *brightness;
                self.shift(move |l| b + (l + b - 127.5) * (k - 1.0))
            }
            Adjust::Curves(Curves::Luminosity(p)) => {
                let t = curve(p);
                self.shift(move |l| t[fine(l)] - l)
            }
            Adjust::Curves(Curves::Rgb(p)) => {
                let t = std::array::from_fn(|k| {
                    let c = curve(&p[k]);
                    table(|v| c[fine(v)])
                });
                self.by_table(t)
            }
            Adjust::Exposure(v) => {
                let k = (v / 100.0).exp2();
                self.by_table([table(|v| v * k); 3])
            }
            Adjust::HighlightsShadows { highlights, shadows, clarity, radius } => self.light(*highlights / 100.0, *shadows / 100.0, *clarity / 100.0, *radius),
            Adjust::HueSaturation { hue, saturation, lightness } => {
                let (turn, s, v) = (hue / 60.0, *saturation, *lightness / 100.0);
                let s = if s <= 100.0 { s / 100.0 } else { 1.0 + 3.0 * (s - 100.0) / 100.0 };
                self.each(move |p| {
                    let mut c = if turn == 0.0 { [p[0] as f32, p[1] as f32, p[2] as f32] } else { turned(p, turn) };
                    let l = 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2];
                    for c in &mut c {
                        *c = l + (*c - l) * s;
                        // Brighter is towards white: the manual only shows darker.
                        *c = if v < 0.0 { *c * (1.0 + v) } else { *c + (255.0 - *c) * v };
                    }
                    [byte(c[0]), byte(c[1]), byte(c[2]), p[3]]
                })
            }
            // The only one that puts something where nothing was.
            Adjust::InvertAlpha => self.run(true, |p| [p[0], p[1], p[2], 255 - p[3]]),
            Adjust::InvertColors => self.each(|p| [255 - p[0], 255 - p[1], 255 - p[2], p[3]]),
            Adjust::Levels(l) => self.by_table(std::array::from_fn(|k| table(|v| l[k].at(v)))),
            Adjust::Posterize(n) => {
                let t = n.map(|n| if n < 2 { table(|v| v) } else { table(|v| ((v as u32 * n as u32) >> 8) as f32 * 255.0 / (n - 1) as f32) });
                self.each(move |p| std::array::from_fn(|k| t[k][p[k] as usize]))
            }
            Adjust::Sepia(v) => {
                // The manual shows 50 alone; stronger and weaker are in proportion to it.
                let by = 0.4 * v / 100.0;
                let t: Vec<[u8; 3]> = (0..=FINE).map(|i| [1.0 - by, 1.0, 1.0 + by].map(|e| byte(255.0 * (i as f32 / FINE as f32).powf(e)))).collect();
                self.each(move |p| {
                    let [r, g, b] = t[fine(grey(p))];
                    [r, g, b, p[3]]
                })
            }
            Adjust::TemperatureTint { temperature, tint } => {
                // One picture in the manual has both at once, so how strong the tint alone is, is my reading of it.
                let (t, u) = (temperature / 100.0, 1.0 - 0.3 * tint / 100.0);
                let k = [(1.0 + 0.303 * t) * u, 1.0, (1.0 - 0.554 * t) * u];
                self.by_table(k.map(|k| table(|v| v * k)))
            }
        }
    }

    fn run(&self, also_empty: bool, f: impl Fn(Px) -> Px + Sync) -> Raster {
        let mut to = self.px.clone();
        let mask = self.mask();
        let work = |x: i32, y: i32, row: &mut [Px]| match mask {
            None => row.iter_mut().for_each(|p| *p = f(*p)),
            Some(m) => {
                let mut cov = [0u8; TILE];
                let n = row.len();
                m.read_row(x, y, &mut cov[..n]);
                for (p, k) in row.iter_mut().zip(cov) {
                    match k {
                        0 => {}
                        255 => *p = f(*p),
                        _ => *p = between(*p, f(*p), k),
                    }
                }
            }
        };
        if also_empty { to.edit(self.area, work) } else { to.edit_held(self.area, work) }
        to
    }

    fn each(&self, f: impl Fn(Px) -> Px + Sync) -> Raster {
        self.run(false, f)
    }

    fn by_table(&self, t: [[u8; 256]; 3]) -> Raster {
        self.each(move |p| [t[0][p[0] as usize], t[1][p[1] as usize], t[2][p[2] as usize], p[3]])
    }

    /// All three channels by the same amount, which goes by how bright the pixel is.
    fn shift(&self, f: impl Fn(f32) -> f32) -> Raster {
        let t: Vec<f32> = (0..=FINE).map(|i| f(i as f32 * 255.0 / FINE as f32)).collect();
        self.each(move |p| {
            let d = t[fine(grey(p))];
            [byte(p[0] as f32 + d), byte(p[1] as f32 + d), byte(p[2] as f32 + d), p[3]]
        })
    }

    /// Highlights / Shadows: dark and bright parts by themselves, told apart by how bright it is
    /// round about; clarity is how much each pixel stands out from that.
    fn light(&self, highlights: f32, shadows: f32, clarity: f32, radius: f32) -> Raster {
        let mut to = self.px.clone();
        if self.area.is_empty() {
            return to;
        }
        let soft = self.round_about(radius);
        // A curve that fits the manual's one picture.
        let lift: Vec<f32> = (0..=FINE)
            .map(|i| {
                let m = i as f32 / FINE as f32;
                let dark = (1.0 - m.powi(3)) * (1.0 - (-m / 0.025).exp());
                let bright = (1.0 - (1.0 - m).powi(3)) * (1.0 - (-(1.0 - m) / 0.03).exp());
                255.0 * 0.105 * (shadows * dark + highlights * bright)
            })
            .collect();
        let mask = self.mask();
        let (a, wide) = (soft.area, soft.area.w() as usize);
        to.edit_held(self.area, |x, y, row| {
            let near = &soft.v[(y - a.y0) as usize * wide + (x - a.x0) as usize..][..row.len()];
            let mut cov = [255u8; TILE];
            if let Some(m) = mask {
                m.read_row(x, y, &mut cov[..row.len()]);
            }
            for ((p, m), k) in row.iter_mut().zip(near).zip(cov) {
                let l = grey(*p);
                let by = if l > 0.0 { ((l + lift[fine(*m)] + 0.67 * clarity * (l - m)) / l).max(0.0) } else { 1.0 };
                let q = [byte(p[0] as f32 * by), byte(p[1] as f32 * by), byte(p[2] as f32 * by), p[3]];
                *p = if k == 255 { q } else { between(*p, q, k) };
            }
        });
        to
    }

    fn round_about(&self, radius: f32) -> Arc<Soft> {
        let mut kept = self.soft.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(s) = kept.as_ref().filter(|s| s.radius == radius) {
            return s.clone();
        }
        let far = blur::margin(radius);
        let a = self.area;
        // What is beside the selection counts too.
        let area = Rect::new(a.x0 - far, a.y0 - far, a.x1 + far, a.y1 + far).and(self.px.bounds());
        let (w, h) = (area.w() as usize, area.h() as usize);
        let (mut v, mut seen) = (vec![0.0f32; w * h], vec![0.0f32; w * h]);
        let solid = v
            .par_chunks_mut(w)
            .zip(seen.par_chunks_mut(w))
            .enumerate()
            .map_init(
                || vec![[0u8; 4]; w],
                |row, (i, (v, seen))| {
                    self.px.read_row(area.x0, area.y0 + i as i32, row);
                    for ((p, v), s) in row.iter().zip(v).zip(seen) {
                        *s = p[3] as f32 / 255.0;
                        *v = grey(*p) * *s;
                    }
                    row.iter().all(|p| p[3] == 255)
                },
            )
            .reduce(|| true, |a, b| a && b);
        let soft = |v: Vec<f32>| {
            let mut r = blur::Rows::new(v, w, true);
            r.soften(radius);
            r.v
        };
        v = soft(v);
        if !solid {
            // See-through pixels have no say.
            seen = soft(seen);
            v.par_iter_mut().zip(&seen).for_each(|(v, s)| *v = if *s > 1e-4 { *v / s } else { 0.0 });
        }
        v.par_iter_mut().for_each(|v| *v = v.clamp(0.0, 255.0));
        let s = Arc::new(Soft { area, radius, v });
        *kept = Some(s.clone());
        s
    }
}

/// Where the edge of a selection is soft: partly the one, partly the other.
pub(crate) fn between(a: Px, b: Px, k: u8) -> Px {
    let k = k as u32;
    let (mut wa, mut wb) = ((255 - k) * a[3] as u32, k * b[3] as u32);
    let all = wa + wb;
    if all == 0 {
        (wa, wb) = (255 - k, k);
    }
    let sum = wa + wb;
    let one = |i: usize| ((a[i] as u32 * wa + b[i] as u32 * wb + sum / 2) / sum) as u8;
    [one(0), one(1), one(2), ((all + 127) / 255) as u8]
}

/// Another hue, `turn` sixths of the way round, as strong and as bright as it was.
fn turned(p: Px, turn: f32) -> [f32; 3] {
    let [r, g, b] = [p[0] as f32, p[1] as f32, p[2] as f32];
    let (hi, lo) = (r.max(g).max(b), r.min(g).min(b));
    let d = hi - lo;
    if d == 0.0 {
        return [r, g, b];
    }
    let h = if hi == r {
        (g - b) / d
    } else if hi == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    let one = |n: f32| {
        let k = (n + h + turn).rem_euclid(6.0);
        hi - d * k.min(4.0 - k).clamp(0.0, 1.0)
    };
    [one(5.0), one(3.0), one(1.0)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::pt;

    fn doc(px: &[Px]) -> Document {
        let mut d = Document::new(px.len() as u32, 1, [0; 4]);
        d.layer_mut().px = Raster::from_pixels(px.len() as u32, 1, px);
        d
    }
    fn one(a: Adjust, p: Px) -> Px {
        Subject::of(&doc(&[p, [9, 9, 9, 255]])).with(&a).get(0, 0)
    }
    fn near(a: Px, b: [i32; 3], by: i32) {
        assert!((0..3).all(|k| (a[k] as i32 - b[k]).abs() <= by), "{a:?} isn't {b:?}");
    }

    /// Numbers read off the manual's pictures.
    #[test]
    fn as_measured() {
        let p = [60, 90, 120, 200];
        let l = 0.299 * 60.0 + 0.587 * 90.0 + 0.114 * 120.0;
        assert_eq!(one(Adjust::BlackAndWhite, p), [84, 84, 84, 200]);
        near(one(Adjust::BrightnessContrast { brightness: 50.0, contrast: 0.0 }, p), [110, 140, 170], 0);
        near(one(Adjust::BrightnessContrast { brightness: 0.0, contrast: 50.0 }, p), [60, 90, 120].map(|c| (c as f32 + l - 127.5).round() as i32), 1);
        near(one(Adjust::BrightnessContrast { brightness: 0.0, contrast: -100.0 }, [80, 80, 80, 255]), [128, 128, 128], 1);
        near(one(Adjust::Exposure(24.0), p), [71, 106, 142], 1);
        near(one(Adjust::HueSaturation { hue: 0.0, saturation: 136.0, lightness: 0.0 }, p), [60, 90, 120].map(|c| (l + (c as f32 - l) * 2.08).round() as i32), 1);
        near(one(Adjust::HueSaturation { hue: 0.0, saturation: 0.0, lightness: 0.0 }, p), [84, 84, 84], 0);
        near(one(Adjust::HueSaturation { hue: 0.0, saturation: 100.0, lightness: -18.0 }, p), [49, 74, 98], 1);
        near(one(Adjust::HueSaturation { hue: 120.0, saturation: 100.0, lightness: 0.0 }, [200, 10, 10, 255]), [10, 200, 10], 0);
        near(one(Adjust::HueSaturation { hue: -180.0, saturation: 100.0, lightness: 0.0 }, p), [120, 90, 60], 0);
        near(one(Adjust::Sepia(50.0), [128, 128, 128, 255]), [147, 128, 111], 1);
        near(one(Adjust::TemperatureTint { temperature: 24.0, tint: -10.0 }, [100, 100, 100, 255]), [111, 100, 90], 1);
        near(one(Adjust::Posterize([16; 4]), [0, 15, 16, 255]), [0, 0, 17], 0);
        assert_eq!(one(Adjust::Posterize([2, 2, 0, 0]), [127, 128, 77, 99]), [0, 255, 77, 99]);
        assert_eq!(one(Adjust::InvertColors, p), [195, 165, 135, 200]);
    }

    #[test]
    fn twice_inverted_is_as_it_was() {
        let px = [[1, 2, 3, 0], [4, 5, 6, 255], [7, 8, 9, 100]];
        for a in [Adjust::InvertAlpha, Adjust::InvertColors] {
            let mut d = doc(&px);
            d.layer_mut().px = Subject::of(&d).with(&a);
            assert_ne!(d.layer().px.to_pixels(), px);
            assert_eq!(Subject::of(&d).with(&a).to_pixels(), px);
        }
        // Also when the whole layer went out of sight in between.
        let mut d = Document::new(300, 10, [10, 20, 30, 255]);
        d.layer_mut().px = Subject::of(&d).with(&Adjust::InvertAlpha);
        assert_eq!(d.layer().px.get(299, 9), [10, 20, 30, 0]);
        assert_eq!(Subject::of(&d).with(&Adjust::InvertAlpha).get(299, 9), [10, 20, 30, 255]);
        // Nothing at all becomes solid.
        let d = Document::new(300, 10, [0; 4]);
        assert_eq!(Subject::of(&d).with(&Adjust::InvertAlpha).get(299, 9), [0, 0, 0, 255]);
        assert_eq!(Subject::of(&d).with(&Adjust::InvertColors).tile_ptrs().count(), 0);
    }

    #[test]
    fn set_to_nothing() {
        let d = doc(&[[3, 200, 100, 255], [90, 0, 255, 10]]);
        let s = Subject::of(&d);
        for a in [
            Adjust::BrightnessContrast { brightness: 0.0, contrast: 0.0 },
            Adjust::Curves(Curves::Luminosity(STRAIGHT.to_vec())),
            Adjust::Curves(Curves::Rgb([STRAIGHT.to_vec(), STRAIGHT.to_vec(), STRAIGHT.to_vec()])),
            Adjust::Exposure(0.0),
            Adjust::HighlightsShadows { highlights: 0.0, shadows: 0.0, clarity: 0.0, radius: 5.0 },
            Adjust::HueSaturation { hue: 0.0, saturation: 100.0, lightness: 0.0 },
            Adjust::Levels([Level::default(); 3]),
            Adjust::Posterize([0; 4]),
            Adjust::TemperatureTint { temperature: 0.0, tint: 0.0 },
        ] {
            assert!(a.nothing(), "{a:?}");
            assert!(s.with(&a).changed_from(s.before()).is_empty(), "{a:?}");
        }
    }

    #[test]
    fn only_the_selection() {
        let mut d = Document::new(400, 300, [100, 100, 100, 255]);
        d.selection = Selection::new(vec![vec![pt(100.0, 100.0), pt(300.5, 100.0), pt(300.5, 200.0), pt(100.0, 200.0)]], d.bounds(), true).map(Arc::new);
        let to = Subject::of(&d).with(&Adjust::InvertColors);
        assert_eq!([(99, 150), (100, 100), (299, 199), (300, 150), (301, 150), (150, 200)].map(|(x, y)| to.get(x, y)[0]), [100, 155, 155, 128, 100, 100]);
        // Half a pixel selected is half as see-through, and no color creeps in.
        let to = Subject::of(&d).with(&Adjust::InvertAlpha);
        assert_eq!((to.get(200, 150)[3], to.get(300, 150)), (0, [100, 100, 100, 127]));
        let hist = Subject::of(&d).histogram();
        assert_eq!((hist.0[0][100], hist.0[2].iter().sum::<u32>()), (20100, 20100));
    }

    #[test]
    fn levels_and_auto() {
        let l = Level { from: (3, 238), gamma: 1.42, to: (0, 255) };
        assert_eq!((l.at(3.0), l.at(0.0), l.at(238.0), l.at(255.0)), (0.0, 0.0, 255.0, 255.0));
        assert!((l.at(120.5) - 255.0 * 0.5f32.powf(1.42)).abs() < 0.01);
        // Everything between 50 and 150: spread over the whole range, the average in the middle.
        let px: Vec<Px> = (0..4000).map(|i| [50 + (i % 101) as u8, 50 + (i % 41) as u8, 77, 255]).collect();
        let d = doc(&px);
        let s = Subject::of(&d);
        let auto = s.histogram().auto();
        assert_eq!((auto[0].from, auto[1].from, auto[2]), ((50, 150), (50, 90), Level::default()));
        assert!((auto[0].gamma - 1.0).abs() < 0.03 && (auto[1].gamma - 1.0).abs() < 0.03, "{auto:?}");
        let to = s.with(&Adjust::AutoLevel);
        assert_eq!((to.get(0, 0), to.get(40, 0)[1], to.get(100, 0)[0]), ([0, 0, 77, 255], 255, 255));
        assert_eq!(s.histogram().after(&auto), Histogram::none().after(&auto).clone_from_px(&to));
        // Nothing to go by.
        assert_eq!(Subject::of(&Document::new(5, 5, [0; 4])).histogram().auto(), [Level::default(); 3]);
    }

    impl Histogram {
        fn clone_from_px(mut self, px: &Raster) -> Histogram {
            px.to_pixels().iter().for_each(|p| (0..3).for_each(|k| self.0[k][p[k] as usize] += 1));
            self
        }
    }

    #[test]
    fn curves() {
        let at = |p: &[(u8, u8)], x: usize| curve(p)[x * 4];
        for x in [0, 1, 77, 254, 255] {
            assert!((at(&STRAIGHT, x) - x as f32).abs() < 1e-3);
            assert!((at(&[(0, 255), (255, 0)], x) - (255 - x) as f32).abs() < 1e-3);
            assert_eq!(at(&[(90, 12)], x), 12.0);
        }
        let bow = [(0, 0), (64, 100), (190, 200), (255, 255)];
        for (x, y) in bow {
            assert!((at(&bow, x as usize) - y as f32).abs() < 1e-3);
        }
        // No corner at a point, and no bend at the ends.
        let c = curve(&bow);
        let slope = |i: usize| c[i + 1] - c[i];
        assert!((slope(64 * 4) - slope(64 * 4 - 1)).abs() < 0.01 && (slope(1) - slope(0)).abs() < 0.001);
        // Level outside, and never past the ends of the scale.
        assert_eq!((at(&[(50, 30), (200, 90)], 10), at(&[(50, 30), (200, 90)], 240)), (30.0, 90.0));
        assert!(curve(&[(0, 0), (10, 255), (20, 0), (30, 255), (255, 0)]).iter().all(|v| (0.0..=255.0).contains(v)));
        let up = Adjust::Curves(Curves::Luminosity(vec![(0, 148), (255, 255)]));
        near(one(up, [0, 0, 0, 255]), [148, 148, 148], 0);
        let red = Adjust::Curves(Curves::Rgb([vec![(0, 10), (255, 10)], STRAIGHT.to_vec(), STRAIGHT.to_vec()]));
        assert_eq!(one(red, [200, 100, 50, 9]), [10, 100, 50, 9]);
    }

    #[test]
    fn highlights_and_shadows() {
        let set = |h, s, c| Adjust::HighlightsShadows { highlights: h, shadows: s, clarity: c, radius: 4.0 };
        // Left half dark, right half bright, and a see-through stripe that has no say.
        let px: Vec<Px> = (0..300 * 200).map(|i| match i % 300 { 0..=139 => [20, 30, 60, 255], 140..=159 => [255, 0, 255, 0], _ => [210, 220, 230, 255] }).collect();
        let mut d = Document::new(300, 200, [0; 4]);
        d.layer_mut().px = Raster::from_pixels(300, 200, &px);
        let s = Subject::of(&d);
        let (dark, bright) = (|r: &Raster| r.get(20, 100), |r: &Raster| r.get(280, 100));
        let up = s.with(&set(0.0, 100.0, 0.0));
        assert!(grey(dark(&up)) > grey([20, 30, 60, 0]) + 20.0 && grey(bright(&up)) < 229.0, "{:?} {:?}", dark(&up), bright(&up));
        let down = s.with(&set(-100.0, 0.0, 0.0));
        assert!(grey(bright(&down)) < grey([210, 220, 230, 0]) - 15.0, "{:?}", bright(&down));
        // An even part has no detail to bring out, and the stripe doesn't shine into it.
        let clear = s.with(&set(0.0, 0.0, 100.0));
        assert_eq!((dark(&clear), clear.get(139, 100), clear.get(160, 0)), ([20, 30, 60, 255], [20, 30, 60, 255], [210, 220, 230, 255]));
        // Black has no color to brighten.
        assert_eq!(one(set(0.0, 100.0, 0.0), [0, 0, 0, 255]), [0, 0, 0, 255]);
    }
}
