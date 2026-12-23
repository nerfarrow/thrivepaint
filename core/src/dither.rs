//! Color: the same picture with fewer colors, by a pattern or by handing on what each pixel is off.

use crate::{
    adjust::Subject,
    effect::{byte, Stop},
    geom::Rect,
    light::Light,
    noise,
    raster::{Raster, TILE},
    Px,
};
use rayon::prelude::*;
use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashSet},
    sync::LazyLock,
};

/// In which order the pixels of a pattern turn from dark to bright.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Matrix {
    Bayer(u8),
    Spiral(u8),
    DualSpiral(u8),
    BlueNoise,
    WhiteNoise,
}

impl Matrix {
    pub const ALL: [Matrix; 10] = [
        Matrix::Bayer(2),
        Matrix::Bayer(4),
        Matrix::Bayer(8),
        Matrix::Bayer(16),
        Matrix::Spiral(4),
        Matrix::Spiral(8),
        Matrix::DualSpiral(4),
        Matrix::DualSpiral(8),
        Matrix::BlueNoise,
        Matrix::WhiteNoise,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Matrix::Bayer(2) => "Bayer 2x2",
            Matrix::Bayer(4) => "Bayer 4x4",
            Matrix::Bayer(8) => "Bayer 8x8",
            Matrix::Bayer(_) => "Bayer 16x16",
            Matrix::Spiral(4) => "Spiral 4x4",
            Matrix::Spiral(_) => "Spiral 8x8",
            Matrix::DualSpiral(4) => "Dual Spiral 4x4",
            Matrix::DualSpiral(_) => "Dual Spiral 8x8",
            Matrix::BlueNoise => "Blue Noise 64x64",
            Matrix::WhiteNoise => "White Noise",
        }
    }

    /// Whether it goes by chance.
    pub fn by_chance(self) -> bool {
        matches!(self, Matrix::BlueNoise | Matrix::WhiteNoise)
    }

    /// How wide it is, and how many of its pixels come before each of them. Nothing for white noise.
    fn order(self) -> (usize, Vec<u16>) {
        match self {
            Matrix::Bayer(n) => (n as usize, (0..n as usize * n as usize).map(|i| bayer(i % n as usize, i / n as usize, n as usize)).collect()),
            Matrix::Spiral(n) => (n as usize, spiral(n as usize)),
            Matrix::DualSpiral(n) => {
                // Two that grow, across from each other, and between them two that fill up from outside.
                let (n, half) = (n as usize, n as usize / 2);
                let one = spiral(half);
                let all = (n * n) as u16;
                (n, (0..n * n).map(|i| (i % n, i / n)).map(|(x, y)| (one[y % half * half + x % half], x / half, y / half)).map(|(s, i, j)| if i == j { 2 * s + i as u16 } else { all - 1 - 2 * s - i as u16 }).collect())
            }
            Matrix::BlueNoise => (BLUE, BLUE_NOISE.clone()),
            Matrix::WhiteNoise => (0, vec![]),
        }
    }
}

/// Bryce Bayer's (1973), larger ones made of smaller ones. Which way round it lies was read off the blog's picture.
fn bayer(x: usize, y: usize, n: usize) -> u16 {
    if n < 2 {
        return 0;
    }
    let half = n / 2;
    4 * bayer(x % half, y % half, half) + [[3, 1], [0, 2]][y / half][x / half]
}

/// From the middle round and round outwards.
fn spiral(n: usize) -> Vec<u16> {
    let mut v = vec![0; n * n];
    let (mut x, mut y) = ((n as i32 - 1) / 2, (n as i32 - 1) / 2);
    let (mut dx, mut dy) = (1, 0);
    let (mut count, mut long) = (0, 1);
    while count < n * n {
        for _ in 0..2 {
            for _ in 0..long {
                if (0..n as i32).contains(&x) && (0..n as i32).contains(&y) {
                    v[y as usize * n + x as usize] = count as u16;
                    count += 1;
                }
                (x, y) = (x + dx, y + dy);
            }
            (dx, dy) = (-dy, dx);
        }
        long += 1;
    }
    v
}

