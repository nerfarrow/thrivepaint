//! Floors and windows: shapes that fill the plane without a gap, and a picture laid out in them.

use crate::{
    adjust::Subject,
    effect::{towards, Stop},
    geom::{pt, Pt, Rect},
    light::{Light, V4},
    noise::{self, high, low, scatter},
    raster::{Raster, TILE},
};
use std::{f64::consts::{PI, TAU}, sync::LazyLock};

/// The shapes Mosaic has, in the order of its list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tiling {
    Square,
    Diamond,
    Triangle,
    Hexagon,
    OctagonSquare,
    Cairo,
    SnubSquare,
    Brick,
    Herringbone,
    Basketweave,
    FishScale,
    Amphitheater,
    Ashlar,
    Pythagorean,
    Versailles,
    Mondrian,
    Tetromino,
    Pentomino,
    TumblingBlocks,
    Cobblestone,
    Penrose,
}

impl Tiling {
    pub const ALL: [Tiling; 21] = [
        Tiling::Square,
        Tiling::Diamond,
        Tiling::Triangle,
        Tiling::Hexagon,
        Tiling::OctagonSquare,
        Tiling::Cairo,
        Tiling::SnubSquare,
        Tiling::Brick,
        Tiling::Herringbone,
        Tiling::Basketweave,
        Tiling::FishScale,
        Tiling::Amphitheater,
        Tiling::Ashlar,
        Tiling::Pythagorean,
        Tiling::Versailles,
        Tiling::Mondrian,
        Tiling::Tetromino,
        Tiling::Pentomino,
        Tiling::TumblingBlocks,
        Tiling::Cobblestone,
        Tiling::Penrose,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Tiling::Square => "Square",
            Tiling::Diamond => "Diamond",
            Tiling::Triangle => "Triangle",
            Tiling::Hexagon => "Hexagon",
            Tiling::OctagonSquare => "Octagon & Square",
            Tiling::Cairo => "Cairo",
            Tiling::SnubSquare => "Snub square",
            Tiling::Brick => "Brick",
            Tiling::Herringbone => "Herringbone",
            Tiling::Basketweave => "Basketweave",
            Tiling::FishScale => "Fish scale",
            Tiling::Amphitheater => "Amphitheater",
            Tiling::Ashlar => "Ashlar",
            Tiling::Pythagorean => "Pythagorean",
            Tiling::Versailles => "Versailles",
            Tiling::Mondrian => "Mondrian",
            Tiling::Tetromino => "Tetromino",
            Tiling::Pentomino => "Pentomino",
            Tiling::TumblingBlocks => "Tumbling blocks",
            Tiling::Cobblestone => "Cobblestone",
            Tiling::Penrose => "Penrose",
        }
    }
}

/// `grout` and what else is in percent, as the window has it.
#[derive(Clone, Debug, PartialEq)]
pub struct Mosaic {
    pub shape: Tiling,
    pub size: f32,
    pub bevel: f32,
    pub grout: f32,
    pub color: [u8; 3],
    /// The color at its middle and not of all of it.
    pub middle: bool,
    pub light: f32,
    pub lightness: f32,
    pub shift: f32,
    pub anchor: (f32, f32),
    pub seed: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Glass {
    pub size: f32,
    pub middle: bool,
    pub border: f32,
    pub bevel: f32,
    pub light: f32,
    pub color: [u8; 3],
    pub seed: u32,
}

/// One tile: its corners, round it one way, and a number that is its own.
#[derive(Clone, Debug)]
pub(crate) struct Tile {
    pub pts: Vec<Pt>,
    pub key: u64,
}

/// Tiles that come again and again, `a` and `b` apart.
struct Again {
    tiles: Vec<Vec<Pt>>,
    a: Pt,
    b: Pt,
}

impl Again {
    /// All that touch `r`, for tiles `k` large.
    fn near(&self, k: f64, r: [f64; 4], to: &mut Vec<Tile>) {
        let det = self.a.x * self.b.y - self.a.y * self.b.x;
        for (n, t) in self.tiles.iter().enumerate() {
            let (lo, hi) = ends(t);
            // All places the tile may be put at to touch `r`, counted in steps of a and b.
            let (x0, y0, x1, y1) = (r[0] / k - hi.x, r[1] / k - hi.y, r[2] / k - lo.x, r[3] / k - lo.y);
            let steps = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)].map(|(x, y)| ((x * self.b.y - y * self.b.x) / det, (y * self.a.x - x * self.a.y) / det));
            let least = |f: fn(&(f64, f64)) -> f64| steps.iter().map(f).fold(f64::MAX, f64::min).ceil() as i64;
            let most = |f: fn(&(f64, f64)) -> f64| steps.iter().map(f).fold(f64::MIN, f64::max).floor() as i64;
            for j in least(|s| s.1)..=most(|s| s.1) {
                for i in least(|s| s.0)..=most(|s| s.0) {
                    let (x, y) = (i as f64 * self.a.x + j as f64 * self.b.x, i as f64 * self.a.y + j as f64 * self.b.y);
                    if x >= x0 && x <= x1 && y >= y0 && y <= y1 {
                        to.push(Tile { pts: t.iter().map(|p| pt((p.x + x) * k, (p.y + y) * k)).collect(), key: noise::place(n as u64, i as i32, j as i32) });
                    }
                }
            }
        }
    }
}

fn ends(t: &[Pt]) -> (Pt, Pt) {
    t.iter().fold((pt(f64::MAX, f64::MAX), pt(f64::MIN, f64::MIN)), |(a, b), p| (pt(a.x.min(p.x), a.y.min(p.y)), pt(b.x.max(p.x), b.y.max(p.y))))
}

// ---- the shapes, for tiles of one ----

fn places(v: &[(f64, f64)]) -> Vec<Pt> {
    v.iter().map(|(x, y)| pt(*x, *y)).collect()
}

/// Boxes on squared paper whose squares are `unit` wide: left, top, how many across and down.
fn boxes(unit: f64, list: &[(i32, i32, i32, i32)], a: (i32, i32), b: (i32, i32)) -> Again {
    let on = |x: i32, y: i32| (x as f64 * unit, y as f64 * unit);
    Again {
        tiles: list.iter().map(|&(x, y, w, h)| places(&[on(x, y), on(x + w, y), on(x + w, y + h), on(x, y + h)])).collect(),
        a: pt(a.0 as f64 * unit, a.1 as f64 * unit),
        b: pt(b.0 as f64 * unit, b.1 as f64 * unit),
    }
}

