//! Render: pictures out of nothing but numbers, laid over what is there or put in its place.

use crate::{
    adjust::Subject,
    blend::{acc_of, over, px_of, BlendMode},
    effect::{byte, towards, Stop},
    geom::Rect,
    light::{Light, V4},
    noise,
    raster::Raster,
    Px,
};

/// How it goes over what is there. Nothing: in its place.
pub type Lay = Option<BlendMode>;

#[derive(Clone, Debug, PartialEq)]
pub enum Fractal {
    Julia,
    Mandelbrot { invert: bool },
}

/// So far out (squared) a number is gone for good.
const GONE: f64 = 1e5;

impl Subject {
    fn rendered(&self, stop: &Stop, lay: Lay, f: impl Fn(Rect) -> Vec<Px> + Sync) -> Raster {
        self.tiles(stop, |r| {
            let mut new = f(r);
            match lay {
                Some(mode) => new.iter_mut().zip(self.part(r)).for_each(|(n, p)| *n = px_of(over(mode, acc_of(p), *n, 1.0))),
                None => new.iter_mut().filter(|p| p[3] == 0).for_each(|p| *p = [0; 4]),
            }
            new
        })
    }

    /// Noise of two colors: at first in cells half as wide as `scale`, then finer and finer.
    pub(crate) fn clouds(&self, stop: &Stop, scale: f32, roughness: f32, seed: u32, colors: [Px; 2], lay: Lay) -> Raster {
        let light = Light::plain();
        let [a, b] = colors.map(|c| light.load(c));
        let rounds: Vec<(f64, f32)> = (0..12).map(|n| (scale as f64 / 2.0 / f64::from(1 << n), 1.19 * roughness.clamp(0.0, 1.0).powi(n))).take_while(|(cell, k)| *cell >= 1.0 && *k > 0.003).collect();
        self.rendered(stop, lay, |r| {
            let w = r.w() as usize;
            let mut v = vec![0.0f32; w];
            let mut out = Vec::with_capacity(w * r.h() as usize);
            for y in r.y0..r.y1 {
                v.fill(0.0);
                for (n, (cell, k)) in rounds.iter().enumerate() {
                    let seed = (seed as u64) << 8 | n as u64;
                    let start = |p: i32, o: u64| (p as f64 + 0.5) / cell + noise::low(noise::scatter(seed << 1 | o)) as f64;
                    noise::row::<true>(seed, start(r.x0, 0), start(y, 1), 1.0 / cell, &mut v, |t, v| *t += k * v);
                }
                out.extend(v.iter().map(|v| {
                    let t = (0.5 + 0.5 * v).clamp(0.0, 1.0);
                    light.store(a * (1.0 - t) + b * t)
                }));
            }
            out
        })
    }

    /// As Microsoft describes the turbulence of Direct2D. Each channel has its own noise, alpha too.
    /// A size, which that has as well, is left out: what is selected says as much.
    pub(crate) fn turbulence(&self, stop: &Stop, octaves: u32, period: f32, sum: bool, seed: u32, lay: Lay) -> Raster {
        let period = period.max(1.0) as f64;
        self.rendered(stop, lay, |r| {
            let w = r.w() as usize;
            let mut v = vec![[0.0f32; 4]; w];
            let mut one = vec![0.0f32; w];
            let mut out = Vec::with_capacity(w * r.h() as usize);
            for y in r.y0..r.y1 {
                for k in 0..4 {
                    one.fill(0.0);
                    for n in 1..=octaves {
                        let seed = (seed as u64) << 8 | (n as u64) << 2 | k as u64;
                        let step = n as f64 / period;
                        let start = |p: i32, o: u64| (p as f64 + 0.5) * step + noise::low(noise::scatter(seed << 1 | o)) as f64;
                        // Its slopes are a little steeper than ours.
                        let much = 1.15 / n as f32;
                        if sum {
                            noise::row::<false>(seed, start(r.x0, 0), start(y, 1), step, &mut one, |t, v| *t += much * v);
                        } else {
                            noise::row::<false>(seed, start(r.x0, 0), start(y, 1), step, &mut one, |t, v| *t += much * v.abs());
                        }
                    }
                    v.iter_mut().zip(&one).for_each(|(v, o)| v[k] = if sum { (o + 1.0) / 2.0 } else { *o });
                }
                out.extend(v.iter().map(|v| v.map(|v| byte(255.0 * v.clamp(0.0, 1.0)))));
            }
            out
        })
    }