const BLUE: usize = 64;

/// Dots as evenly spread as can be without any order, at every brightness: Robert Ulichney's
/// void-and-cluster way (1993).
static BLUE_NOISE: LazyLock<Vec<u16>> = LazyLock::new(|| {
    const N: usize = BLUE * BLUE;
    let bell: Vec<f32> = (0..N)
        .map(|i| {
            let near = |v: usize| v.min(BLUE - v) as f32;
            (-(near(i % BLUE).powi(2) + near(i / BLUE).powi(2)) / (2.0 * 1.5 * 1.5)).exp()
        })
        .collect();
    let add = |sum: &mut [f32], at: usize, k: f32| {
        let (x, y) = (at % BLUE, at / BLUE);
        for (j, row) in sum.chunks_exact_mut(BLUE).enumerate() {
            let bell = &bell[(j + BLUE - y) % BLUE * BLUE..][..BLUE];
            let (a, b) = row.split_at_mut(x);
            a.iter_mut().zip(&bell[BLUE - x..]).for_each(|(s, b)| *s += k * b);
            b.iter_mut().zip(bell).for_each(|(s, b)| *s += k * b);
        }
    };
    // The place that has the most round it, or the least, among those that are on or off.
    let find = |sum: &[f32], on: &[bool], want: bool| {
        let sign = if want { 1.0 } else { -1.0 };
        (0..N).filter(|i| on[*i] == want).max_by(|a, b| (sign * sum[*a]).total_cmp(&(sign * sum[*b]))).expect("some left")
    };
    let mut on = vec![false; N];
    let mut sum = vec![0.0f32; N];
    let mut h = 1;
    let first = N / 10;
    for _ in 0..first {
        h = noise::scatter(h);
        let at = (0..N).map(|i| (h as usize + i) % N).find(|i| !on[*i]).expect("some left");
        on[at] = true;
        add(&mut sum, at, 1.0);
    }
    // From where they are thick to where there are none, until they would only go back.
    for _ in 0..N {
        let thick = find(&sum, &on, true);
        on[thick] = false;
        add(&mut sum, thick, -1.0);
        let gap = find(&sum, &on, false);
        on[gap] = true;
        add(&mut sum, gap, 1.0);
        if gap == thick {
            break;
        }
    }
    let mut order = vec![0u16; N];
    let (start, kept) = (on.clone(), sum.clone());
    for rank in (0..first).rev() {
        let at = find(&sum, &on, true);
        on[at] = false;
        add(&mut sum, at, -1.0);
        order[at] = rank as u16;
    }
    (on, sum) = (start, kept);
    for rank in first..N {
        let at = find(&sum, &on, false);
        on[at] = true;
        add(&mut sum, at, 1.0);
        order[at] = rank as u16;
    }
    order
});

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reduce {
    Octree,
    MedianCut,
}

impl Reduce {
    pub const ALL: [Reduce; 2] = [Reduce::Octree, Reduce::MedianCut];

    pub fn label(self) -> &'static str {
        match self {
            Reduce::Octree => "Octree",
            Reduce::MedianCut => "Median Cut",
        }
    }
}

/// How finely colors are told apart when they are counted: this many bits of each channel.
const BITS: usize = 6;

/// How many there are of a color, and their light.
#[derive(Clone, Copy, Debug, Default)]
struct Many {
    n: u64,
    light: [f64; 3],
}

impl Many {
    fn add(&mut self, o: &Many) {
        self.n += o.n;
        (0..3).for_each(|k| self.light[k] += o.light[k]);
    }

    /// Their color together, mixed as light.
    fn color(&self, light: &Light) -> [u8; 3] {
        self.light.map(|v| light.byte((v / self.n.max(1) as f64) as f32))
    }
}

/// Where a color is in the count: the first bits of all three, then the second ones and so on, so
/// that those next to each other are alike.
fn spot(c: [u8; 3]) -> usize {
    (0..BITS).fold(0, |s, b| s << 3 | (0..3).fold(0, |t, k| t << 1 | (c[k] as usize >> (7 - b) & 1)))
}