/// How large each is beside the others was measured in the manual's picture of all of them.
fn again(shape: Tiling) -> Again {
    let r3 = 3f64.sqrt();
    match shape {
        Tiling::Diamond => {
            let h = 0.653;
            Again { tiles: vec![places(&[(0.0, -h), (h, 0.0), (0.0, h), (-h, 0.0)])], a: pt(h, h), b: pt(h, -h) }
        }
        Tiling::Triangle => {
            let (t, h) = (25.0 / 24.0, 25.0 / 24.0 * r3 / 2.0);
            Again { tiles: vec![places(&[(0.0, 0.0), (t / 2.0, h), (-t / 2.0, h)]), places(&[(0.0, 0.0), (t, 0.0), (t / 2.0, h)])], a: pt(t, 0.0), b: pt(t / 2.0, h) }
        }
        Tiling::Hexagon => {
            let r = 1.0 / r3;
            Again { tiles: vec![places(&[(0.0, -r), (0.5, -r / 2.0), (0.5, r / 2.0), (0.0, r), (-0.5, r / 2.0), (-0.5, -r / 2.0)])], a: pt(1.0, 0.0), b: pt(0.5, 1.5 * r) }
        }
        Tiling::OctagonSquare => {
            let p = 22.0 / 24.0;
            let (o, i) = (p / 2.0, p * (2f64.sqrt() - 1.0) / 2.0);
            let d = o - i;
            let eight = places(&[(-i, -o), (i, -o), (o, -i), (o, i), (i, o), (-i, o), (-o, i), (-o, -i)]);
            Again { tiles: vec![eight, places(&[(o, o - d), (o + d, o), (o, o + d), (o - d, o)])], a: pt(p, 0.0), b: pt(0.0, p) }
        }
        Tiling::Cairo => {
            // Two of them make a long hexagon, and those lie across each other.
            let e = (r3 - 1.0) / 2.0;
            let five = |f: fn(f64, f64) -> (f64, f64), dy: f64| [(0.0, -e), (0.5, -0.5), (1.0 - e, 0.0), (0.5, 0.5), (0.0, e)].iter().map(|&(x, y)| f(x, y)).map(|(x, y)| pt(x, y + dy)).collect();
            Again { tiles: vec![five(|x, y| (x, y), 0.0), five(|x, y| (-x, y), 0.0), five(|x, y| (y, x), 1.0), five(|x, y| (y, -x), 1.0)], a: pt(1.0, 1.0), b: pt(1.0, -1.0) }
        }
        Tiling::SnubSquare => {
            let e = 0.905;
            let side = e * (2.0 + r3).sqrt();
            let at = |far: f64, degrees: f64| (far * e * degrees.to_radians().cos(), far * e * degrees.to_radians().sin());
            let four = |turn: f64, by: f64| (0..4).map(|i| at(0.5f64.sqrt(), 45.0 + turn + 90.0 * i as f64)).map(|(x, y)| pt(x + by, y + by)).collect::<Vec<_>>();
            let one = four(15.0, 0.0);
            let mut tiles = vec![one.clone(), four(-15.0, side / 2.0)];
            // On each side of the first square stands a triangle.
            tiles.extend((0..4).map(|i| {
                let (x, y) = at(0.5 + r3 / 2.0, 105.0 + 90.0 * i as f64);
                vec![one[i], pt(x, y), one[(i + 1) % 4]]
            }));
            Again { tiles, a: pt(side, 0.0), b: pt(0.0, side) }
        }
        Tiling::FishScale => scales(24.0),
        Tiling::TumblingBlocks => {
            let r = 1.0 / r3;
            let (top, right, low_right, low, low_left, left) = ((0.0, -r), (0.5, -r / 2.0), (0.5, r / 2.0), (0.0, r), (-0.5, r / 2.0), (-0.5, -r / 2.0));
            let m = (0.0, 0.0);
            Again { tiles: vec![places(&[top, right, m, left]), places(&[m, right, low_right, low]), places(&[left, m, low, low_left])], a: pt(1.0, 0.0), b: pt(0.5, 1.5 * r) }
        }
        Tiling::Brick => boxes(20.0 / 24.0, &[(0, 0, 2, 1)], (2, 0), (1, 1)),
        Tiling::Herringbone => boxes(20.0 / 24.0, &[(0, 0, 2, 1), (2, 0, 1, 2)], (1, -1), (2, 2)),
        Tiling::Basketweave => boxes(20.0 / 24.0, &[(0, 0, 2, 1), (0, 1, 2, 1), (2, 0, 1, 2), (3, 0, 1, 2)], (4, 0), (2, 2)),
        Tiling::Pythagorean => boxes(10.0 / 24.0, &[(0, 0, 2, 2), (2, 0, 1, 1)], (2, 1), (-1, 2)),
        // As French floors have it: twelve stones of four sizes.
        Tiling::Versailles => {
            let list = [(1, 0, 3, 2), (4, 4, 2, 3), (0, 5, 1, 2), (5, 1, 2, 2), (1, 2, 2, 1), (3, 2, 2, 2), (4, 1, 1, 1), (0, 3, 2, 2), (2, 3, 1, 1), (5, 3, 1, 1), (2, 4, 2, 2), (1, 5, 1, 1)];
            boxes(13.0 / 24.0, &list, (6, 0), (0, 6))
        }
        // These have no rule: a large piece of floor, laid by chance, comes again and again.
        Tiling::Ashlar => {
            let stones: Vec<Vec<(i32, i32)>> = (1..=3).map(|w| (0..w).map(|x| (x, 0)).collect()).collect();
            laid(19.0 / 24.0, 24, &stones, 5)
        }
        Tiling::Mondrian => {
            let mut all = vec![];
            for (w, h) in (2..=6).flat_map(|w| (2..=6).map(move |h| (w, h))).filter(|(w, h)| w * h <= 24) {
                all.push((0..w * h).map(|i| (i % w, i / w)).collect());
            }
            laid(9.0 / 24.0, 24, &all, 3)
        }
        Tiling::Tetromino => laid(16.0 / 24.0, 20, &FOUR.map(turned).concat(), 26),
        Tiling::Pentomino => laid(15.0 / 24.0, 15, &FIVE.map(turned).concat(), 120),
        Tiling::Square | Tiling::Amphitheater | Tiling::Cobblestone | Tiling::Penrose => boxes(1.0, &[(0, 0, 1, 1)], (1, 0), (0, 1)),
    }
}

