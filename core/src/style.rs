//! Stylize: what edges there are in a picture, as drawings, stamps and prints show them.

use crate::{
    adjust::Subject,
    blur::{self, Rows},
    effect::{byte, straight, towards, Stop},
    geom::{pt, Rect},
    light::{Light, V4},
    rank,
    raster::Raster,
    smear::{Edge, Wide},
    Px,
};

/// What a print is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dot {
    Dots,
    Squares,
    Diamonds,
    Lines,
}

impl Dot {
    pub const ALL: [Dot; 4] = [Dot::Dots, Dot::Squares, Dot::Diamonds, Dot::Lines];

    pub fn label(self) -> &'static str {
        match self {
            Dot::Dots => "Dots",
            Dot::Squares => "Squares",
            Dot::Diamonds => "Diamonds",
            Dot::Lines => "Lines",
        }
    }

    /// How far a place is from the middle. All that is nearer than the dot's size belongs to it.
    #[inline(always)]
    fn far(self, x: f32, y: f32) -> f32 {
        match self {
            Dot::Dots => (x * x + y * y).sqrt(),
            // Upright, though the grid of black lies at 45 degrees.
            Dot::Squares => (x.abs() + y.abs()) * std::f32::consts::FRAC_1_SQRT_2,
            Dot::Diamonds => x.abs().max(y.abs()),
            Dot::Lines => y.abs(),
        }
    }

    /// How large it is to cover so much of its square, where the ones next to it help.
    fn size(self, covered: f64) -> f64 {
        let covered = covered.clamp(0.0, 1.0);
        match self {
            Dot::Diamonds => covered.sqrt() / 2.0,
            Dot::Lines => covered / 2.0,
            Dot::Squares => std::f64::consts::FRAC_1_SQRT_2 * if covered < 0.5 { (covered / 2.0).sqrt() } else { 1.0 - ((1.0 - covered) / 2.0).sqrt() },
            Dot::Dots => {
                // Past the half of the square it runs out of it on four sides.
                let covers = |r: f64| {
                    let over = if r > 0.5 { 4.0 * (r * r * (0.5 / r).acos() - 0.5 * (r * r - 0.25).sqrt()) } else { 0.0 };
                    std::f64::consts::PI * r * r - over
                };
                let (mut lo, mut hi) = (0.0, std::f64::consts::FRAC_1_SQRT_2);
                for _ in 0..30 {
                    let mid = (lo + hi) / 2.0;
                    if covers(mid) < covered { lo = mid } else { hi = mid }
                }
                hi
            }
        }
    }
}

/// `black` says how much of what the three colors have in common is printed in black instead.
#[derive(Clone, Debug, PartialEq)]
pub struct Halftone {
    pub pattern: Dot,
    pub mono: bool,
    pub size: f32,
    pub angle: f32,
    pub black: f32,
    pub softness: f32,
}

/// The pixels of `area`. Past the picture's edge the last ones go on.
pub(crate) fn near(px: &Raster, area: Rect) -> Vec<Px> {
    let whole = px.bounds();
    let w = area.w() as usize;
    let mut v = vec![[0u8; 4]; w * area.h() as usize];
    for (y, row) in (area.y0..).zip(v.chunks_mut(w)) {
        px.read_row(area.x0, y.clamp(0, whole.y1 - 1), row);
        let (left, right) = ((-area.x0).clamp(0, w as i32 - 1) as usize, (whole.x1 - 1 - area.x0).clamp(0, w as i32 - 1) as usize);
        let (first, last) = (row[left], row[right]);
        row[..left].fill(first);
        row[right + 1..].fill(last);
    }
    v
}

/// The eight round a pixel: across, down, and how much each counts towards an angle.
fn round_about(angle: f32) -> [(i32, i32, f32); 8] {
    let d = towards(angle);
    [(1, 0), (1, -1), (0, -1), (-1, -1), (-1, 0), (-1, 1), (0, 1), (1, 1)].map(|(x, y)| {
        let long = (x as f64).hypot(y as f64);
        (x, y, ((x as f64 * d.x + y as f64 * d.y) / long) as f32)
    })
}