/// All colors that count as one: how many pixels, their light, and what it takes to say how far
/// apart they are, as they are stored.
#[derive(Clone, Default)]
struct Node {
    all: Many,
    sum: [f64; 3],
    squares: f64,
    below: Vec<usize>,
}

impl Node {
    fn add(&mut self, o: &Node) {
        self.all.add(&o.all);
        (0..3).for_each(|k| self.sum[k] += o.sum[k]);
        self.squares += o.squares;
    }
    /// How far off all of them are when they have one color.
    fn off(&self) -> f64 {
        self.squares - self.sum.iter().map(|s| s * s).sum::<f64>() / self.all.n.max(1) as f64
    }
    /// How much farther when two of these become one.
    fn cost(&self, o: &Node) -> f64 {
        let (n, m) = (self.all.n as f64, o.all.n as f64);
        n * m / (n + m) * (0..3).map(|k| (self.sum[k] / n - o.sum[k] / m).powi(2)).sum::<f64>()
    }
}

/// Up to eight colors that lie next to each other become one, always where that changes the picture
/// the least. Of the last few hundred it is always the two nearest, or a dark picture would be left
/// with one dark color.
fn octree(count: &[Many], most: usize, light: &Light) -> Vec<[u8; 3]> {
    let mut v = few(count, (2 * most).max(most + 32), light);
    // With which of those after it each would best become one.
    let best = |v: &[Node], i: usize| (i + 1..v.len()).map(|j| (v[i].cost(&v[j]), j)).min_by(|a, b| a.0.total_cmp(&b.0)).unwrap_or((f64::MAX, i));
    let mut near: Vec<(f64, usize)> = (0..v.len()).map(|i| best(&v, i)).collect();
    while v.len() > most {
        let i = (0..v.len()).min_by(|a, b| near[*a].0.total_cmp(&near[*b].0)).expect("some left");
        let j = near[i].1;
        // The last one takes the place of the one that goes.
        let gone = v.swap_remove(j);
        near.swap_remove(j);
        v[i].add(&gone);
        let moved = v.len();
        for k in 0..v.len() {
            if k == i || k == j || [i, j, moved].contains(&near[k].1) {
                near[k] = best(&v, k);
                continue;
            }
            for new in [i, j].into_iter().filter(|n| k < *n && *n < moved) {
                let cost = v[k].cost(&v[new]);
                if cost < near[k].0 {
                    near[k] = (cost, new);
                }
            }
        }
    }
    v.iter().map(|n| n.all.color(light)).collect()
}

/// The part of it that goes by the tree: not many more than `most` are left, but seldom as few.
fn few(count: &[Many], most: usize, light: &Light) -> Vec<Node> {
    // Level by level from single colors up to all of them, each in the order of their places.
    let mut tree: Vec<Vec<(usize, Node)>> = vec![vec![]; BITS + 1];
    for (at, m) in count.iter().enumerate().filter(|m| m.1.n > 0) {
        let (c, n) = (m.color(light).map(|v| v as f64), m.n as f64);
        tree[0].push((at, Node { all: *m, sum: c.map(|v| v * n), squares: c.iter().map(|v| v * v * n).sum(), below: vec![] }));
    }
    for l in 1..=BITS {
        let mut up: Vec<(usize, Node)> = vec![];
        for (i, (at, n)) in tree[l - 1].iter().enumerate() {
            if up.last().is_none_or(|u| u.0 != at >> 3) {
                up.push((at >> 3, Node::default()));
            }
            let u = &mut up.last_mut().expect("just put there").1;
            u.add(n);
            u.below.push(i);
        }
        tree[l] = up;
    }
    let cost = |l: usize, i: usize| {
        let n = &tree[l][i].1;
        // Whole numbers have an order.
        (n.off() - n.below.iter().map(|b| tree[l - 1][*b].1.off()).sum::<f64>()).max(0.0) as u64
    };
    // How many of those below each are not one yet; only after that it can become one itself.
    let mut open: Vec<Vec<usize>> = tree.iter().map(|l| l.iter().map(|n| n.1.below.len()).collect()).collect();
    let mut one: Vec<Vec<bool>> = tree.iter().enumerate().map(|(l, v)| vec![l == 0; v.len()]).collect();
    let mut next: BinaryHeap<Reverse<(u64, usize, usize)>> = (0..tree[1].len()).map(|i| Reverse((cost(1, i), 1, i))).collect();
    let mut left = tree[0].len();
    while left > most {
        let Some(Reverse((_, l, i))) = next.pop() else { break };
        let (at, n) = &tree[l][i];
        n.below.iter().for_each(|b| one[l - 1][*b] = false);
        one[l][i] = true;
        left -= n.below.len() - 1;
        if l < BITS {
            let u = tree[l + 1].binary_search_by_key(&(at >> 3), |n| n.0).expect("above it");
            open[l + 1][u] -= 1;
            if open[l + 1][u] == 0 {
                next.push(Reverse((cost(l + 1, u), l + 1, u)));
            }
        }
    }
    tree.into_iter().zip(one).flat_map(|(v, o)| v.into_iter().zip(o)).filter(|n| n.1).map(|n| n.0 .1).collect()
}