/// All there are of four squares, and of five.
/// How many straight pieces an arc takes for nobody to see that it isn't round.
fn cuts(angle: f64, radius: f64) -> i32 {
    (angle / (0.4 / radius).sqrt()).ceil().max(1.0) as i32
}

/// Scales `k` large: round above and where the ones over them end.
fn scales(k: f64) -> Again {
    let (p, row, high) = (22f64 / 24.0, 10.45 / 24.0, 4.0 / 24.0);
    // An arc from one side to the other that rises so far.
    let round = (p * p / 4.0 + high * high) / (2.0 * high);
    let half = (p / 2.0 / round).asin();
    let n = cuts(half, round * k);
    let arc = |from: i32, to: i32, dx: f64, dy: f64| {
        let way = if to > from { 1 } else { -1 };
        (0..=(to - from).abs()).map(move |i| (from + way * i) as f64 / n as f64 * half).map(move |t| pt(dx + round * t.sin(), dy + round - high - round * t.cos()))
    };
    let mut t: Vec<Pt> = arc(-n, n, 0.0, 0.0).collect();
    t.extend(arc(0, -n, p / 2.0, row));
    t.extend(arc(n, 0, -p / 2.0, row).skip(1));
    Again { tiles: vec![t], a: pt(p, 0.0), b: pt(p / 2.0, row) }
}

const FOUR: [&str; 5] = ["####", "##/##", "###/.#.", "##./.##", "#../###"];
const FIVE: [&str; 12] = ["#####", ".##/##./.#.", "####/#...", "###/##.", "##../.###", "###/.#./.#.", "#.#/###", "#../#../###", "#../##./.##", ".#./###/.#.", "####/.#..", "##./.#./.##"];

/// A piece every way it can be turned and flipped. The first square is the one read first.
fn turned(piece: &str) -> Vec<Vec<(i32, i32)>> {
    let mut at: Vec<(i32, i32)> = piece.split('/').zip(0..).flat_map(|(row, y)| row.chars().zip(0..).filter(|(c, _)| *c == '#').map(move |(_, x)| (x, y))).collect();
    let mut all: Vec<Vec<(i32, i32)>> = vec![];
    for i in 0..8 {
        at.iter_mut().for_each(|p| *p = if i == 4 { (-p.0, p.1) } else { (-p.1, p.0) });
        at.sort_by_key(|p| (p.1, p.0));
        let first = at[0];
        let one = at.iter().map(|p| (p.0 - first.0, p.1 - first.1)).collect();
        if !all.contains(&one) {
            all.push(one);
        }
    }
    all
}

/// Fills a floor of `n` by `n` squares, whose sides meet those across, with pieces taken by chance.
/// Where none fits any more it takes up the last ones again; the seeds in use hardly ever need that.
fn laid(unit: f64, n: i32, pieces: &[Vec<(i32, i32)>], seed: u64) -> Again {
    let at = |x: i32, y: i32| (y.rem_euclid(n) * n + x.rem_euclid(n)) as usize;
    let mut full = vec![false; (n * n) as usize];
    // Which piece lies where, and which others are still to try there.
    let mut down: Vec<(i32, i32, usize, Vec<usize>)> = vec![];
    let mut h = seed;
    let mut order = || {
        let mut v: Vec<usize> = (0..pieces.len()).collect();
        for i in (1..v.len()).rev() {
            h = scatter(h);
            v.swap(i, (h % (i as u64 + 1)) as usize);
        }
        v
    };
    let mut next = None;
    while let Some(free) = full.iter().position(|f| !f) {
        let (x, y) = (free as i32 % n, free as i32 / n);
        let mut left = next.take().unwrap_or_else(&mut order);
        let mut found = None;
        while let Some(p) = left.pop() {
            if pieces[p].iter().all(|c| !full[at(x + c.0, y + c.1)]) {
                found = Some(p);
                break;
            }
        }
        if let Some(p) = found {
            pieces[p].iter().for_each(|c| full[at(x + c.0, y + c.1)] = true);
            down.push((x, y, p, left));
        } else {
            let (x, y, p, left) = down.pop().expect("some way to fill it");
            pieces[p].iter().for_each(|c| full[at(x + c.0, y + c.1)] = false);
            next = Some(left);
        }
    }
    Again {
        tiles: down.iter().map(|(x, y, p, _)| rim(&pieces[*p]).into_iter().map(|c| pt((x + c.0) as f64 * unit, (y + c.1) as f64 * unit)).collect()).collect(),
        a: pt(n as f64 * unit, 0.0),
        b: pt(0.0, n as f64 * unit),
    }
}

/// The corners of a piece without holes, with the piece on the right hand on the way round.
fn rim(piece: &[(i32, i32)]) -> Vec<(i32, i32)> {
    let start = piece[0];
    let (mut at, mut way) = (start, (1, 0));
    let mut out = vec![start];
    loop {
        at = (at.0 + way.0, at.1 + way.1);
        if at == start {
            return out;
        }
        // Whether the square ahead belongs to it, to the right (1) or to the left (-1) of the way.
        let ahead = |side: i32| piece.contains(&((2 * at.0 + way.0 - side * way.1 - 1).div_euclid(2), (2 * at.1 + way.1 + side * way.0 - 1).div_euclid(2)));
        if ahead(-1) {
            way = (way.1, -way.0);
            out.push(at);
        } else if !ahead(1) {
            way = (-way.1, way.0);
            out.push(at);
        }
    }
}

/// What is worked out once for each shape.
static AGAIN: LazyLock<[Again; 21]> = LazyLock::new(|| Tiling::ALL.map(again));