impl Subject {
    /// For every pixel `f` of what it is and of how much brighter it gets round it towards the angle.
    /// What can't be seen round it counts as if it were the same.
    fn rise(&self, stop: &Stop, angle: f32, f: impl Fn(Px, [f32; 3]) -> Px + Sync) -> Raster {
        let eight = round_about(angle);
        self.tiles_held(stop, |r| {
            let w = r.w() as usize + 2;
            let v = near(&self.px, r.grow(1));
            let steps = eight.map(|(x, y, k)| ((y * w as i32 + x) as isize, k));
            let mut out = Vec::with_capacity((r.w() * r.h()) as usize);
            for at in (1..=r.h() as usize).flat_map(|y| (1..w - 1).map(move |x| y * w + x)) {
                let here = v[at];
                if here[3] == 0 {
                    out.push(here);
                    continue;
                }
                let mut sum = [0.0f32; 3];
                for (d, k) in steps {
                    let q = v[(at as isize + d) as usize];
                    let k = k * q[3] as f32 * (1.0 / 255.0);
                    (0..3).for_each(|c| sum[c] += k * (q[c] as f32 - here[c] as f32));
                }
                out.push(f(here, sum));
            }
            out
        })
    }

    pub(crate) fn emboss(&self, stop: &Stop, angle: f32) -> Raster {
        self.rise(stop, angle, |p, d| {
            let v = byte((128.0 - (0.299 * d[0] + 0.587 * d[1] + 0.114 * d[2])).clamp(0.0, 255.0));
            [v, v, v, p[3]]
        })
    }

    pub(crate) fn relief(&self, stop: &Stop, angle: f32) -> Raster {
        self.rise(stop, angle, |p, d| {
            let one = |k: usize| byte((p[k] as f32 - d[k]).clamp(0.0, 255.0));
            [one(0), one(1), one(2), p[3]]
        })
    }

    /// The manual's picture is of an older effect: how strong it is and how the blurring goes is my choice.
    pub(crate) fn edges(&self, stop: &Stop, strength: f32, blurring: f32, prewitt: bool, overlay: bool) -> Raster {
        let sigma = blurring / 3.0;
        let far = if sigma > 0.0 { blur::gauss_margin(sigma) } else { 0 };
        // At half the strength an edge from black to white is as bright as can be.
        let (middle, k) = if prewitt { (1.0, 2.0 * strength / 3.0) } else { (2.0, strength / 2.0) };
        let light = Light::plain();
        self.by_tiles(stop, 2, overlay, |r| {
            let a = r.grow(far + 1);
            let w = a.w() as usize;
            let mut v = Rows::new(near(&self.px, a).into_iter().map(|p| light.load(p)).collect::<Vec<V4>>(), w, false);
            if sigma > 0.0 {
                v.gauss(sigma);
            }
            let mut out = self.part(r);
            for (y, row) in (far as usize + 1..).zip(out.chunks_mut(r.w() as usize)) {
                let lines = [y - 1, y, y + 1].map(|y| &v.v[y * w + far as usize..][..row.len() + 2]);
                for (x, p) in row.iter_mut().enumerate() {
                    if overlay && p[3] == 0 {
                        continue;
                    }
                    let [a, b, c] = lines.map(|l| [l[x], l[x + 1], l[x + 2]]);
                    let dx = a[2] - a[0] + (b[2] - b[0]) * middle + c[2] - c[0];
                    let dy = c[0] - a[0] + (c[1] - a[1]) * middle + c[2] - a[2];
                    let one = |i: usize, under: u8| byte((under as f32 + 255.0 * k * (dx.0[i] * dx.0[i] + dy.0[i] * dy.0[i]).sqrt()).min(255.0));
                    *p = if overlay { [one(0, p[0]), one(1, p[1]), one(2, p[2]), p[3]] } else { [one(0, 0), one(1, 0), one(2, 0), 255] };
                }
            }
            out
        })
    }