/// Paul Heckbert's (1982): the box with the most in it is cut in two where half of that is on each side.
fn median_cut(count: &[Many], most: usize, light: &Light) -> Vec<[u8; 3]> {
    struct Part {
        of: Vec<([u8; 3], Many)>,
        n: u64,
        /// Its longest side, and how long.
        side: (usize, u32),
    }
    let part = |of: Vec<([u8; 3], Many)>| {
        // As much as the eye makes of it.
        let long = |k: usize| {
            let (least, most) = of.iter().fold((255, 0), |(a, b), c| (c.0[k].min(a), c.0[k].max(b)));
            (most.max(least) - least) as u32 * [3, 6, 2][k]
        };
        let side = (0..3).map(|k| (k, long(k))).max_by_key(|s| s.1).unwrap_or((0, 0));
        Part { n: of.iter().map(|c| c.1.n).sum(), of, side }
    };
    let all = count.iter().enumerate().filter(|m| m.1.n > 0).map(|(_, m)| (m.color(light), *m)).collect();
    let mut parts = vec![part(all)];
    while parts.len() < most {
        let Some(i) = (0..parts.len()).filter(|i| parts[*i].of.len() > 1).max_by_key(|i| parts[*i].n as u128 * parts[*i].side.1.max(1) as u128) else { break };
        let mut p = parts.swap_remove(i);
        let k = p.side.0;
        p.of.sort_by_key(|c| c.0[k]);
        let mut n = 0;
        let at = p.of.iter().position(|c| {
            n += c.1.n;
            2 * n >= p.n
        });
        // Something on both sides.
        let rest = p.of.split_off((at.unwrap_or(0) + 1).min(p.of.len() - 1));
        parts.push(part(p.of));
        parts.push(part(rest));
    }
    let of = |p: &Part| {
        let mut all = Many::default();
        p.of.iter().for_each(|c| all.add(&c.1));
        all.color(light)
    };
    parts.iter().map(of).collect()
}

/// For every small box of colors, which of a palette may be the nearest to some color in it.
struct Nearest {
    palette: Vec<[u8; 3]>,
    start: Vec<u32>,
    maybe: Vec<u8>,
}

impl Nearest {
    const SIDE: usize = 32;

    fn of(palette: Vec<[u8; 3]>) -> Nearest {
        let lists: Vec<Vec<u8>> = (0..Self::SIDE.pow(3))
            .into_par_iter()
            .map(|i| {
                let lo = [i / 1024, i / 32 % 32, i % 32].map(|v| v as i32 * 8);
                let far = |c: &[u8; 3]| {
                    let (mut near, mut far) = (0, 0);
                    for k in 0..3 {
                        let (a, b) = (lo[k] - c[k] as i32, c[k] as i32 - lo[k] - 7);
                        near += a.max(b).max(0).pow(2);
                        far += (a + 7).abs().max((b + 7).abs()).pow(2);
                    }
                    (near, far)
                };
                let least = palette.iter().map(|c| far(c).1).min().unwrap_or(0);
                palette.iter().enumerate().filter(|(_, c)| far(c).0 <= least).map(|(i, _)| i as u8).collect()
            })
            .collect();
        let mut start = vec![0];
        start.extend(lists.iter().scan(0, |n, l| {
            *n += l.len() as u32;
            Some(*n)
        }));
        Nearest { palette, start, maybe: lists.concat() }
    }