/// Rings of tiles round a point far above, every other one half a tile on.
fn rings(k: f64, r: [f64; 4], to: &mut Vec<Tile>) {
    let (high, wide) = (22.5 / 24.0 * k, 22.0 / 24.0 * k);
    let top = -7.5 * high;
    let r = [r[0], r[1] - top, r[2], r[3] - top];
    // The nearest and the farthest there is of `r`.
    let (nx, ny) = (0f64.clamp(r[0], r[2]), 0f64.clamp(r[1], r[3]));
    let far = r[0].abs().max(r[2].abs()).hypot(r[1].abs().max(r[3].abs()));
    // From which side to which it is seen from the middle.
    let span = if nx == 0.0 && ny == 0.0 {
        (0.0, TAU)
    } else {
        let to = ((r[0] + r[2]) / 2.0).atan2((r[1] + r[3]) / 2.0);
        [(0, 1), (2, 1), (0, 3), (2, 3)].iter().fold((to, to), |(a, b), (x, y)| {
            let off = (r[*x].atan2(r[*y]) - to + 3.0 * PI).rem_euclid(TAU) - PI;
            (a.min(to + off), b.max(to + off))
        })
    };
    for ring in (nx.hypot(ny) / high) as i32..=(far / high) as i32 {
        let (inner, outer) = (ring as f64 * high, (ring + 1) as f64 * high);
        let n = ((TAU * (inner + outer) / 2.0 / wide).round() as i32).max(if ring == 0 { 3 } else { 6 });
        let step = TAU / n as f64;
        let turn = if ring % 2 == 0 { 0.5 } else { 0.0 };
        let cuts = cuts(step, outer);
        let on = |a: f64| a / step - turn;
        let (from, last) = if span.1 - span.0 > 6.0 { (0, n - 1) } else { (on(span.0).floor() as i32 - 1, on(span.1).ceil() as i32) };
        for i in from..=last.min(from + n - 1) {
            let at = |far: f64, c: i32| {
                let a = (i as f64 + turn + c as f64 / cuts as f64) * step;
                pt(far * a.sin(), far * a.cos())
            };
            let mut pts: Vec<Pt> = (0..=cuts).map(|c| at(outer, c)).collect();
            if ring == 0 { pts.push(pt(0.0, 0.0)) } else { pts.extend((0..=cuts).rev().map(|c| at(inner, c))) }
            let (lo, hi) = ends(&pts);
            if lo.x <= r[2] && hi.x >= r[0] && lo.y <= r[3] && hi.y >= r[1] {
                pts.iter_mut().for_each(|p| p.y += top);
                to.push(Tile { pts, key: noise::place(7, ring, i.rem_euclid(n)) });
            }
        }
    }
}

/// One place in every square of a grid, up to `jitter` of it from side to side; to each belongs all
/// that is nearer to it than to any other.
fn cells(k: f64, jitter: f64, seed: u64, r: [f64; 4], to: &mut Vec<Tile>) {
    let place = |x: i32, y: i32| {
        let h = noise::place(seed, x, y);
        pt((x as f64 + 0.5 + (low(h) as f64 - 0.5) * jitter) * k, (y as f64 + 0.5 + (high(h) as f64 - 0.5) * jitter) * k)
    };
    let on = |v: f64| (v / k).floor() as i32;
    let grid = Rect::new(on(r[0]) - 2, on(r[1]) - 2, on(r[2]) + 3, on(r[3]) + 3);
    let around = grid.grow(3);
    let spots: Vec<Pt> = (around.y0..around.y1).flat_map(|y| (around.x0..around.x1).map(move |x| place(x, y))).collect();
    let wide = around.w() as usize;
    // Round it, the nearest squares first.
    let mut near: Vec<(i32, i32)> = (-3..=3).flat_map(|y| (-3..=3).map(move |x| (x, y))).filter(|p| *p != (0, 0)).collect();
    near.sort_by_key(|p| p.0 * p.0 + p.1 * p.1);
    let mut next = vec![];
    for (x, y) in (grid.y0..grid.y1).flat_map(|y| (grid.x0..grid.x1).map(move |x| (x, y))) {
        let at = (y - around.y0) as usize * wide + (x - around.x0) as usize;
        let me = spots[at];
        let b = 2.0 * k;
        let mut pts = places(&[(-b, -b), (b, -b), (b, b), (-b, b)]);
        let mut far = b * b * 2.0;
        for (dx, dy) in &near {
            let o = spots[(at as i64 + (*dy * wide as i32 + dx) as i64) as usize];
            let o = pt(o.x - me.x, o.y - me.y);
            let half = (o.x * o.x + o.y * o.y) / 2.0;
            // So far away that the line between the two passes by.
            if half * half >= far * 2.0 * half {
                continue;
            }
            let over = |p: Pt| p.x * o.x + p.y * o.y - half;
            if pts.iter().all(|p| over(*p) <= 0.0) {
                continue;
            }
            next.clear();
            for (i, p) in pts.iter().enumerate() {
                let q = pts[(i + 1) % pts.len()];
                let (a, b) = (over(*p), over(q));
                if a <= 0.0 {
                    next.push(*p);
                }
                if (a < 0.0 && b > 0.0) || (a > 0.0 && b < 0.0) {
                    next.push(p.lerp(q, a / (a - b)));
                }
            }
            std::mem::swap(&mut pts, &mut next);
            far = pts.iter().map(|p| p.x * p.x + p.y * p.y).fold(0.0, f64::max);
        }
        if pts.len() > 2 {
            pts.iter_mut().for_each(|p| *p = pt(p.x + me.x, p.y + me.y));
            to.push(Tile { pts, key: noise::place(seed ^ 11, x, y) });
        }
    }
}