    /// White, less what lies between a dark and a bright one of those round it.
    pub(crate) fn outline(&self, stop: &Stop, thickness: i32, intensity: f32) -> Raster {
        let radius = thickness.max(1);
        let all: i32 = (-radius..=radius).map(|d| 2 * (((radius * radius + radius - d * d) as f64).sqrt() as i32) + 1).sum();
        let share = |p: f32| ((all as f32 * p).floor() - 1.0).max(0.0) / (all - 1) as f32;
        let half = intensity.clamp(0.0, 100.0) / 200.0;
        self.tiles_held(stop, |r| {
            let low = rank::percentile(&self.px, r, radius, share(0.5 - half), false);
            let mut high = rank::percentile(&self.px, r, radius, share(0.5 + half), false);
            for ((h, l), p) in high.iter_mut().zip(low).zip(self.part(r)) {
                *h = if p[3] == 0 { p } else { [255 - (h[0] - l[0]), 255 - (h[1] - l[1]), 255 - (h[2] - l[2]), p[3]] };
            }
            high
        })
    }

    /// The largest or the smallest round it, each channel by itself.
    pub(crate) fn morphology(&self, stop: &Stop, width: i32, height: i32, erode: bool) -> Raster {
        self.tiles(stop, |r| {
            let mut v = if erode { rank::extreme::<false>(&self.px, r, width, height) } else { rank::extreme::<true>(&self.px, r, width, height) };
            v.iter_mut().for_each(|p| *p = straight(*p));
            v
        })
    }