    pub(crate) fn fractal(&self, stop: &Stop, kind: &Fractal, factor: f32, zoom: f32, angle: f32, lay: Lay) -> Raster {
        let (c, r) = (self.center((0.0, 0.0)), self.half().max(0.5));
        let d = towards(match kind {
            Fractal::Julia => angle + 45.0,
            Fractal::Mandelbrot { .. } => angle,
        });
        let wide = match kind {
            Fractal::Julia => std::f64::consts::SQRT_2 / zoom as f64,
            Fractal::Mandelbrot { .. } => 1.0 / (20.0 * zoom as f64).max(2.0 / 3.0),
        } / r;
        let (cos, sin) = (d.x * wide, -d.y * wide);
        // The first color of the Mandelbrot set is not quite see-through.
        let start = if *kind == Fractal::Julia { 0.0 } else { 64.0 };
        // Four times 255 is as bright as it gets, and nobody sees what is counted past that.
        let most = ((1020.0 - start) / factor).ceil() as u32 + 1;
        let fixed = (*kind == Fractal::Julia).then_some((0.3125, 0.03));
        // Any number of places of the picture, the quickest way there is.
        let count = |at: Vec<(f64, f64)>| -> Vec<f32> {
            let at = at.into_iter().map(|(x, y)| (x - c.x, y - c.y)).map(|(x, y)| (x * cos - y * sin, x * sin + y * cos));
            let at: Vec<_> = if fixed.is_some() { at.collect() } else { at.map(|(u, v)| (u - 0.7, v - 0.29)).collect() };
            let mut n = rounds(&at, fixed, most);
            n.iter_mut().for_each(|n| *n = (*n * factor + start).min(1020.0));
            n
        };
        let show = |k: f32| -> V4 {
            let one = |from: f32| ((k - from) / 255.0).clamp(0.0, 1.0);
            let a = one(0.0);
            let of = |v: f32| a * v;
            match kind {
                Fractal::Julia => V4([of(one(255.0)), of(one(510.0)), of(one(765.0)), a]),
                Fractal::Mandelbrot { invert } => {
                    let of = |v: f32| of(if *invert { 1.0 - v } else { v });
                    V4([of(one(765.0)), of(one(510.0)), of(one(255.0)), a])
                }
            }
        };
        let light = Light::plain();
        self.rendered(stop, lay, |r| {
            // One more all round: where the next one looks different it takes a closer look.
            let a = r.grow(1);
            let w = a.w() as usize;
            let counts = count((a.y0..a.y1).flat_map(|y| (a.x0..a.x1).map(move |x| (x as f64 + 0.5, y as f64 + 0.5))).collect());
            let mut out = Vec::with_capacity((r.w() * r.h()) as usize);
            let (mut again, mut near) = (Vec::new(), Vec::new());
            for (y, x) in (0..r.h() as usize).flat_map(|y| (0..r.w() as usize).map(move |x| (y, x))) {
                let at = (y + 1) * w + x + 1;
                let here = counts[at];
                let off = [at - 1, at + 1, at - w, at + w].iter().fold(0.0f32, |o, i| o.max((counts[*i] - here).abs()));
                if off >= 24.0 {
                    again.push(out.len());
                    near.extend(SPREAD.iter().map(|o| ((r.x0 + x as i32) as f64 + 0.5 + o.0 / 16.0, (r.y0 + y as i32) as f64 + 0.5 + o.1 / 16.0)));
                }
                out.push(light.store(show(here)));
            }
            if !stop.on() {
                for (to, n) in again.into_iter().zip(count(near).chunks(SPREAD.len())) {
                    let sum = n.iter().fold(V4::default(), |sum, n| sum + show(*n));
                    out[to] = light.store(sum * (1.0 / SPREAD.len() as f32));
                }
            }
            out
        })
    }
}

/// Where in a pixel a closer look is taken, in sixteenths from its middle: no two in a row or a column.
const SPREAD: [(f64, f64); 8] = [(1.0, -3.0), (-1.0, 3.0), (5.0, 1.0), (-3.0, -5.0), (-5.0, 5.0), (-7.0, -1.0), (3.0, 7.0), (7.0, -7.0)];