/// Roger Penrose's tiles, two kinds of diamonds that never come again the same way. After N. G. de
/// Bruijn (1981): every crossing of five sets of lines, a fifth of a turn apart, is one of them.
fn penrose(k: f64, r: [f64; 4], to: &mut Vec<Tile>) {
    // Where each set starts. They must add up to a whole number, and no three lines may meet.
    const START: [f64; 5] = [0.13, 0.27, -0.31, 0.06, -0.15];
    let e: [Pt; 5] = std::array::from_fn(|i| {
        let a = TAU * i as f64 / 5.0;
        pt(a.sin(), -a.cos())
    });
    let side = 22.0 / 24.0 * k;
    // A tile lies 5/2 times as far out as its crossing, give or take.
    let [x0, y0, x1, y1] = [r[0] / side - 4.0, r[1] / side - 4.0, r[2] / side + 4.0, r[3] / side + 4.0].map(|v| v / 2.5);
    let corners = [pt(x0, y0), pt(x1, y0), pt(x0, y1), pt(x1, y1)];
    let lines = |j: usize| {
        let v = corners.map(|c| c.x * e[j].x + c.y * e[j].y + START[j]);
        (v.iter().copied().fold(f64::MAX, f64::min).ceil() as i32, v.iter().copied().fold(f64::MIN, f64::max).floor() as i32)
    };
    for (j, l) in (0..5).flat_map(|j| (j + 1..5).map(move |l| (j, l))) {
        let det = e[j].x * e[l].y - e[j].y * e[l].x;
        let ((a0, a1), (b0, b1)) = (lines(j), lines(l));
        for (a, b) in (a0..=a1).flat_map(|a| (b0..=b1).map(move |b| (a, b))) {
            let (u, v) = (a as f64 - START[j], b as f64 - START[l]);
            let p = pt((u * e[l].y - v * e[j].y) / det, (v * e[j].x - u * e[l].x) / det);
            if p.x < x0 || p.x > x1 || p.y < y0 || p.y > y1 {
                continue;
            }
            let mut c = pt(0.0, 0.0);
            for m in 0..5 {
                let n = if m == j { a as f64 } else if m == l { b as f64 } else { (p.x * e[m].x + p.y * e[m].y + START[m]).ceil() };
                c = pt(c.x + n * e[m].x, c.y + n * e[m].y);
            }
            let (s, t) = (e[j], e[l]);
            let pts = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)].map(|(i, n)| pt((c.x + i * s.x + n * t.x) * side, (c.y + i * s.y + n * t.y) * side));
            let (lo, hi) = ends(&pts);
            if lo.x <= r[2] && hi.x >= r[0] && lo.y <= r[3] && hi.y >= r[1] {
                to.push(Tile { pts: pts.to_vec(), key: noise::place((j * 5 + l) as u64, a, b) });
            }
        }
    }
}

/// All tiles that touch `r` (left, top, right, bottom), for a pattern that starts at 0, 0.
pub(crate) fn touching(shape: Tiling, size: f64, seed: u32, r: [f64; 4]) -> Vec<Tile> {
    let mut to = vec![];
    match shape {
        Tiling::Amphitheater => rings(size, r, &mut to),
        Tiling::Cobblestone => cells(size, 0.65, seed as u64 ^ 0x636f_6262, r, &mut to),
        Tiling::Penrose => penrose(size, r, &mut to),
        _ => AGAIN[shape as usize].near(size, r, &mut to),
    }
    to
}

// ---- laying a picture out in them ----

/// How deep the edges of a tile are and where the light comes from.
struct Bevel {
    /// Full up to here from the edge, nothing left from there on.
    ends: (f32, f32),
    /// How wide a corner is rounded off.
    soft: f32,
    light: (f32, f32),
    by: (f32, f32),
    least: f32,
    most: f32,
}

impl Bevel {
    /// Measured at 20 and 50 %: how much light an edge has goes by how much it faces it, within limits.
    fn of(percent: f32, size: f32, angle: f32) -> Option<Bevel> {
        let d = percent.clamp(0.0, 100.0) / 100.0;
        if d <= 0.0 {
            return None;
        }
        let wide = size * (0.17 + 0.31 * d);
        let to = towards(angle);
        let limit = d.powf(0.25);
        Some(Bevel {
            ends: (0.64 * wide, wide),
            soft: (0.08 * size).max(0.5),
            light: (to.x as f32, to.y as f32),
            by: (-0.06 * (d / 0.1).min(1.0), 0.44 * d.powf(0.4)),
            least: 1.0 - 0.3 * limit,
            most: 1.0 + 0.26 * limit,
        })
    }

    /// What is left of it so far from the edge.
    #[inline(always)]
    fn at(&self, far: f32) -> f32 {
        let t = ((self.ends.1 - far) / (self.ends.1 - self.ends.0)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }

    #[inline(always)]
    fn shine(&self, n: (f32, f32)) -> f32 {
        let long = (n.0 * n.0 + n.1 * n.1).sqrt().max(1e-6);
        let facing = (n.0 * self.light.0 + n.1 * self.light.1) / long;
        (1.0 + self.by.0 + self.by.1 * facing).clamp(self.least, self.most)
    }
}

/// A tile ready to be drawn. Places count from the corner of what is drawn.
struct Cut {
    /// Out of the tile, and how far that is from 0, 0 to the edge.
    sides: Vec<(f32, f32, f32)>,
    /// From a corner, how far to the next, and that one's height once more: worked out, it could be a
    /// hair off, and then a row of pixels right there would count one line too many.
    lines: Vec<[f32; 5]>,
}

impl Cut {
    fn of(pts: &[Pt]) -> Cut {
        let n = pts.len();
        let pairs = || (0..n).map(|i| (pts[i], pts[(i + 1) % n]));
        let area: f64 = pairs().map(|(p, q)| p.x * q.y - p.y * q.x).sum();
        let s = area.signum();
        let turn = |a: Pt, b: Pt, c: Pt| ((b.x - a.x) * (c.y - b.y) - (b.y - a.y) * (c.x - b.x)) * s;
        let convex = (0..n).all(|i| turn(pts[i], pts[(i + 1) % n], pts[(i + 2) % n]) > -1e-9);
        let sides = pairs()
            .filter(|(p, q)| p.dist(*q) > 1e-6)
            .map(|(p, q)| {
                let (x, y) = ((q.y - p.y) * s / p.dist(q), (p.x - q.x) * s / p.dist(q));
                (x as f32, y as f32, (x * p.x + y * p.y) as f32)
            })
            .collect();
        Cut { sides, lines: if convex { vec![] } else { pairs().map(|(p, q)| [p.x as f32, p.y as f32, (q.x - p.x) as f32, (q.y - p.y) as f32, q.y as f32]).collect() } }
    }

    /// How far inside the pixels of a row are, from `x0` on; less than 0 outside. Line by line and not
    /// pixel by pixel, which the processor can do for many at once.
    fn deep(&self, y: f32, x0: i32, out: &mut [f32]) {
        let start = x0 as f32 + 0.5;
        out.fill(f32::MAX);
        if self.lines.is_empty() {
            for s in &self.sides {
                let room = s.2 - s.1 * y - s.0 * start;
                for (i, o) in out.iter_mut().enumerate() {
                    *o = o.min(room - s.0 * i as i32 as f32);
                }
            }
            return;
        }
        for l in &self.lines {
            let (px, py, long) = (start - l[0], y - l[1], 1.0 / (l[2] * l[2] + l[3] * l[3]).max(1e-12));
            for (i, o) in out.iter_mut().enumerate() {
                let px = px + i as i32 as f32;
                let t = ((px * l[2] + py * l[3]) * long).clamp(0.0, 1.0);
                let (x, y) = (px - l[2] * t, py - l[3] * t);
                *o = o.min(x * x + y * y);
            }
        }
        out.iter_mut().for_each(|o| *o = -o.sqrt());
        // Each line to the right of a place changes whether it is inside.
        for l in self.lines.iter().filter(|l| (l[1] > y) != (l[4] > y)) {
            let n = (l[0] + l[2] * (y - l[1]) / l[3] - start).ceil().clamp(0.0, out.len() as f32) as usize;
            out[..n].iter_mut().for_each(|o| *o = -*o);
        }
    }