    #[inline(always)]
    fn find(&self, c: [u8; 3]) -> u8 {
        let i = (c[0] as usize >> 3) << 10 | (c[1] as usize >> 3) << 5 | c[2] as usize >> 3;
        let maybe = &self.maybe[self.start[i] as usize..self.start[i + 1] as usize];
        if let [one] = maybe {
            return *one;
        }
        let far = |p: &u8| {
            let q = self.palette[*p as usize];
            (0..3).map(|k| (q[k] as i32 - c[k] as i32).pow(2)).sum::<i32>()
        };
        maybe.iter().copied().min_by_key(far).unwrap_or(0)
    }
}

impl Subject {
    /// Every channel by itself, as it is stored: one of so many even steps, the one above if the pattern
    /// has its turn there later than what is left over. Read off the blog's picture.
    pub(crate) fn ordered(&self, stop: &Stop, matrix: Matrix, levels: u32, strength: f32, seed: u32) -> Raster {
        let top = levels.clamp(2, 256) as f32 - 1.0;
        let strength = strength.clamp(0.0, 100.0) / 100.0;
        let (n, order) = matrix.order();
        let all = (n * n) as f32;
        let late: Vec<f32> = order.iter().map(|o| (*o as f32 + 0.5) / all).collect();
        // Another seed starts somewhere else.
        let from = if matrix.by_chance() { noise::scatter(seed as u64) } else { 0 };
        let (dx, dy) = ((from & 0xff) as i32, (from >> 8 & 0xff) as i32);
        let steps: Vec<(f32, f32)> = (0..256).map(|v| v as f32 * top / 255.0).map(|v| (v.floor(), v - v.floor())).collect();
        self.tiles_held(stop, |r| {
            let mut v = self.part(r);
            for (y, row) in (r.y0..).zip(v.chunks_mut(r.w() as usize)) {
                for (x, p) in (r.x0..).zip(row).filter(|(_, p)| p[3] > 0) {
                    let late = if n > 0 { late[(y + dy) as usize % n * n + (x + dx) as usize % n] } else { noise::low(noise::place(seed as u64, x, y)) };
                    for c in &mut p[..3] {
                        let (whole, rest) = steps[*c as usize];
                        let new = (whole + (rest > late) as u8 as f32) * 255.0 / top;
                        *c = byte(*c as f32 + (new - *c as f32) * strength);
                    }
                }
            }
            v
        })
    }