    /// As a print: every square of a turned grid has one dot of each ink, which covers as much
    /// of it as the picture is dark at its middle, in real light.
    /// Only Dots and Monochrome are in the manual; the other patterns and the inks are my choice.
    pub(crate) fn halftone(&self, stop: &Stop, h: &Halftone) -> Raster {
        const FINE: usize = 1024;
        let light = Light::real();
        let c = self.center((0.0, 0.0));
        let size = h.size.max(1.0);
        // An edge is one pixel wide, or up to a whole square.
        let soft = 1.0 + h.softness / 100.0 * size;
        let lines = h.pattern == Dot::Lines;
        // Round dots never quite close up where four of them meet, which is what makes the dark parts of
        // a print glitter. Measured: 0.67 of a square, where 0.71 would.
        let round = h.pattern == Dot::Dots;
        let largest = if round { 0.67 } else { 1.0 };
        // Where two meet, what each covers of a pixel adds up; but not with round ones that have a hard edge.
        let adds = if round { 1.0 - 1.0 / soft } else { 1.0 };
        let sizes: Vec<f32> = (0..=FINE)
            .map(|i| {
                // A soft edge has more of its ink outside than inside. As much smaller, the dot needs as
                // much ink as with a hard edge; one smaller than its edge only gets fainter.
                let q = h.pattern.size(i as f64 / FINE as f64).min(largest) as f32 * size / soft;
                soft * match lines {
                    true if q < 0.5 => (2.0 * q).sqrt() - 0.5,
                    true => q,
                    false if 3.0 * q * q < 1.0 => (3.0 * q * q).cbrt() - 0.5,
                    false => (q * q - 1.0 / 12.0).sqrt(),
                }
            })
            .collect();
        let black = h.black.clamp(0.0, 100.0) / 100.0;
        // Each ink lies another way, as printers do it, or they would make a pattern of their own.
        let turns: &[f32] = if h.mono { &[45.0] } else { &[15.0, 75.0, 0.0, 45.0] };
        let from = Wide::read(&self.px, self.area.grow(3 * size as i32 + 2), &light, Edge::Clamp);
        let ink = |x: f64, y: f64| -> [f32; 4] {
            let v = from.look(x, y);
            if v.0[3] <= 0.0 {
                return [0.0; 4];
            }
            let [r, g, b] = [0, 1, 2].map(|i| (1.0 - v.0[i] / v.0[3]).clamp(0.0, 1.0));
            if h.mono {
                return [0.2126 * r + 0.7152 * g + 0.0722 * b; 4];
            }
            let k = r.min(g).min(b) * black;
            if k >= 1.0 {
                return [0.0, 0.0, 0.0, 1.0];
            }
            let one = |v: f32| (v - k) / (1.0 - k);
            [one(r), one(g), one(b), k]
        };
        self.tiles_held(stop, |r| {
            let (w, n) = (r.w() as usize, (r.w() * r.h()) as usize);
            // How much of each pixel each ink leaves free.
            let mut free = vec![[1.0f32; 4]; n];
            for (i, turn) in turns.iter().enumerate() {
                let d = towards(h.angle + turn);
                // Every ink has a dot right in the middle of the picture.
                let to_grid = |x: f64, y: f64| ((x * d.x + y * d.y) / size as f64 + 0.5, (y * d.x - x * d.y) / size as f64 + 0.5);
                let on_picture = |s: f64, t: f64| (((s - 0.5) * d.x - (t - 0.5) * d.y) * size as f64 + c.x, ((s - 0.5) * d.y + (t - 0.5) * d.x) * size as f64 + c.y);
                let corners = [(r.x0, r.y0), (r.x1, r.y0), (r.x0, r.y1), (r.x1, r.y1)].map(|(x, y)| to_grid(x as f64 - c.x, y as f64 - c.y));
                let cells = Rect::around(corners.map(|(s, t)| pt(s, t))).grow(2);
                let wide = cells.w() as usize;
                let dot = |s: f64, t: f64| {
                    let (x, y) = on_picture(s, t);
                    sizes[(ink(x, y)[i] * FINE as f32 + 0.5) as usize]
                };
                let covers = |size: f32, far: f32| ((size - far) / soft + 0.5).clamp(0.0, 1.0);
                let dots: Vec<f32> = if lines { vec![] } else { (cells.y0..cells.y1).flat_map(|y| (cells.x0..cells.x1).map(move |x| (x, y))).map(|(x, y)| dot(x as f64 + 0.5, y as f64 + 0.5)).collect() };
                for (y, row) in (r.y0..).zip(free.chunks_mut(w)) {
                    for (x, f) in (r.x0..).zip(row) {
                        let (s, t) = to_grid(x as f64 + 0.5 - c.x, y as f64 + 0.5 - c.y);
                        let (cx, cy) = (s.floor(), t.floor());
                        let (fx, fy) = (((s - cx) as f32 - 0.5) * size, ((t - cy) as f32 - 0.5) * size);
                        let (mut all, mut most) = (0.0f32, 0.0f32);
                        if lines {
                            for j in -1..=1 {
                                all += covers(dot(s, cy + j as f64 + 0.5), (fy - j as f32 * size).abs());
                            }
                        } else {
                            let at = (cy as i32 - cells.y0) as usize * wide + (cx as i32 - cells.x0) as usize;
                            for j in -1i32..=1 {
                                for i in -1i32..=1 {
                                    let dot = dots[(at as i32 + j * wide as i32 + i) as usize];
                                    let one = covers(dot, h.pattern.far(fx - i as f32 * size, fy - j as f32 * size));
                                    (all, most) = (all + one, most.max(one));
                                }
                            }
                        }
                        let all = if lines { all } else { most + adds * (all - most) };
                        f[i] = 1.0 - all.min(1.0);
                    }
                }
            }
            let mut out = self.part(r);
            for (p, f) in out.iter_mut().zip(free).filter(|(p, _)| p[3] > 0) {
                let one = |v: f32| light.byte(v);
                *p = if h.mono {
                    let v = one(f[0]);
                    [v, v, v, p[3]]
                } else {
                    [one(f[0] * f[3]), one(f[1] * f[3]), one(f[2] * f[3]), p[3]]
                };
            }
            out
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effect::{tests::{busy, doc, run}, Effect};

    #[test]
    fn rising_and_falling() {
        let d = doc(40, 40, |x, _| if x < 20 { [100, 100, 100, 255] } else { [120, 150, 100, 255] });
        // Brighter towards the angle: darker there, as the manual says.
        let to = run(&d, &Effect::Emboss(0.0));
        assert_eq!((to.get(5, 5), to.get(30, 5)), ([128, 128, 128, 255], [128, 128, 128, 255]));
        assert!(to.get(19, 5)[0] < 60 && to.get(19, 5) == to.get(20, 5));
        assert_eq!(run(&d, &Effect::Emboss(90.0)).get(19, 5), [128, 128, 128, 255]);
        assert!(run(&d, &Effect::Emboss(180.0)).get(19, 5)[0] > 190);
        let to = run(&d, &Effect::Relief(0.0));
        assert_eq!((to.get(5, 5), to.get(19, 5), to.get(20, 5)), ([100, 100, 100, 255], [52, 0, 100, 255], [72, 29, 100, 255]));
        // A picture's edge and what is see-through are no edges.
        let d = doc(40, 40, |x, _| if x < 20 { [100, 100, 100, 255] } else { [0; 4] });
        assert!(run(&d, &Effect::Emboss(0.0)).to_pixels().iter().all(|p| *p == [128, 128, 128, 255] || *p == [0; 4]));
    }

    #[test]
    fn edges() {
        let d = doc(40, 40, |x, _| if x < 20 { [0, 0, 0, 255] } else { [255, 128, 0, 255] });
        for prewitt in [false, true] {
            let to = run(&d, &Effect::EdgeDetect { strength: 0.5, blurring: 0.0, prewitt, overlay: false });
            assert_eq!([0, 18, 19, 20, 21, 39].map(|x| to.get(x, 0)), [[0, 0, 0, 255], [0, 0, 0, 255], [255, 128, 0, 255], [255, 128, 0, 255], [0, 0, 0, 255], [0, 0, 0, 255]]);
            let to = run(&d, &Effect::EdgeDetect { strength: 0.25, blurring: 0.0, prewitt, overlay: true });
            assert_eq!([0, 19, 20, 39].map(|x| to.get(x, 9)), [[0, 0, 0, 255], [128, 64, 0, 255], [255, 192, 0, 255], [255, 128, 0, 255]]);
            // Softened, they are wider and weaker.
            let to = run(&d, &Effect::EdgeDetect { strength: 0.5, blurring: 6.0, prewitt, overlay: false });
            assert!(to.get(17, 9)[0] > 40 && to.get(19, 9)[0] < 130);
        }
    }

    #[test]
    fn largest_and_smallest() {
        let d = busy(150, 140);
        let px = &d.layer().px;
        for (w, h) in [(1, 2), (5, 5), (4, 9), (100, 1), (33, 64)] {
            for erode in [false, true] {
                let to = run(&d, &Effect::Morphology { width: w, height: h, erode });
                for (x, y) in (0..150).step_by(13).flat_map(|x| (0..140).step_by(11).map(move |y| (x, y))) {
                    let near = (y - h / 2..y - h / 2 + h).flat_map(|j| (x - w / 2..x - w / 2 + w).map(move |i| (i, j))).filter(|(i, j)| px.bounds().contains(*i, *j)).map(|(i, j)| px.get(i, j)[3]);
                    let want = if erode { near.min() } else { near.max() };
                    assert_eq!(Some(to.get(x, y)[3]), want, "{w} x {h} {erode} at {x}, {y}");
                }
            }
        }
        let d = doc(20, 20, |x, y| if x == 10 && y == 10 { [200, 100, 0, 255] } else { [50, 50, 50, 255] });
        let to = run(&d, &Effect::Morphology { width: 5, height: 3, erode: false });
        assert_eq!([(8, 9), (12, 11), (7, 10), (10, 12)].map(|(x, y)| to.get(x, y)), [[200, 100, 50, 255], [200, 100, 50, 255], [50, 50, 50, 255], [50, 50, 50, 255]]);
    }

    #[test]
    fn outlines() {
        let d = doc(60, 60, |x, _| if x < 30 { [0, 100, 0, 255] } else { [200, 100, 0, 255] });
        let to = run(&d, &Effect::Outline { thickness: 3, intensity: 50.0 });
        assert_eq!((to.get(5, 30), to.get(55, 30), to.get(29, 30), to.get(30, 30)), ([255; 4], [255; 4], [55, 255, 255, 255], [55, 255, 255, 255]));
        // With all of it the line is as wide as the circle; with nothing of it there is none.
        let to = run(&d, &Effect::Outline { thickness: 3, intensity: 100.0 });
        assert_eq!([26, 27, 32, 33].map(|x| to.get(x, 30)[0]), [255, 55, 55, 255]);
        assert!(run(&d, &Effect::Outline { thickness: 3, intensity: 0.0 }).to_pixels().iter().all(|p| *p == [255; 4]));
    }

    /// From a step back a print is as bright as the picture.
    #[test]
    fn prints() {
        let light = Light::real();
        let set = |pattern, mono, size, black, softness| Effect::Halftone(Halftone { pattern, mono, size, angle: 10.0, black, softness });
        let mean = |r: &Raster| {
            let v = r.to_pixels();
            [0, 1, 2].map(|k| v.iter().map(|p| light.one(p[k])).sum::<f32>() / v.len() as f32)
        };
        for v in [0u8, 60, 130, 190, 230, 255] {
            let d = doc(300, 300, |_, _| [v, v, v, 255]);
            for (pattern, size) in Dot::ALL.into_iter().flat_map(|p| [(p, 6.0), (p, 30.0)]) {
                let to = run(&d, &set(pattern, true, size, 0.0, 0.0));
                let (a, b) = (mean(&to)[1], light.one(v));
                assert!((a - b).abs() < 0.05, "{pattern:?} {size} {v}: {a} {b}");
                assert!(to.to_pixels().iter().all(|p| p[0] == p[1] && p[1] == p[2] && p[3] == 255));
            }
        }
        // Each ink by itself; with all the black there can be, a grey needs no other.
        let d = doc(300, 300, |_, _| [230, 120, 40, 255]);
        let m = mean(&run(&d, &set(Dot::Dots, false, 8.0, 0.0, 0.0)));
        assert!([230u8, 120, 40].iter().zip(m).all(|(v, m)| (light.one(*v) - m).abs() < 0.05), "{m:?}");
        let grey = doc(100, 100, |_, _| [130, 130, 130, 255]);
        assert!(run(&grey, &set(Dot::Dots, false, 8.0, 100.0, 0.0)).to_pixels().iter().all(|p| p[0] == p[1] && p[1] == p[2]));
        assert!(run(&grey, &set(Dot::Dots, false, 8.0, 0.0, 0.0)).to_pixels().iter().any(|p| p[0] != p[1]));
        // Soft edges leave less that is black or white, but as much ink, nearly: dark ones run into one another.
        for v in [130u8, 190, 240] {
            let d = doc(300, 300, |_, _| [v, v, v, 255]);
            let of = |pattern, s| {
                let to = run(&d, &set(pattern, true, 12.0, 0.0, s));
                (to.to_pixels().iter().filter(|p| p[0] == 0 || p[0] == 255).count(), mean(&to)[0])
            };
            for p in Dot::ALL {
                let (hard, half, soft) = (of(p, 0.0), of(p, 50.0), of(p, 100.0));
                assert!(hard.0 > half.0 && hard.0 > soft.0, "{p:?} {v} {hard:?} {half:?} {soft:?}");
                assert!((hard.1 - soft.1).abs() < 0.1 && (hard.1 - half.1).abs() < 0.06, "{p:?} {v} {hard:?} {half:?} {soft:?}");
            }
        }
    }

    #[test]
    fn how_much_a_dot_covers() {
        for p in Dot::ALL {
            for i in 0..=20 {
                let want = i as f64 / 20.0;
                let size = p.size(want) as f32;
                let n = 400;
                let hit = (0..n * n).filter(|i| p.far((i % n) as f32 / n as f32 - 0.49875, (i / n) as f32 / n as f32 - 0.49875) <= size).count();
                assert!((hit as f64 / (n * n) as f64 - want).abs() < 0.01, "{p:?} {want}");
            }
        }
    }
}