    /// Which way out of it is from there, for the same pixels.
    fn ways(&self, y: f32, x0: i32, soft: f32, deep: &[f32], out: &mut [(f32, f32)]) {
        let start = x0 as f32 + 0.5;
        out.fill((0.0, 0.0));
        let by = 1.0 / soft;
        if self.lines.is_empty() {
            for s in &self.sides {
                let room = s.2 - s.1 * y - s.0 * start;
                for (i, (o, deep)) in out.iter_mut().zip(deep).enumerate() {
                    let w = (1.0 - (room - s.0 * i as i32 as f32 - deep) * by).max(0.0);
                    *o = (o.0 + s.0 * w * w, o.1 + s.1 * w * w);
                }
            }
            return;
        }
        for l in &self.lines {
            let (px, py, long) = (start - l[0], y - l[1], 1.0 / (l[2] * l[2] + l[3] * l[3]).max(1e-12));
            for (i, (o, deep)) in out.iter_mut().zip(deep).enumerate() {
                let px = px + i as i32 as f32;
                let t = ((px * l[2] + py * l[3]) * long).clamp(0.0, 1.0);
                let (x, y) = (l[2] * t - px, l[3] * t - py);
                let d = (x * x + y * y).sqrt();
                let w = (1.0 - (d - deep) * by).max(0.0);
                let w = w * w / d.max(1e-3);
                *o = (o.0 + x * w, o.1 + y * w);
            }
        }
    }

    /// The pixels of a row that may be deeper than `least`, between `x0` and `x1`.
    fn row(&self, y: f32, least: f32, x0: i32, x1: i32) -> (i32, i32) {
        if !self.lines.is_empty() {
            return (x0, x1);
        }
        let (mut a, mut b) = (x0 as f32, x1 as f32);
        for s in &self.sides {
            // s.2 - s.0 * (x + ½) - s.1 * y >= least
            let room = s.2 - s.1 * y - least;
            if s.0 > 1e-6 {
                b = b.min(room / s.0 + 0.5);
            } else if s.0 < -1e-6 {
                a = a.max(room / s.0 - 0.5);
            } else if room < 0.0 {
                return (x0, x0);
            }
        }
        let a = (a as i32).min(x1);
        (a, (b.ceil() as i32).clamp(a, x1))
    }
}

/// What tiles are made of.
struct Floor<'a> {
    /// Where the pattern starts.
    from: Pt,
    middle: bool,
    /// How wide what is between them is, and its color.
    gap: f32,
    between: V4,
    bevel: Option<Bevel>,
    /// Up to so far the color comes from somewhere else, and is brighter or darker.
    shift: f64,
    lightness: f32,
    seed: u32,
    tiles: &'a (dyn Fn([f64; 4]) -> Vec<Tile> + Sync),
}

impl Subject {
    pub(crate) fn mosaic(&self, stop: &Stop, m: &Mosaic) -> Raster {
        let size = m.size.max(2.0);
        let light = Light::real();
        // On whole pixels, so that straight joints are sharp.
        let c = self.center(m.anchor);
        let floor = Floor {
            from: pt(c.x.floor() + 0.5, c.y.floor() + 0.5),
            middle: m.middle,
            gap: m.grout.clamp(0.0, 100.0) / 100.0 * size,
            between: light.load([m.color[0], m.color[1], m.color[2], 255]),
            bevel: Bevel::of(m.bevel, size, m.light),
            shift: m.shift.clamp(0.0, 100.0) as f64 / 100.0 * size as f64,
            lightness: m.lightness.clamp(0.0, 100.0) / 100.0,
            seed: m.seed,
            tiles: &|r| touching(m.shape, size as f64, m.seed, r),
        };
        self.floor(stop, size, &floor)
    }

    pub(crate) fn glass(&self, stop: &Stop, g: &Glass) -> Raster {
        let size = g.size.max(2.0);
        let light = Light::real();
        let floor = Floor {
            from: pt(0.0, 0.0),
            middle: g.middle,
            gap: g.border.clamp(0.0, 100.0) / 100.0 * size,
            between: light.load([g.color[0], g.color[1], g.color[2], 255]),
            bevel: Bevel::of(g.bevel, size, g.light),
            shift: 0.0,
            lightness: 0.0,
            seed: g.seed,
            tiles: &|r| {
                let mut to = vec![];
                // The blog's pictures have pieces as unlike as this makes them.
                cells(size as f64, 0.9, g.seed as u64, r, &mut to);
                to
            },
        };
        self.floor(stop, size, &floor)
    }