    /// The colors to do with, one less than `colors` if something is see-through, which is said as well.
    fn palette(&self, stop: &Stop, how: Reduce, colors: u32, solid: impl Fn(&Px) -> bool + Sync) -> Option<(Nearest, bool)> {
        let a = self.area;
        let light = Light::real();
        // All colors there are. If they are few, they stay as they are.
        struct Seen {
            count: Vec<Many>,
            few: Option<HashSet<[u8; 3]>>,
            clear: bool,
        }
        let mask = self.mask();
        let parts = self.px.tiles_in(a);
        // One count for each thread: they are large.
        let each = parts.len() / rayon::current_num_threads() + 1;
        let seen = parts
            .into_par_iter()
            .with_min_len(each)
            .fold(
                || Seen { count: vec![Many::default(); 1 << (3 * BITS)], few: Some(HashSet::new()), clear: false },
                |mut s, i| {
                    if stop.on() {
                        return s;
                    }
                    let r = self.px.tile_rect(i).and(a);
                    let mut cov = [255u8; TILE];
                    let mut last = None;
                    for (y, row) in (r.y0..).zip(self.part(r).chunks(r.w() as usize)) {
                        if let Some(m) = mask {
                            m.read_row(r.x0, y, &mut cov[..row.len()]);
                        }
                        for (p, _) in row.iter().zip(&cov).filter(|c| *c.1 > 0) {
                            if !solid(p) {
                                s.clear = true;
                                continue;
                            }
                            let c = [p[0], p[1], p[2]];
                            let m = &mut s.count[spot(c)];
                            m.n += 1;
                            (0..3).for_each(|k| m.light[k] += light.one(c[k]) as f64);
                            if last != Some(c) {
                                last = Some(c);
                                if let Some(few) = &mut s.few {
                                    few.insert(c);
                                    if few.len() > 256 {
                                        s.few = None;
                                    }
                                }
                            }
                        }
                    }
                    s
                },
            )
            .reduce_with(|mut a, b| {
                a.count.iter_mut().zip(&b.count).for_each(|(a, b)| a.add(b));
                a.few = a.few.zip(b.few).map(|(a, b)| a.union(&b).copied().collect());
                a.clear |= b.clear;
                a
            });
        let seen = seen?;
        let most = (colors.clamp(2, 256) as usize - seen.clear as usize).max(1);
        let palette = match seen.few {
            Some(few) if few.len() <= most => {
                let mut v: Vec<[u8; 3]> = few.into_iter().collect();
                v.sort();
                v
            }
            _ if how == Reduce::Octree => octree(&seen.count, most, &light),
            _ => median_cut(&seen.count, most, &light),
        };
        Some((Nearest::of(if palette.is_empty() { vec![[0; 3]] } else { palette }), seen.clear))
    }

    /// The whole picture as a list of colors and which of them each pixel has.
    pub(crate) fn listed(&self, stop: &Stop, how: Reduce, colors: u32, level: u32, threshold: u8) -> (Vec<Px>, Vec<u8>) {
        let a = self.px.bounds();
        let solid = |p: &Px| p[3] >= threshold && p[3] > 0;
        let Some((near, clear)) = self.palette(stop, how, colors, solid) else { return (vec![[0; 4]], vec![0; a.w() as usize * a.h() as usize]) };
        let w = a.w() as usize;
        let mut found = if level > 0 { self.hand_on(stop, &near, level.min(8) as f32 / 8.0, solid) } else { vec![0; w * a.h() as usize] };
        if level == 0 || clear {
            found.par_chunks_mut(w).enumerate().for_each(|(y, to)| {
                let mut row = vec![[0u8; 4]; w];
                self.px.read_row(0, y as i32, &mut row);
                for (to, p) in to.iter_mut().zip(&row) {
                    *to = match (solid(p), level) {
                        (false, _) => 0,
                        (_, 0) => near.find([p[0], p[1], p[2]]) + clear as u8,
                        _ => *to + clear as u8,
                    };
                }
            });
        }
        (clear.then_some([0; 4]).into_iter().chain(near.palette.iter().map(|c| opaque(*c))).collect(), found)
    }

    /// At most so many colors, one of them for what is see-through if anything is.
    pub(crate) fn quantize(&self, stop: &Stop, how: Reduce, colors: u32, level: u32, threshold: u8) -> Raster {
        let a = self.area;
        let solid = |p: &Px| p[3] >= threshold && p[3] > 0;
        let Some((near, _)) = self.palette(stop, how, colors, solid) else { return self.px.clone() };
        if level == 0 {
            return self.tiles(stop, |r| {
                let mut v = self.part(r);
                v.iter_mut().for_each(|p| *p = if solid(p) { opaque(near.palette[near.find([p[0], p[1], p[2]]) as usize]) } else { [0; 4] });
                v
            });
        }
        let found = self.hand_on(stop, &near, level.min(8) as f32 / 8.0, solid);
        let w = a.w() as usize;
        self.tiles(stop, |r: Rect| {
            let mut v = self.part(r);
            for (y, row) in (r.y0..).zip(v.chunks_mut(r.w() as usize)) {
                let found = &found[(y - a.y0) as usize * w + (r.x0 - a.x0) as usize..];
                row.iter_mut().zip(found).for_each(|(p, f)| *p = if solid(p) { opaque(near.palette[*f as usize]) } else { [0; 4] });
            }
            v
        })
    }