/// How often the number at each place can be squared and `c` added before it is gone, in fractions of a time. Without a
/// `c` it starts at 0 and what is added is the place itself.
fn rounds(at: &[(f64, f64)], c: Option<(f64, f64)>, most: u32) -> Vec<f32> {
    #[cfg(target_arch = "x86_64")]
    if std::is_x86_feature_detected!("avx2") {
        #[target_feature(enable = "avx2")]
        unsafe fn wide(at: &[(f64, f64)], c: Option<(f64, f64)>, most: u32) -> Vec<f32> {
            counted(at, c, most)
        }
        // SAFETY: this processor has what it was compiled for.
        return unsafe { wide(at, c, most) };
    }
    counted(at, c, most)
}

#[inline(always)]
fn counted(at: &[(f64, f64)], c: Option<(f64, f64)>, most: u32) -> Vec<f32> {
    // So many are on their way side by side, and so many rounds go by without a look at them.
    const SIDE: usize = 16;
    const BLIND: u32 = 8;
    const NOBODY: usize = usize::MAX;
    let most = most.next_multiple_of(BLIND) as f64;
    let mut to = vec![most as f32; at.len()];
    let (mut x, mut y, mut cx, mut cy) = ([0.0f64; SIDE], [0.0f64; SIDE], [0.0f64; SIDE], [0.0f64; SIDE]);
    let (mut who, mut done, mut ends) = ([NOBODY; SIDE], [0.0f64; SIDE], [true; SIDE]);
    // What is in the middle of the set never goes away and needs no counting.
    let mut waiting = (0..at.len()).filter(|i| c.is_some() || !inside(at[*i]));
    let one = 1.0 / (GONE as f32).ln();
    loop {
        // Who is through makes room for the next.
        for i in (0..SIDE).filter(|i| ends[*i]) {
            who[i] = waiting.next().unwrap_or(NOBODY);
            let place = at.get(who[i]).copied().unwrap_or_default();
            ((x[i], y[i]), (cx[i], cy[i])) = c.map_or(((0.0, 0.0), place), |c| (place, c));
            // An empty seat stays where it is, at 0.
            if who[i] == NOBODY {
                (x[i], y[i], cx[i], cy[i]) = (0.0, 0.0, 0.0, 0.0);
            }
            done[i] = if who[i] == NOBODY { f64::NEG_INFINITY } else { 0.0 };
        }
        if who.iter().all(|w| *w == NOBODY) {
            return to;
        }
        let before = (x, y);
        for _ in 0..BLIND {
            for i in 0..SIDE {
                (x[i], y[i]) = (x[i] * x[i] - y[i] * y[i] + cx[i], 2.0 * x[i] * y[i] + cy[i]);
            }
        }
        for i in 0..SIDE {
            done[i] += BLIND as f64;
            // What has gone too far to be a number at all counts as well.
            let there = x[i] * x[i] + y[i] * y[i] < GONE;
            ends[i] = !(there & (done[i] < most));
        }
        if !ends.contains(&true) {
            continue;
        }
        for i in (0..SIDE).filter(|i| ends[*i]) {
            if x[i] * x[i] + y[i] * y[i] < GONE {
                continue;
            }
            // Gone in one of these rounds: in which?
            let (mut a, mut b, mut n) = (before.0[i], before.1[i], done[i] - BLIND as f64);
            while a * a + b * b < GONE {
                (a, b, n) = (a * a - b * b + cx[i], 2.0 * a * b + cy[i], n + 1.0);
            }
            to[who[i]] = (n as f32 - (((a * a + b * b) as f32).ln() * one).log2()).max(0.0);
        }
    }
}

