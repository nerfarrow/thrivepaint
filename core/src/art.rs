//! Artistic: pictures as someone would draw, cut or dab them.

use crate::{
    adjust::{grey, Subject},
    blur::{self, Rows},
    effect::{byte, straight, towards, Stop},
    geom::Rect,
    light::{Light, V4},
    noise::{self, high, low, scatter},
    raster::Raster,
    style::near,
    Px,
};

/// How the lines of a linocut run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cut {
    Parallel,
    Contour,
    CrossHatch,
}

impl Cut {
    pub const ALL: [Cut; 3] = [Cut::Parallel, Cut::Contour, Cut::CrossHatch];

    pub fn label(self) -> &'static str {
        match self {
            Cut::Parallel => "Parallel",
            Cut::Contour => "Contour",
            Cut::CrossHatch => "Cross-hatch",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Linocut {
    pub lines: Cut,
    pub angle: f32,
    pub spacing: f32,
    pub contrast: f32,
    pub gamma: f32,
    pub roughness: f32,
    pub ink: [u8; 3],
    pub paper: [u8; 3],
    pub seed: u32,
}

/// `fill`, `tone`, `scatter` and `hues` in percent.
#[derive(Clone, Debug, PartialEq)]
pub struct Dabs {
    pub size: f32,
    pub fill: f32,
    pub tone: f32,
    pub scatter: f32,
    pub hues: f32,
    pub ground: Px,
    pub seed: u32,
}

/// Lightness and color as the eye has them (Björn Ottosson's Oklab, public domain), from real light.
fn eye(c: [f32; 3]) -> [f32; 3] {
    let [r, g, b] = c;
    let l = (0.412_221_47 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s, 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s, 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s]
}

fn from_eye(c: [f32; 3]) -> [f32; 3] {
    let [l, a, b] = c;
    let x = (l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let y = (l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let z = (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    [4.076_741_7 * x - 3.307_711_6 * y + 0.230_969_94 * z, -1.268_438 * x + 2.609_757_4 * y - 0.341_319_4 * z, -0.004_196_086_3 * x - 0.703_418_6 * y + 1.707_614_7 * z]
}

/// What a pixel has to do with those round it before it is inked: fitted to the manual's picture,
/// where this rule says for all but three pixels of a thousand whether they are.
const INK: [[f32; 5]; 5] = [[-1.0; 5], [-1.0; 5], [-1.0, -1.0, 30.0, -1.0, -1.0], [-1.0; 5], [-1.0, -1.0, -5.0, -1.0, -1.0]];

impl Subject {
    /// Black where it is darker than round about, and the picture shining through itself where not.
    pub(crate) fn ink(&self, stop: &Stop, outline: f32, coloring: f32) -> Raster {
        const SOFT: f32 = 3.0;
        let far = blur::gauss_margin(SOFT);
        let (least, color) = (outline * 2.55, coloring.clamp(0.0, 100.0) / 100.0);
        let light = Light::plain();
        self.by_tiles(stop, 2, true, |r| {
            let a = r.grow(far);
            let w = a.w() as usize;
            let v = near(&self.px, a);
            let mut soft = Rows::new(v.iter().map(|p| light.load(*p)).collect::<Vec<V4>>(), w, false);
            soft.gauss(SOFT);
            let solid = v.iter().all(|p| p[3] == 255);
            let greys: Vec<f32> = v.iter().map(|p| grey(*p) * p[3] as f32 / 255.0).collect();
            let gone: Vec<f32> = if solid { vec![] } else { v.iter().map(|p| 1.0 - p[3] as f32 / 255.0).collect() };
            let mut out = Vec::with_capacity((r.w() * r.h()) as usize);
            // The kernel for a row of pixels: offset by offset, which the processor does for many at once.
            let around = |v: &[f32], at: usize, sum: &mut [f32]| {
                sum.fill(0.0);
                for (j, k) in INK.iter().enumerate().flat_map(|(j, row)| row.iter().enumerate().map(move |(i, k)| (j * w + i, k))) {
                    sum.iter_mut().zip(&v[at + j - 2 * w - 2..]).for_each(|(s, v)| *s += k * v);
                }
            };
            let wide = r.w() as usize;
            let (mut edges, mut holes) = (vec![0.0; wide], vec![0.0; wide]);
            for (x, at) in (0..r.h() as usize).flat_map(|y| (0..wide).map(move |x| (x, (y + far as usize) * w + x + far as usize))) {
                if x == 0 {
                    around(&greys, at, &mut edges);
                    if !solid {
                        around(&gone, at, &mut holes);
                    }
                }
                let here = v[at];
                if here[3] == 0 {
                    out.push(here);
                    continue;
                }
                // What can't be seen counts as if it were the same as here.
                let sum = edges[x] + grey(here) * holes[x];
                out.push(if sum < least {
                    [0, 0, 0, here[3]]
                } else {
                    let b = light.store(soft.v[at]);
                    let g = grey(b);
                    let one = |k: usize| byte(255.0 - (255.0 - here[k] as f32) * (255.0 - g - (b[k] as f32 - g) * color) / 255.0);
                    [one(0), one(1), one(2), here[3]]
                });
            }
            out
        })
    }

    /// Grey, divided by how bright it is round about: only what is darker than that leaves a line.
    /// What Range does the manual only says in words; here it makes the surroundings count as brighter.
    pub(crate) fn pencil(&self, stop: &Stop, tip: f32, range: f32) -> Raster {
        let sigma = tip / 2.0 + 0.3;
        let far = blur::gauss_margin(sigma);
        self.by_tiles(stop, 2, true, |r| {
            let a = r.grow(far);
            let w = a.w() as usize;
            let v = near(&self.px, a);
            // Times alpha, and alpha.
            let mut soft = Rows::new(v.iter().map(|p| V4([grey(*p) * p[3] as f32 / 255.0, 0.0, 0.0, p[3] as f32 / 255.0])).collect::<Vec<V4>>(), w, false);
            soft.gauss(sigma);
            (0..r.h() as usize)
                .flat_map(|y| (0..r.w() as usize).map(move |x| (y + far as usize) * w + x + far as usize))
                .map(|at| {
                    let (here, round) = (v[at], soft.v[at]);
                    if here[3] == 0 {
                        return here;
                    }
                    let under = round.0[0] / round.0[3].max(1e-3) + range;
                    let g = byte((255.0 * (grey(here) + 0.5) / (under + 0.5).max(0.5)).min(255.0));
                    [g, g, g, here[3]]
                })
                .collect()
        })
    }

    /// Of so many steps of brightness the one that is there most often round a pixel, and the average
    /// color of all that have it. Which of two that are there as often, the darker one.
    pub(crate) fn oil(&self, stop: &Stop, brush: i32, coarseness: i32) -> Raster {
        let (r0, steps) = (brush.clamp(1, 60), coarseness.clamp(1, 255) as u32);
        let step = |p: Px| {
            let l = (19595 * p[0] as u32 + 38470 * p[1] as u32 + 7471 * p[2] as u32) >> 16;
            ((l * steps * 2 + 255) / 510) as u8
        };
        let edge = self.px.bounds();
        self.tiles(stop, |r| {
            let a = r.grow(r0).and(edge);
            let w = a.w() as usize;
            // Color times alpha, and which step it is.
            let mut v = self.part(a);
            let mut at = vec![0u8; v.len()];
            for (p, s) in v.iter_mut().zip(&mut at) {
                *s = step(*p);
                if p[3] < 255 {
                    (0..3).for_each(|k| p[k] = ((p[k] as u32 * p[3] as u32 + 127) / 255) as u8);
                }
            }
            let n = steps as usize + 1;
            let mut many = vec![0u16; n.next_multiple_of(16)];
            let mut sums = vec![[0u32; 4]; n];
            let mut out = Vec::with_capacity((r.w() * r.h()) as usize);
            for y in r.y0..r.y1 {
                many.fill(0);
                sums.fill([0; 4]);
                let rows = (y - r0).max(a.y0)..(y + r0 + 1).min(a.y1);
                let column = |x: i32, come: bool, many: &mut [u16], sums: &mut [[u32; 4]]| {
                    if x < a.x0 || x >= a.x1 {
                        return;
                    }
                    for j in rows.clone() {
                        let i = (j - a.y0) as usize * w + (x - a.x0) as usize;
                        let (p, s) = (v[i], at[i] as usize);
                        let sum = &mut sums[s];
                        if come {
                            many[s] += 1;
                            (0..4).for_each(|k| sum[k] += p[k] as u32);
                        } else {
                            many[s] -= 1;
                            (0..4).for_each(|k| sum[k] -= p[k] as u32);
                        }
                    }
                };
                (r.x0 - r0..r.x0 + r0).for_each(|x| column(x, true, &mut many, &mut sums));
                for x in r.x0..r.x1 {
                    column(x + r0, true, &mut many, &mut sums);
                    let top = many.chunks_exact(16).fold([0u16; 16], |m, c| std::array::from_fn(|i| m[i].max(c[i]))).into_iter().max().unwrap_or(0);
                    let best = many.iter().position(|m| *m == top).unwrap_or(0);
                    let (s, m) = (sums[best], top.max(1) as u32);
                    out.push(straight(s.map(|s| ((s + m / 2) / m) as u8)));
                    column(x - r0, false, &mut many, &mut sums);
                }
            }
            out
        })
    }

    /// Lines of ink, as wide as the picture is dark there. How Contour and Cross-hatch run is my choice:
    /// bent by the brightness round about, and with a second set across where it is dark.
    pub(crate) fn linocut(&self, stop: &Stop, l: &Linocut) -> Raster {
        let light = Light::real();
        let of = |c: [u8; 3]| c.map(|v| light.one(v));
        let (ink, paper) = (of(l.ink), of(l.paper));
        let spacing = l.spacing.max(1.0);
        let d = towards(l.angle);
        // The lines lie along the angle.
        let across = (-d.y / spacing as f64, d.x / spacing as f64);
        // How dark each brightness is.
        let dark: Vec<f32> = (0..=255)
            .map(|v| {
                let s = ((v as f32 / 255.0 - 0.5) * l.contrast + 0.5).clamp(0.0, 1.0);
                0.965 * (1.0 - s.powf(1.0 / l.gamma.max(0.01)))
            })
            .collect();
        let rough = l.roughness.clamp(0.0, 100.0) / 100.0 * 0.62;
        let sigma = if l.lines == Cut::Contour { 2.0 * spacing } else { 0.0 };
        let shrink = if sigma > 8.0 { (sigma / 4.0).log2().floor().exp2() as i32 } else { 1 };
        let tone = |p: Px| {
            let y = 0.2126 * light.one(p[0]) + 0.7152 * light.one(p[1]) + 0.0722 * light.one(p[2]);
            light.byte(y)
        };
        let seed = l.seed as u64;
        self.by_tiles(stop, 2, true, |r| {
            let (w, h) = (r.w() as usize, r.h() as usize);
            let v = self.part(r);
            // How far it is across the lines, in lines, where the pixel's corner is and all others.
            let bend = if sigma > 0.0 { self.bend(r, sigma, shrink) } else { vec![] };
            let wide = w + 1;
            let mut far = vec![[0.0f32; 2]; wide * (h + 1)];
            let sets = if l.lines == Cut::CrossHatch { 2 } else { 1 };
            // Whole lines are left out, so that single numbers are fine enough far down a large picture.
            let base = [0, 1].map(|s| {
                let (x, y) = if s == 0 { (across.0, across.1) } else { (across.1, -across.0) };
                (r.x0 as f64 * x + r.y0 as f64 * y).floor()
            });
            for (i, f) in far.iter_mut().enumerate() {
                let (x, y) = (r.x0 as f64 + (i % wide) as f64, r.y0 as f64 + (i / wide) as f64);
                for s in 0..sets {
                    let k = if s == 0 { across } else { (across.1, -across.0) };
                    let mut u = (x * k.0 + y * k.1 - base[s]) as f32;
                    if rough > 0.0 {
                        let (x, y) = (x / (3.5 * spacing as f64), y / (3.5 * spacing as f64));
                        let set = seed ^ (s as u64) << 40;
                        u += rough * (noise::at(set, x, y) + 0.5 * noise::at(set ^ 1 << 41, 2.0 * x, 2.0 * y));
                    }
                    f[s] = u + if sigma > 0.0 { bend[i] } else { 0.0 };
                }
            }
            let mut out = v;
            for (y, row) in out.chunks_mut(w).enumerate() {
                for (x, p) in row.iter_mut().enumerate().filter(|(_, p)| p[3] > 0) {
                    let at = y * wide + x;
                    let dark = dark[tone(*p) as usize];
                    let cover = |s: usize, share: f32| {
                        if share <= 0.0 {
                            return 0.0;
                        }
                        let u = far[at][s];
                        // How much of a line a pixel is wide there.
                        let (dx, dy) = (far[at + 1][s] - u, far[at + wide][s] - u);
                        let wide = (dx * dx + dy * dy).sqrt().clamp(1e-4, 1.0);
                        // All ink there is up to a place, from the middle between two lines on.
                        let up_to = |u: f32| u.floor() * share + (u - u.floor() - (0.5 - share / 2.0)).clamp(0.0, share);
                        ((up_to(u + wide / 2.0) - up_to(u - wide / 2.0)) / wide).clamp(0.0, 1.0)
                    };
                    let free = if sets == 1 {
                        1.0 - cover(0, dark)
                    } else {
                        // Up to two fifths one set does it alone.
                        let first = dark.min(0.4 + (dark - 0.4).max(0.0) / 2.0);
                        let second = 1.0 - (1.0 - dark) / (1.0 - first);
                        (1.0 - cover(0, first)) * (1.0 - cover(1, second))
                    };
                    let one = |k: usize| light.byte(ink[k] + (paper[k] - ink[k]) * free);
                    *p = [one(0), one(1), one(2), p[3]];
                }
            }
            out
        })
    }

    /// How far the lines of a contour give way to the brightness round about, for every pixel and one more.
    fn bend(&self, r: Rect, sigma: f32, k: i32) -> Vec<f32> {
        // Three lines from black to white.
        const MOST: f32 = 3.0;
        let a = Rect::new(r.x0.div_euclid(k) - 1, r.y0.div_euclid(k) - 1, r.x1.div_euclid(k) + 2, r.y1.div_euclid(k) + 2);
        let sigma = sigma / k as f32;
        let far = blur::gauss_margin(sigma);
        let a = a.grow(far);
        let w = a.w() as usize;
        let edge = self.px.bounds();
        // One pixel of each small square has to do: it gets blurred much more than that.
        let mut v = Vec::with_capacity(w * a.h() as usize);
        for (y, x) in (a.y0..a.y1).flat_map(|y| (a.x0..a.x1).map(move |x| (y, x))) {
            let mut sum = 0.0;
            for (dx, dy) in [(1, 1), (3, 1), (1, 3), (3, 3)] {
                let p = self.px.get((x * k + dx * k / 4).clamp(0, edge.x1 - 1), (y * k + dy * k / 4).clamp(0, edge.y1 - 1));
                let l = grey(p) / 255.0;
                sum += if p[3] == 255 { l } else { 1.0 + (l - 1.0) * p[3] as f32 / 255.0 };
            }
            v.push(sum / 4.0);
        }
        let mut v = Rows::new(v, w, false);
        v.gauss(sigma);
        let at = |p: i32, start: i32| {
            let p = (p as f32 + 0.5) / k as f32 - 0.5 - start as f32;
            (p as usize, p.fract())
        };
        let mut out = Vec::with_capacity(((r.w() + 1) * (r.h() + 1)) as usize);
        for y in r.y0..=r.y1 {
            let (j, t) = at(y, a.y0);
            for x in r.x0..=r.x1 {
                let (i, s) = at(x, a.x0);
                let one = |j: usize| v.v[j * w + i] * (1.0 - s) + v.v[j * w + i + 1] * s;
                out.push(MOST * (one(j) * (1.0 - t) + one(j + 1) * t));
            }
        }
        out
    }

    /// Dabs of paint, one for each square of a grid, in the color there is under their middle.
    pub(crate) fn dabs(&self, stop: &Stop, d: &Dabs) -> Raster {
        let light = Light::real();
        let size = d.size.max(2.0) as f64;
        let part = |v: f32| v.clamp(0.0, 100.0) / 100.0;
        let (tone, hues) = (part(d.tone), part(d.hues));
        let jitter = part(d.scatter) as f64;
        let largest = size as f32 * (d.fill.max(0.0) / 100.0 / std::f32::consts::PI).sqrt();
        let c = self.center((0.0, 0.0));
        // Each square has its one, dark and colorful ones often a second; those farther down and to
        // the right lie over the others.
        let reach = largest as f64 + 1.0 + size * jitter / 2.0;
        let edge = self.px.bounds();
        let seed = d.seed as u64;
        let ground = light.load(d.ground);
        struct Dab {
            x: f32,
            y: f32,
            r: f32,
            color: V4,
        }
        self.tiles(stop, |r| {
            let on = |v: f64| (v / size).floor() as i32;
            let cells = Rect::new(on(r.x0 as f64 - c.x - reach), on(r.y0 as f64 - c.y - reach), on(r.x1 as f64 - c.x + reach) + 1, on(r.y1 as f64 - c.y + reach) + 1);
            let mut dabs: Vec<Dab> = vec![];
            for (y, x, more) in (cells.y0..cells.y1).flat_map(|y| (cells.x0..cells.x1).flat_map(move |x| [(y, x, false), (y, x, true)])) {
                let h = [0, 1].map(|i| noise::place(seed ^ (i + 4 * more as u64) << 40, x, y));
                let at = |v: i32, by: f32| (v as f64 + 0.5 + (by as f64 - 0.5) * jitter) * size;
                let (px, py) = (c.x + at(x, low(h[0])), c.y + at(y, high(h[0])));
                let p = self.px.get(px.floor() as i32, py.floor() as i32);
                if p[3] == 0 || !edge.contains(px.floor() as i32, py.floor() as i32) {
                    continue;
                }
                let mut e = eye([light.one(p[0]), light.one(p[1]), light.one(p[2])]);
                let colorful = e[1].hypot(e[2]);
                // Fitted to the dabs of two pictures: smaller the brighter, but not the colorful ones.
                let k = (1.0 - tone * (0.6 * e[0] - 1.4 * colorful)).clamp(0.3, 1.0);
                if more && low(noise::place(seed ^ 9 << 40, x, y)) >= 0.45 * tone * (k - 0.3) / 0.7 {
                    continue;
                }
                if hues > 0.0 {
                    let way = |v: f32| (2.0 * v - 1.0) * hues;
                    let (s, t) = (0.55 * way(high(h[1]))).sin_cos();
                    let m = 1.0 + 0.35 * way(low(scatter(h[1])));
                    e = [e[0] + 0.16 * way(low(h[1])), (e[1] * t - e[2] * s) * m, (e[1] * s + e[2] * t) * m];
                }
                let a = p[3] as f32 / 255.0;
                let [cr, cg, cb] = from_eye(e).map(|v| v.clamp(0.0, 1.0) * a);
                dabs.push(Dab { x: (px - r.x0 as f64) as f32, y: (py - r.y0 as f64) as f32, r: largest * k, color: V4([cr, cg, cb, a]) });
            }
            let (w, h) = (r.w(), r.h());
            // What can't be seen gets no ground under it.
            let mut sum: Vec<V4> = self.part(r).iter().map(|p| ground * (p[3] as f32 / 255.0)).collect();
            for d in dabs {
                let y0 = ((d.y - d.r - 1.0) as i32).max(0);
                for y in y0..((d.y + d.r + 1.0).ceil() as i32).min(h) {
                    let dy = y as f32 + 0.5 - d.y;
                    let half = ((d.r + 0.5).powi(2) - dy * dy).max(0.0).sqrt();
                    for x in ((d.x - half - 0.5) as i32).max(0)..((d.x + half + 0.5).ceil() as i32).min(w) {
                        let dx = x as f32 + 0.5 - d.x;
                        let k = (d.r + 0.5 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0);
                        if k > 0.0 {
                            let s = &mut sum[(y * w + x) as usize];
                            *s = d.color * k + *s * (1.0 - d.color.0[3] * k);
                        }
                    }
                }
            }
            sum.into_iter().map(|v| light.store(v)).collect()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effect::{tests::{busy, doc, run}, Effect};

    fn lines(lines: Cut) -> Linocut {
        Linocut { lines, angle: 0.0, spacing: 8.0, contrast: 1.0, gamma: 1.0, roughness: 0.0, ink: [0; 3], paper: [255; 3], seed: 0 }
    }

    fn dots() -> Dabs {
        Dabs { size: 12.0, fill: 141.0, tone: 100.0, scatter: 100.0, hues: 0.0, ground: [255; 4], seed: 0 }
    }

    /// How much light all of it has.
    fn mean(r: &Raster) -> f32 {
        let light = Light::real();
        let v = r.to_pixels();
        v.iter().map(|p| light.one(p[1])).sum::<f32>() / v.len() as f32
    }

    #[test]
    fn drawn_by_hand() {
        // An even picture has no lines: white paper, and with ink as much color as is let through.
        let d = doc(90, 70, |_, _| [180, 130, 90, 255]);
        for range in [0.0, -20.0] {
            assert!(run(&d, &Effect::PencilSketch { tip: 4.0, range }).to_pixels().iter().all(|p| *p == [255; 4]));
        }
        let colorful = |coloring| {
            let p = run(&d, &Effect::InkSketch { outline: 0.0, coloring }).get(40, 40);
            p[0] - p[2]
        };
        assert!(colorful(0.0) + 15 < colorful(100.0), "{} {}", colorful(0.0), colorful(100.0));
        // Along an edge there is one.
        let d = doc(90, 70, |x, _| if x < 45 { [70, 70, 70, 255] } else { [220, 220, 220, 255] });
        let to = run(&d, &Effect::PencilSketch { tip: 4.0, range: 0.0 });
        assert!(to.get(44, 30)[0] < 190 && to.get(10, 30)[0] == 255 && to.get(80, 30)[0] == 255);
        let to = run(&d, &Effect::InkSketch { outline: 50.0, coloring: 50.0 });
        assert!((40..50).any(|x| to.get(x, 30)[0] == 0) && to.get(10, 30)[0] > 0 && to.get(80, 30)[0] > 200);
    }

    #[test]
    fn brushed() {
        // The most frequent one wins; a lone dot is gone.
        let d = doc(90, 70, |x, y| if (x, y) == (20, 20) { [255; 4] } else if x < 45 { [10, 60, 200, 255] } else { [250, 200, 0, 255] });
        let to = run(&d, &Effect::OilPainting { brush: 3, coarseness: 50 });
        assert!((0..70).all(|y| to.get(20, y) == [10, 60, 200, 255] && to.get(43, y) == [10, 60, 200, 255] && to.get(46, y) == [250, 200, 0, 255]));
        // As asking each one round it, also at the edges and where it is see-through.
        let d = busy(150, 130);
        let px = &d.layer().px;
        let (brush, coarse) = (2, 30);
        let to = run(&d, &Effect::OilPainting { brush, coarseness: coarse });
        for (x, y) in [(0, 0), (149, 129), (39, 40), (41, 80), (75, 2), (100, 77), (81, 41)] {
            let mut n = vec![(0, [0i64; 4]); coarse as usize + 1];
            for (i, j) in (y - brush..=y + brush).flat_map(|j| (x - brush..=x + brush).map(move |i| (i, j))).filter(|(i, j)| px.bounds().contains(*i, *j)) {
                let p = px.get(i, j);
                if p[3] == 0 {
                    continue;
                }
                let l = &mut n[((grey(p).floor() * coarse as f32) / 255.0).round() as usize];
                l.0 += p[3] as i64;
                (0..3).for_each(|k| l.1[k] += p[k] as i64 * p[3] as i64);
            }
            let best = n.iter().rev().max_by_key(|l| l.0).unwrap();
            let p = to.get(x, y);
            if best.0 == 0 || p[3] == 0 {
                continue;
            }
            assert!((0..3).all(|k| (p[k] as i64 - best.1[k] / best.0).abs() <= 1), "{x}, {y}: {p:?} {best:?}");
        }
    }

    #[test]
    fn as_much_ink_as_it_is_dark() {
        for c in Cut::ALL {
            for v in [0u8, 90, 188, 230, 255] {
                let d = doc(320, 320, |_, _| [v, v, v, 255]);
                for roughness in [0.0, 60.0] {
                    let to = run(&d, &Effect::Linocut(Linocut { roughness, ..lines(c) }));
                    let want = 1.0 - 0.965 * (1.0 - v as f32 / 255.0);
                    let l = mean(&to);
                    // The tone goes by the stored number, as theirs does.
                    let real = 1.0 - 0.965 * (1.0 - Light::real().one(v));
                    assert!((l - want).abs() < 0.04 || (l - real).abs() < 0.04, "{c:?} {v} {roughness}: {l}, not {want} or {real}");
                }
            }
        }
        // 0 is level, 90 upright.
        let d = doc(160, 160, |_, _| [188, 188, 188, 255]);
        let to = run(&d, &Effect::Linocut(lines(Cut::Parallel)));
        assert!((0..160).all(|y| to.get(3, y) == to.get(140, y)) && (0..8).any(|y| to.get(80, 80 + y)[0] < 30) && (0..8).any(|y| to.get(80, 80 + y)[0] > 230));
        let to = run(&d, &Effect::Linocut(Linocut { angle: 90.0, ink: [200, 0, 0], paper: [0, 0, 90], ..lines(Cut::Parallel) }));
        assert!((0..160).all(|x| to.get(x, 3) == to.get(x, 140)) && to.to_pixels().contains(&[200, 0, 0, 255]) && to.to_pixels().contains(&[0, 0, 90, 255]));
    }

    #[test]
    fn dabs_of_paint() {
        // Pale ones are smaller, unless tone counts for nothing.
        let part = |v: u8, d: Dabs| {
            let to = run(&doc(240, 240, |_, _| [v, v, 0, 255]), &Effect::Pointillism(d)).to_pixels();
            1.0 - to.iter().map(|p| Light::real().one(p[2])).sum::<f32>() / to.len() as f32
        };
        let (dark, pale) = (part(30, dots()), part(245, dots()));
        assert!(dark > pale + 0.1, "{dark} {pale}");
        let (dark, pale) = (part(30, Dabs { tone: 0.0, ..dots() }), part(245, Dabs { tone: 0.0, ..dots() }));
        assert!((dark - pale).abs() < 0.02, "{dark} {pale}");
        // In a row there is as much of them as was asked for.
        let even = part(0, Dabs { tone: 0.0, scatter: 0.0, fill: 50.0, ..dots() });
        assert!((even - 0.5).abs() < 0.03, "{even}");
        // Their color is the picture's, the ground what was chosen, and nothing where there is nothing.
        let d = doc(200, 200, |x, _| if x < 100 { [20, 90, 200, 255] } else { [0; 4] });
        let to = run(&d, &Effect::Pointillism(Dabs { ground: [0; 4], ..dots() }));
        assert!(to.to_pixels().iter().all(|p| p[3] == 0 || (0..3).all(|k| p[k].abs_diff([20, 90, 200][k]) <= 12 || p[3] < 40)) && to.get(150, 100) == [0; 4]);
        // Other seeds, other dots; the same seed, the same ones.
        let d = busy(300, 200);
        let of = |seed| run(&d, &Effect::Pointillism(Dabs { seed, hues: 50.0, ..dots() })).to_pixels();
        assert!(of(1) == of(1) && of(1) != of(2));
    }
}