    /// What each pixel is off goes to those that come after it, as Floyd and Steinberg do it (1976):
    /// one row to the right, the next to the left. `share` is how much of it is handed on.
    fn hand_on(&self, stop: &Stop, near: &Nearest, share: f32, solid: impl Fn(&Px) -> bool) -> Vec<u8> {
        let a = self.area;
        let w = a.w() as usize;
        let mut found = vec![0u8; w * a.h() as usize];
        let mut row = vec![[0u8; 4]; w];
        // What this row and the next are owed, with one more on either side.
        let (mut now, mut next) = (vec![[0.0f32; 4]; w + 2], vec![[0.0f32; 4]; w + 2]);
        for (j, to) in found.chunks_mut(w).enumerate() {
            if stop.on() {
                break;
            }
            self.px.read_row(a.x0, a.y0 + j as i32, &mut row);
            next.fill([0.0; 4]);
            let right = j % 2 == 0;
            let mut owed = [0.0f32; 4];
            for i in 0..w {
                let x = if right { i } else { w - 1 - i };
                let p = row[x];
                if !solid(&p) {
                    owed = [0.0; 4];
                    continue;
                }
                let want: [f32; 4] = std::array::from_fn(|k| (p[k] as f32 + now[x + 1][k] + owed[k]).clamp(0.0, 255.0));
                let best = near.find([byte(want[0]), byte(want[1]), byte(want[2])]);
                to[x] = best;
                let c = near.palette[best as usize];
                let off: [f32; 4] = std::array::from_fn(|k| if k < 3 { (want[k] - c[k] as f32) * share * (1.0 / 16.0) } else { 0.0 });
                let (ahead, behind) = if right { (x + 2, x) } else { (x, x + 2) };
                for k in 0..4 {
                    owed[k] = off[k] * 7.0;
                    next[behind][k] += off[k] * 3.0;
                    next[x + 1][k] += off[k] * 5.0;
                    next[ahead][k] += off[k];
                }
            }
            std::mem::swap(&mut now, &mut next);
        }
        found
    }
}