/// In the two largest parts of the set nothing ever goes away; that can be said at once.
fn inside(c: (f64, f64)) -> bool {
    let (x, yy) = (c.0 - 0.25, c.1 * c.1);
    let q = x * x + yy;
    q * (q + x) <= 0.25 * yy || (c.0 + 1.0).powi(2) + yy <= 0.0625
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effect::{tests::{busy, doc, run}, Effect};

    fn empty(w: u32, h: u32) -> crate::document::Document {
        doc(w, h, |_, _| [0; 4])
    }

    #[test]
    fn clouds() {
        let set = |scale, seed, colors, lay| Effect::Clouds { scale, roughness: 0.5, seed, colors, lay };
        let grey = [[0, 0, 0, 255], [255; 4]];
        let d = empty(400, 300);
        let to = run(&d, &set(250.0, 1, grey, None)).to_pixels();
        assert!(to.iter().all(|p| p[0] == p[1] && p[3] == 255));
        assert!(to.iter().any(|p| p[0] < 90) && to.iter().any(|p| p[0] > 165));
        assert!(to.chunks(400).all(|r| r.windows(2).all(|p| p[0][0].abs_diff(p[1][0]) < 25)));
        assert!(to != run(&d, &set(250.0, 2, grey, None)).to_pixels() && to == run(&d, &set(250.0, 1, grey, None)).to_pixels());
        // The smaller, the more there is of it.
        let turns = |v: &[Px]| v.chunks(400).map(|r| r.windows(2).filter(|p| (p[0][0] < 128) != (p[1][0] < 128)).count()).sum::<usize>();
        assert!(turns(&run(&d, &set(20.0, 1, grey, None)).to_pixels()) > 3 * turns(&to));
        // Over what is there; one of the colors see-through: only the other one shows.
        let d = doc(50, 50, |_, _| [10, 200, 30, 255]);
        let to = run(&d, &set(50.0, 1, [[10, 200, 30, 255], [0, 0, 0, 0]], Some(BlendMode::Normal)));
        assert!(to.to_pixels().iter().all(|p| p[0].abs_diff(10) < 2 && p[1].abs_diff(200) < 2 && p[3] == 255));
        let to = run(&d, &set(50.0, 1, [[255, 0, 0, 255], [0, 0, 0, 0]], None)).to_pixels();
        assert!(to.iter().all(|p| p[0] == 255 && p[1] == 0) && to.iter().any(|p| p[3] < 110) && to.iter().any(|p| p[3] > 145));
    }

    #[test]
    fn turbulence() {
        let set = |sum, seed| Effect::Turbulence { octaves: 4, period: 60.0, sum, seed, lay: None };
        let d = empty(400, 300);
        let mean = |v: &[Px], k: usize| v.iter().map(|p| p[k] as f64).sum::<f64>() / v.len() as f64;
        let (a, b) = (run(&d, &set(false, 1)).to_pixels(), run(&d, &set(true, 1)).to_pixels());
        // Each channel goes its own way; with Fractal Sum they lie about the middle.
        assert!(a != run(&d, &set(false, 2)).to_pixels());
        assert!((0..4).all(|k| (40.0..130.0).contains(&mean(&a, k))), "{:?}", [0, 1, 2, 3].map(|k| mean(&a, k)));
        assert!((0..4).all(|k| (110.0..146.0).contains(&mean(&b, k))), "{:?}", [0, 1, 2, 3].map(|k| mean(&b, k)));
        let same = b.iter().map(|p| (p[0] as f64 - 128.0) * (p[1] as f64 - 128.0)).sum::<f64>() / b.iter().map(|p| (p[0] as f64 - 128.0).powi(2)).sum::<f64>();
        assert!(same.abs() < 0.4, "{same}");
    }

    #[test]
    fn fractals() {
        let set = |kind, zoom, angle, lay| Effect::Fractal { kind, factor: 5.0, zoom, angle, lay };
        let d = empty(301, 201);
        let of = |invert| Fractal::Mandelbrot { invert };
        // All of the set fits, white; turned, its tail points another way. 0, 0 is inside, at -0.7 - 0.29i in the middle.
        let at = |r: &Raster, x: f64, y: f64| r.get((150.5 + (x + 0.7) * 67.0) as i32, (100.5 + (y + 0.29) * 67.0) as i32);
        let to = run(&d, &set(of(false), 0.0, 0.0, None));
        assert_eq!([(0.0, 0.0), (-1.0, 0.0)].map(|(x, y)| at(&to, x, y)), [[255; 4]; 2]);
        assert!(at(&to, 0.5, 0.5)[3] < 140);
        let to = run(&d, &set(of(true), 0.0, 0.0, None));
        assert_eq!(at(&to, 0.0, 0.0), [0, 0, 0, 255]);
        let (a, b) = (run(&d, &set(Fractal::Julia, 1.0, 0.0, None)), run(&d, &set(Fractal::Julia, 1.0, 90.0, None)));
        assert!((0..80).all(|i| a.get(150 + i, 100 + i / 3)[0].abs_diff(b.get(150 + i / 3, 100 - i)[0]) < 90));
        // It has a center it is the same round: half a turn changes nothing.
        let b = run(&d, &set(Fractal::Julia, 1.0, 180.0, None));
        assert!(a.to_pixels().iter().zip(b.to_pixels()).filter(|(a, b)| (0..4).any(|k| a[k].abs_diff(b[k]) > 3)).count() < 60);
        // Over what is there.
        let d = busy(301, 201);
        assert!(run(&d, &set(of(false), 10.0, 0.0, Some(BlendMode::Multiply))).changed_from(&d.layer().px) == d.bounds());
    }
}