    fn floor(&self, stop: &Stop, size: f32, f: &Floor) -> Raster {
        let light = Light::real();
        let whole = self.px.bounds();
        // Large tiles lie in many parts at once: then larger parts make less work.
        let n = (size as usize / (TILE / 2)).clamp(1, 6);
        self.by_tiles(stop, n, false, |r| {
            let (w, h) = (r.w(), r.h());
            let o = pt(r.x0 as f64 - f.from.x, r.y0 as f64 - f.from.y);
            let tiles = (f.tiles)([o.x - 1.0, o.y - 1.0, o.x + w as f64 + 1.0, o.y + h as f64 + 1.0]);
            let mut sum = vec![V4::default(); (w * h) as usize];
            let mut full = vec![0.0f32; sum.len()];
            let (mut row, mut deeps, mut ways) = (vec![], vec![], vec![]);
            for t in tiles {
                if stop.on() {
                    break;
                }
                let pts: Vec<Pt> = t.pts.iter().map(|p| pt(p.x - o.x, p.y - o.y)).collect();
                let cut = Cut::of(&pts);
                let (lo, hi) = ends(&pts);
                let (y0, y1) = ((lo.y - 0.5).floor() as i32, (hi.y + 0.5).ceil() as i32);
                let (x0, x1) = ((lo.x - 0.5).floor() as i32, (hi.x + 0.5).ceil() as i32);
                let wide = (x1 - x0) as usize;
                let gap = f.gap / 2.0;
                // For its color all of it is looked at, or else what of it lies here.
                let rows = if f.middle { y0.max(0)..y1.min(h) } else { y0..y1 };
                deeps.resize(wide * (y1 - y0) as usize, 0.0);
                for y in rows {
                    cut.deep(y as f32 + 0.5, x0, &mut deeps[(y - y0) as usize * wide..][..wide]);
                }
                let chance = scatter(t.key ^ (f.seed as u64) << 20);
                let moved = if f.shift > 0.0 { (((low(chance) as f64 - 0.5) * f.shift).round() as i32, ((high(chance) as f64 - 0.5) * f.shift).round() as i32) } else { (0, 0) };
                // The color of all of it, the gap not counted.
                let mut color = V4::default();
                let mut many = 0.0f32;
                if !f.middle {
                    for y in y0..y1 {
                        let (a, b) = cut.row(y as f32 + 0.5, gap, x0, x1);
                        let py = r.y0 + y + moved.1;
                        if a >= b || py < whole.y0 || py >= whole.y1 {
                            continue;
                        }
                        let (px0, px1) = ((r.x0 + a + moved.0).max(whole.x0), (r.x0 + b + moved.0).min(whole.x1));
                        if px0 >= px1 {
                            continue;
                        }
                        row.resize((px1 - px0) as usize, [0u8; 4]);
                        self.px.read_row(px0, py, &mut row);
                        let from = (y - y0) as usize * wide + (px0 - r.x0 - moved.0 - x0) as usize;
                        for (p, _) in row.iter().zip(&deeps[from..]).filter(|(_, deep)| **deep >= gap) {
                            color = color + light.load(*p);
                            many += 1.0;
                        }
                    }
                }
                if many > 0.0 {
                    color = color * (1.0 / many);
                } else {
                    let m = pts.iter().fold(pt(0.0, 0.0), |a, p| pt(a.x + p.x, a.y + p.y));
                    let n = pts.len() as f64;
                    let (x, y) = (r.x0 + (m.x / n).floor() as i32 + moved.0, r.y0 + (m.y / n).floor() as i32 + moved.1);
                    color = light.load(self.px.get(x.clamp(whole.x0, whole.x1 - 1), y.clamp(whole.y0, whole.y1 - 1)));
                }
                let k = if f.lightness > 0.0 { (f.lightness * (2.0 * low(scatter(chance)) - 1.0)).exp2() } else { 1.0 };
                let alpha = color.0[3];
                for y in y0.max(0)..y1.min(h) {
                    let (a, b) = cut.row(y as f32 + 0.5, -0.5, x0.max(0), x1.min(w));
                    if a >= b {
                        continue;
                    }
                    let deep = &deeps[(y - y0) as usize * wide + (a - x0) as usize..][..(b - a) as usize];
                    let edge = f.bevel.as_ref().filter(|b| deep.iter().any(|d| *d > gap - 0.5 && *d - gap < b.ends.1));
                    if let Some(b) = edge {
                        ways.resize(deep.len(), (0.0, 0.0));
                        cut.ways(y as f32 + 0.5, a, b.soft, deep, &mut ways);
                    }
                    let at = y as usize * w as usize + a as usize;
                    for (i, deep) in deep.iter().enumerate() {
                        let ground = (deep + 0.5).clamp(0.0, 1.0);
                        if ground <= 0.0 {
                            continue;
                        }
                        full[at + i] += ground;
                        if alpha <= 0.0 {
                            continue;
                        }
                        let top = (deep - gap + 0.5).clamp(0.0, ground);
                        let mut shine = k;
                        if let Some(b) = edge.filter(|b| top > 0.0 && deep - gap < b.ends.1) {
                            shine *= 1.0 + (b.shine(ways[i]) - 1.0) * b.at(deep - gap);
                        }
                        let s = &mut sum[at + i];
                        let one = |i: usize| (color.0[i] * shine).min(alpha);
                        *s = *s + V4([one(0), one(1), one(2), alpha]) * top + f.between * (alpha * (ground - top));
                    }
                }
            }
            // Where tiles meet, what they cover of a pixel may be a hair more or less than all of it.
            sum.into_iter().zip(full).map(|(v, f)| light.store(v * (1.0 / f.max(0.01)))).collect()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effect::{tests::{busy, doc, run}, Effect};
    use crate::raster::Raster;

    fn set(shape: Tiling) -> Mosaic {
        Mosaic { shape, size: 24.0, bevel: 0.0, grout: 0.0, color: [128; 3], middle: false, light: 135.0, lightness: 0.0, shift: 0.0, anchor: (0.0, 0.0), seed: 0 }
    }

    /// Every place lies in one tile and in no other, for all shapes and for pieces of glass.
    #[test]
    fn no_gaps() {
        let r = [-310.0, -205.0, 190.0, 260.0];
        let glass = |r| {
            let mut to = vec![];
            cells(24.0, 0.9, 5, r, &mut to);
            to
        };
        for (name, tiles) in Tiling::ALL.map(|s| (s.label(), touching(s, 24.0, 5, r))).into_iter().chain([("glass", glass(r))]) {
            let cuts: Vec<(Pt, Pt, Cut)> = tiles.iter().map(|t| (ends(&t.pts).0, ends(&t.pts).1, Cut::of(&t.pts))).collect();
            let mut h = 1;
            for _ in 0..4000 {
                h = scatter(h);
                let (x, y) = ((r[0] + low(h) as f64 * (r[2] - r[0])).floor(), r[1] + high(h) as f64 * (r[3] - r[1]));
                let deep: Vec<f32> = cuts.iter().filter(|c| x > c.0.x - 1.0 && x < c.1.x + 1.0 && y > c.0.y - 1.0 && y < c.1.y + 1.0).map(|c| {
                    let mut one = [0.0];
                    c.2.deep(y as f32, x as i32, &mut one); // from the middle of a pixel
                    one[0]
                }).collect();
                let (sure, maybe) = (deep.iter().filter(|d| **d > 0.06).count(), deep.iter().filter(|d| **d > -0.06).count());
                assert!(sure <= 1 && maybe >= 1, "{name} at {x}, {y}: {sure} {maybe}");
            }
            let mut keys: Vec<u64> = tiles.iter().map(|t| t.key).collect();
            keys.sort_unstable();
            keys.dedup();
            assert_eq!(keys.len(), tiles.len(), "{name}");
        }
    }

    /// Also where corners lie right on a row of pixels.
    #[test]
    fn every_pixel_once() {
        let d = doc(300, 260, |_, _| [255; 4]);
        for s in Tiling::ALL {
            for (size, at) in [(24.0, 0.0), (24.5, 0.013), (9.0, 0.0), (90.0, -0.2)] {
                let to = run(&d, &Effect::Mosaic(Mosaic { size, anchor: (at, at), ..set(s) }));
                let dark = to.to_pixels().iter().filter(|p| **p != [255; 4]).count();
                assert_eq!(dark, 0, "{} {size}", s.label());
            }
        }
    }

    /// Whichever part of the picture asks for it, a tile is the same.
    #[test]
    fn the_same_from_everywhere() {
        for s in Tiling::ALL {
            let of = |r: [f64; 4]| touching(s, 17.3, 9, r);
            let (all, some) = (of([-200.0, -200.0, 200.0, 200.0]), of([33.0, -71.0, 60.0, -44.0]));
            assert!(!some.is_empty());
            for t in &some {
                let (lo, hi) = ends(&t.pts);
                if lo.x > 60.0 || hi.x < 33.0 || lo.y > -44.0 || hi.y < -71.0 {
                    continue;
                }
                let o = all.iter().find(|o| o.key == t.key).unwrap_or_else(|| panic!("{}", s.label()));
                assert!(o.pts.len() == t.pts.len() && o.pts.iter().zip(&t.pts).all(|(a, b)| (a.x - b.x).abs() + (a.y - b.y).abs() < 1e-6), "{}", s.label());
            }
        }
    }

    #[test]
    fn colors_of_tiles() {
        // An even picture stays as it is, grout aside, also where it is see-through.
        for c in [[200, 120, 33, 255], [200, 120, 33, 90]] {
            let d = doc(150, 140, |_, _| c);
            for s in Tiling::ALL {
                let to = run(&d, &Effect::Mosaic(set(s))).to_pixels();
                assert!(to.iter().all(|p| (0..4).all(|k| p[k].abs_diff(c[k]) <= 1)), "{} {:?}", s.label(), to.iter().find(|p| (0..4).any(|k| p[k].abs_diff(c[k]) > 1)));
                let grout = run(&d, &Effect::Mosaic(Mosaic { grout: 20.0, color: [0, 0, 255], ..set(s) })).to_pixels();
                let blue = grout.iter().filter(|p| p[2] > 200).count() as f64 / grout.len() as f64;
                assert!((0.08..0.7).contains(&blue) && grout.iter().all(|p| p[3] == c[3]), "{} {blue}", s.label());
            }
        }
        // Black and white in equal parts are half the light, not half the number. Four squares
        // meet where the picture has its middle.
        let d = doc(240, 240, |x, y| if (x + y) % 2 == 0 { [0, 0, 0, 255] } else { [255; 4] });
        let to = run(&d, &Effect::Mosaic(set(Tiling::Square)));
        assert!(to.get(130, 130)[0].abs_diff(188) <= 1);
        let d = doc(240, 240, |x, y| if (x - 132).abs() < 2 && (y - 132).abs() < 2 { [255, 0, 0, 255] } else { [0, 200, 0, 255] });
        let to = run(&d, &Effect::Mosaic(Mosaic { middle: true, ..set(Tiling::Square) }));
        assert_eq!((to.get(122, 122), to.get(143, 143), to.get(118, 130)), ([255, 0, 0, 255], [255, 0, 0, 255], [0, 200, 0, 255]));
    }

    #[test]
    fn edges_of_tiles() {
        // The side that faces the light is brighter, the other one darker, the middle neither.
        let d = doc(240, 240, |_, _| [120, 120, 120, 255]);
        let near = |r: &Raster, dx: i32, dy: i32| r.get(140 + dx, 140 + dy)[0];
        let to = run(&d, &Effect::Mosaic(Mosaic { size: 40.0, bevel: 50.0, light: 90.0, ..set(Tiling::Square) }));
        assert!(near(&to, 0, -17) > 130 && near(&to, 0, 17) < 110 && near(&to, 0, 0) == 120, "{} {}", near(&to, 0, -17), near(&to, 0, 17));
        let to = run(&d, &Effect::Mosaic(Mosaic { size: 40.0, bevel: 50.0, light: 0.0, ..set(Tiling::Square) }));
        assert!(near(&to, 17, 0) > 130 && near(&to, -17, 0) < 110);
        // Uneven: each tile another brightness, all of it the same on average.
        let to = run(&d, &Effect::Mosaic(Mosaic { lightness: 50.0, ..set(Tiling::Square) })).to_pixels();
        let mean = to.iter().map(|p| p[0] as f64).sum::<f64>() / to.len() as f64;
        assert!(to.iter().any(|p| p[0] > 135) && to.iter().any(|p| p[0] < 105) && (mean - 120.0).abs() < 6.0, "{mean}");
        let glass = Glass { size: 20.0, middle: false, border: 15.0, bevel: 0.0, light: 135.0, color: [0; 3], seed: 0 };
        let of = |g: Glass| run(&d, &Effect::StainedGlass(g)).to_pixels();
        let lead = |p: &[crate::Px]| p.iter().filter(|p| p[0] < 60).count() as f64 / p.len() as f64;
        let (a, b, none) = (of(glass.clone()), of(Glass { seed: 1, ..glass.clone() }), of(Glass { border: 0.0, ..glass }));
        assert!((0.15..0.35).contains(&lead(&a)) && a != b && lead(&none) == 0.0, "{}", lead(&a));
    }

    #[test]
    fn moved_tiles() {
        let d = busy(300, 200);
        let of = |m: Mosaic| run(&d, &Effect::Mosaic(m)).to_pixels();
        let even = of(set(Tiling::Hexagon));
        let moved = of(Mosaic { shift: 100.0, ..set(Tiling::Hexagon) });
        assert!(even != moved && moved == of(Mosaic { shift: 100.0, ..set(Tiling::Hexagon) }));
        assert!(moved != of(Mosaic { shift: 100.0, seed: 1, ..set(Tiling::Hexagon) }) && even == of(Mosaic { seed: 1, ..set(Tiling::Hexagon) }));
        // The anchor takes the whole pattern along.
        assert!(even != of(Mosaic { anchor: (0.05, 0.0), ..set(Tiling::Hexagon) }));
    }
}