fn opaque(c: [u8; 3]) -> Px {
    [c[0], c[1], c[2], 255]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effect::{tests::{busy, doc, run}, Effect};

    fn ordered(matrix: Matrix, levels: u32, strength: f32) -> Effect {
        Effect::OrderedDither { matrix, levels, strength, seed: 0 }
    }

    #[test]
    fn patterns() {
        // Every pixel has its turn once.
        for m in Matrix::ALL {
            let (n, order) = m.order();
            let mut all = order.clone();
            all.sort_unstable();
            assert!(order.len() == n * n && all.iter().enumerate().all(|(i, v)| i == *v as usize), "{m:?}");
        }
        assert_eq!(Matrix::Bayer(2).order().1, [3, 1, 0, 2]);
        // As evenly spread as blue noise is: no two of the first tenth next to each other.
        let (n, order) = Matrix::BlueNoise.order();
        let first: Vec<(i32, i32)> = (0..n * n).filter(|i| order[*i] < 400).map(|i| ((i % n) as i32, (i / n) as i32)).collect();
        let far = |a: i32, b: i32| ((a - b).rem_euclid(64)).min((b - a).rem_euclid(64));
        assert!(first.iter().all(|a| first.iter().all(|b| a == b || far(a.0, b.0).pow(2) + far(a.1, b.1).pow(2) >= 4)));
    }

    #[test]
    fn by_a_pattern() {
        for m in Matrix::ALL {
            // Only the levels there are, and on average the same number.
            for v in [0u8, 40, 128, 200, 255] {
                let d = doc(256, 256, |_, _| [v, v, v, 255]);
                let to = run(&d, &ordered(m, 4, 100.0)).to_pixels();
                assert!(to.iter().all(|p| p[..3].iter().all(|v| v % 85 == 0) && p[3] == 255), "{m:?} {v}");
                let mean = to.iter().map(|p| p[1] as f64).sum::<f64>() / to.len() as f64;
                assert!((mean - v as f64).abs() < if m == Matrix::Bayer(2) { 12.0 } else { 4.0 }, "{m:?} {v}: {mean}");
            }
            // As strong as it is set.
            let d = busy(300, 200);
            let off = |s| run(&d, &ordered(m, 3, s)).to_pixels().iter().zip(d.layer().px.to_pixels()).map(|(a, b)| a[0].abs_diff(b[0]) as u64).sum::<u64>();
            assert!(off(20.0) * 3 < off(100.0) && off(0.0) == 0, "{m:?}");
            let by = |seed| run(&d, &Effect::OrderedDither { matrix: m, levels: 3, strength: 100.0, seed }).to_pixels();
            assert_eq!(by(0) != by(1), m.by_chance(), "{m:?}");
        }
    }

    #[test]
    fn fewer_colors() {
        let d = doc(256, 256, |x, y| [x as u8, y as u8, (x ^ y) as u8, if x < 20 { 90 } else { 255 }]);
        for how in Reduce::ALL {
            for (n, level) in [(2, 7), (3, 0), (16, 8), (256, 0), (256, 8)] {
                let e = Effect::Quantize { how, colors: n, level, threshold: 128 };
                let to = run(&d, &e).to_pixels();
                let all: HashSet<Px> = to.iter().filter(|p| p[3] > 0).copied().collect();
                // One of them is for what is see-through.
                assert!(all.len() < n as usize && all.len() * 10 >= (n as usize - 1) * 8, "{how:?} {n} {level}: {}", all.len());
                // What is less than the threshold is gone, the rest is solid.
                assert!(to.iter().enumerate().all(|(i, p)| if i % 256 < 20 { *p == [0; 4] } else { p[3] == 255 }));
                // Handed on, what they are off comes out even.
                if level == 8 && n == 16 {
                    for k in 0..3 {
                        let mean = |p: &[Px]| p.iter().filter(|p| p[3] > 0).map(|p| p[k] as f64).sum::<f64>() / p.len() as f64;
                        let was: Vec<Px> = d.layer().px.to_pixels().into_iter().map(|p| if p[3] == 255 { p } else { [0; 4] }).collect();
                        assert!((mean(&to) - mean(&was)).abs() < 4.0, "{how:?} {k}: {} {}", mean(&to), mean(&was));
                    }
                }
            }
        }
        // A picture that has no more colors than it may have keeps them.
        let some: [Px; 5] = [[0, 0, 0, 255], [255; 4], [200, 30, 31, 255], [203, 30, 31, 255], [9, 99, 199, 255]];
        let d = doc(90, 70, |x, y| some[((x / 3 + y / 5) % 5) as usize]);
        for how in Reduce::ALL {
            for level in [0, 7] {
                assert_eq!(run(&d, &Effect::Quantize { how, colors: 5, level, threshold: 128 }).to_pixels(), d.layer().px.to_pixels(), "{how:?} {level}");
            }
        }
        // Nothing to count.
        let d = doc(20, 20, |_, _| [200, 0, 0, 100]);
        assert!(run(&d, &Effect::Quantize { how: Reduce::Octree, colors: 5, level: 7, threshold: 255 }).to_pixels().iter().all(|p| *p == [0; 4]));
    }

    /// The short way finds the same as asking all of them.
    #[test]
    fn nearest() {
        let mut h = 5;
        let mut next = || {
            h = noise::scatter(h);
            [h as u8, (h >> 8) as u8, (h >> 16) as u8]
        };
        let near = Nearest::of((0..200).map(|_| next()).collect());
        let far = |a: [u8; 3], b: [u8; 3]| (0..3).map(|k| (a[k] as i32 - b[k] as i32).pow(2)).sum::<i32>();
        for _ in 0..20_000 {
            let c = next();
            let found = far(near.palette[near.find(c) as usize], c);
            assert_eq!(found, near.palette.iter().map(|p| far(*p, c)).min().unwrap(), "{c:?}");
        }
    }
}
