//! Finding pixels of about the same colour: next to each other from where you click, or
//! everywhere. The Paint Bucket and the Magic Wand are both made of this.

use crate::coverage::Mask;
use crate::geom::{pt, Pt, Rect};
use crate::Px;
use rayon::prelude::*;

/// Colours near enough to one colour.
#[derive(Clone, Copy, Debug)]
pub struct Like {
    to: [f32; 4],
    limit: f32,
    straight: bool,
}

impl Like {
    /// `tolerance` 0 is exactly this colour, 1 is any. Unless `straight`, see-through pixels
    /// are alike whatever colour they'd have.
    pub fn new(px: Px, tolerance: f64, straight: bool) -> Like {
        let t = tolerance as f32 * 255.0;
        Like { to: parts(px, straight), limit: t * t * 4.0 + 0.01, straight }
    }

    #[inline]
    pub fn is(&self, p: Px) -> bool {
        let q = parts(p, self.straight);
        let d: f32 = (0..4).map(|i| (q[i] - self.to[i]) * (q[i] - self.to[i])).sum();
        d <= self.limit
    }
}

#[inline]
fn parts(p: Px, straight: bool) -> [f32; 4] {
    let k = if straight { 1.0 } else { p[3] as f32 / 255.0 };
    [p[0] as f32 * k, p[1] as f32 * k, p[2] as f32 * k, p[3] as f32]
}

/// The pixels found.
#[derive(Debug)]
pub struct Found {
    w: usize,
    h: usize,
    /// One for each pixel of the picture: 1 is in.
    hits: Vec<u8>,
    pub area: Rect,
}

/// `row(y, out)` gives the pixels to look at. `within` keeps it inside what is selected.
pub fn find(w: u32, h: u32, row: impl Fn(i32, &mut [Px]) + Sync, at: (i32, i32), like: Like, everywhere: bool, within: Option<&Mask>) -> Found {
    let (w, h) = (w as usize, h as usize);
    let mut hits = vec![0u8; w * h];
    hits.par_chunks_mut(w).enumerate().for_each_init(
        || (vec![[0u8; 4]; w], vec![0u8; w]),
        |(px, sel), (y, out)| {
            row(y as i32, px);
            // Neighbours are mostly the very same colour.
            let (mut last, mut was) = (px[0], like.is(px[0]));
            for (o, p) in out.iter_mut().zip(px.iter()) {
                if *p != last {
                    (last, was) = (*p, like.is(*p));
                }
                *o = was as u8;
            }
            if let Some(m) = within {
                m.read_row(0, y as i32, sel);
                out.iter_mut().zip(sel.iter()).for_each(|(o, s)| *o &= (*s > 0) as u8);
            }
        },
    );
    let mut found = Found { w, h, hits, area: Rect::EMPTY };
    if everywhere {
        found.measure();
    } else {
        found.spread(at);
    }
    found
}

impl Found {
    /// The pixels of a picture as big as `all` that `hit` says yes to.
    pub fn those(all: Rect, hit: impl Fn(i32, i32) -> bool + Sync) -> Found {
        let (w, h) = (all.w() as usize, all.h() as usize);
        let mut hits = vec![0u8; w * h];
        hits.par_chunks_mut(w.max(1)).enumerate().for_each(|(y, row)| row.iter_mut().enumerate().for_each(|(x, o)| *o = hit(x as i32, y as i32) as u8));
        let mut f = Found { w, h, hits, area: Rect::EMPTY };
        f.measure();
        f
    }

    #[inline]
    fn has(&self, x: i32, y: i32) -> bool {
        x >= 0 && y >= 0 && (x as usize) < self.w && (y as usize) < self.h && self.hits[y as usize * self.w + x as usize] == 1
    }

    pub fn is_empty(&self) -> bool {
        self.area.is_empty()
    }

    fn measure(&mut self) {
        let w = self.w;
        self.area = self
            .hits
            .par_chunks(w.max(1))
            .enumerate()
            .filter_map(|(y, r)| {
                let a = r.iter().position(|v| *v == 1)?;
                let b = r.iter().rposition(|v| *v == 1)?;
                Some(Rect::new(a as i32, y as i32, b as i32 + 1, y as i32 + 1))
            })
            .reduce(|| Rect::EMPTY, Rect::or);
    }

    /// Keeps only what can be reached from `at`, stepping sideways, up and down.
    fn spread(&mut self, at: (i32, i32)) {
        const REACHED: u8 = 2;
        let (w, h) = (self.w, self.h);
        let mut todo = vec![(at.0 as usize, at.1 as usize)];
        while let Some((x, y)) = todo.pop() {
            let row = &mut self.hits[y * w..][..w];
            if row[x] != 1 {
                continue;
            }
            let from = row[..x].iter().rposition(|v| *v != 1).map_or(0, |i| i + 1);
            let to = row[x..].iter().position(|v| *v != 1).map_or(w, |i| x + i);
            row[from..to].fill(REACHED);
            self.area = self.area.or(Rect::new(from as i32, y as i32, to as i32, y as i32 + 1));
            for ny in [y.wrapping_sub(1), y + 1] {
                if ny < h {
                    let next = &self.hits[ny * w..][..w];
                    let mut inside = false;
                    for nx in from..to {
                        let hit = next[nx] == 1;
                        if hit && !inside {
                            todo.push((nx, ny));
                        }
                        inside = hit;
                    }
                }
            }
        }
        self.hits.par_iter_mut().for_each(|v| *v = (*v == REACHED) as u8);
    }

    /// The lines round it, along the edges of the pixels.
    pub fn contours(&self) -> Vec<Vec<Pt>> {
        let a = self.area;
        let aw = a.w() as usize;
        // The left side of a pixel, once it has been walked along.
        let mut walked = vec![false; aw * a.h() as usize];
        let mut out = vec![];
        for y in a.y0..a.y1 {
            let row = &self.hits[y as usize * self.w..][a.x0 as usize..a.x1 as usize];
            let mut left = 0;
            for (x, hit) in (a.x0..).zip(row) {
                let begins = *hit > left;
                left = *hit;
                if !begins || walked[(y - a.y0) as usize * aw + (x - a.x0) as usize] {
                    continue;
                }
                // Up along its left side, with the inside always on the right hand.
                let start = (x, y + 1, 0, -1);
                let (mut vx, mut vy, mut dx, mut dy) = start;
                let mut ring = vec![];
                loop {
                    if (dx, dy) == (0, -1) {
                        walked[(vy - 1 - a.y0) as usize * aw + (vx - a.x0) as usize] = true;
                    }
                    vx += dx;
                    vy += dy;
                    // The two pixels ahead, on the right hand and on the left.
                    let cell = |side: i32| (vx + (dx - dy * side - 1).div_euclid(2), vy + (dy + dx * side - 1).div_euclid(2));
                    let (r, l) = (cell(1), cell(-1));
                    let turn = if !self.has(r.0, r.1) { 1 } else if self.has(l.0, l.1) { -1 } else { 0 };
                    if turn != 0 {
                        ring.push(pt(vx as f64, vy as f64));
                        (dx, dy) = (-dy * turn, dx * turn);
                    }
                    if (vx, vy, dx, dy) == start {
                        break;
                    }
                }
                out.push(ring);
            }
        }
        out
    }

    /// What to fill. `smooth` fades the stairs along slanted edges outwards.
    pub fn mask(&self, smooth: bool) -> Mask {
        let grown = self.area.grow(1).and(Rect::new(0, 0, self.w as i32, self.h as i32));
        let soft = smooth.then(|| self.contours()).filter(|c| c.iter().map(Vec::len).sum::<usize>() < 3_000_000);
        let soft = soft.map(|c| Mask::fill(&c.iter().map(|r| soften(r)).collect::<Vec<_>>(), grown, true));
        let gw = grown.w() as usize;
        let mut cov = vec![0u8; gw * grown.h() as usize];
        cov.par_chunks_mut(gw.max(1)).enumerate().for_each(|(i, out)| {
            let y = grown.y0 + i as i32;
            if let Some(m) = &soft {
                m.read_row(grown.x0, y, out);
            }
            let row = &self.hits[y as usize * self.w + grown.x0 as usize..][..gw];
            out.iter_mut().zip(row).for_each(|(o, v)| *o |= 255 * v);
        });
        Mask::of(grown, cov)
    }
}

/// Takes the stairs out of a slanted edge: a step one pixel high between two runs becomes a
/// slope over half of the shorter run on either side. Real corners stay.
fn soften(ring: &[Pt]) -> Vec<Pt> {
    let n = ring.len();
    let at = |i: usize| ring[i % n];
    let len = |i: usize| at(i).dist(at(i + 1));
    let turn = |i: usize| {
        let (a, b, c) = (at(i + n - 1), at(i), at(i + 1));
        (b.x - a.x) * (c.y - b.y) - (b.y - a.y) * (c.x - b.x) > 0.0
    };
    // Edge i runs from corner i to corner i + 1.
    let step = |i: usize| len(i) == 1.0 && turn(i % n) != turn((i + 1) % n);
    let cut = |i: usize| len(i + n - 1).min(len(i + 1)) / 2.0;
    let mut out = vec![];
    for i in 0..n {
        let (before, after) = (step(i + n - 1), step(i));
        if !before && !after {
            out.push(at(i));
            continue;
        }
        // How far back along the edge that ends here, and on along the one that starts here.
        let back = if before { 0.5 } else { cut(i) };
        let on = if after { 0.5 } else { cut(i + n - 1) };
        let (p, q, r) = (at(i + n - 1), at(i), at(i + 1));
        out.push(q.lerp(p, back / p.dist(q)));
        out.push(q.lerp(r, on / q.dist(r)));
    }
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: Px = [255; 4];
    const K: Px = [0, 0, 0, 255];

    /// A little picture: `#` is black, `.` white.
    fn look(rows: &[&str], at: (i32, i32), tolerance: f64, everywhere: bool) -> Found {
        let px: Vec<Vec<Px>> = rows.iter().map(|r| r.bytes().map(|b| if b == b'#' { K } else { W }).collect()).collect();
        let like = Like::new(px[at.1 as usize][at.0 as usize], tolerance, false);
        find(rows[0].len() as u32, rows.len() as u32, |y, out| out.copy_from_slice(&px[y as usize]), at, like, everywhere, None)
    }

    fn count(f: &Found) -> usize {
        f.hits.iter().map(|v| *v as usize).sum()
    }

    const RING: [&str; 6] = ["......", ".####.", ".#..#.", ".#..#.", ".####.", "....#."];

    #[test]
    fn spreading_and_everywhere() {
        let f = look(&RING, (2, 2), 0.3, false);
        assert_eq!((count(&f), f.area), (4, Rect::new(2, 2, 4, 4)));
        assert_eq!(count(&look(&RING, (0, 0), 0.3, false)), 19);
        assert_eq!(count(&look(&RING, (0, 0), 0.3, true)), 23);
        assert_eq!(count(&look(&RING, (0, 0), 1.0, false)), 36);
        // Corners touching isn't next to each other.
        assert_eq!(count(&look(&["#.", ".#"], (0, 0), 0.0, false)), 1);
    }

    #[test]
    fn lines_round_it_fill_back_to_the_same() {
        for (at, all) in [((1, 1), false), ((0, 0), false), ((0, 0), true), ((4, 5), true)] {
            let f = look(&RING, at, 0.2, all);
            let c = f.contours();
            let m = Mask::fill(&c, Rect::sized(6, 6), true);
            for y in 0..6 {
                for x in 0..6 {
                    assert_eq!(m.get(x, y) == 255, f.has(x, y), "{at:?} {x} {y}");
                }
            }
        }
        // Outside and the hole.
        assert_eq!(look(&RING, (1, 1), 0.2, false).contours().len(), 2);
        let f = look(&["#.", ".#"], (0, 0), 0.0, true);
        assert_eq!(f.contours().len(), 2);
    }

    #[test]
    fn slanted_edges_fade_and_straight_ones_dont() {
        // Two across for one down.
        let rows: Vec<String> = (0..20).map(|y| (0..40).map(|x| if x < 2 * y { '#' } else { '.' }).collect()).collect();
        let rows: Vec<&str> = rows.iter().map(|r| r.as_str()).collect();
        let f = look(&rows, (0, 10), 0.2, false);
        let (hard, soft) = (f.mask(false), f.mask(true));
        assert_eq!((hard.get(19, 10), hard.get(20, 10)), (255, 0));
        assert!(soft.get(19, 10) == 255 && (40..90).contains(&soft.get(20, 10)) && soft.get(22, 10) == 0, "{}", soft.get(20, 10));
        let square = look(&RING, (1, 1), 0.2, false).mask(true);
        assert_eq!((square.get(0, 1), square.get(1, 1), square.get(1, 0)), (0, 255, 0));
    }

    #[test]
    fn see_through_is_alike_unless_straight() {
        let clear = |straight| Like::new([0; 4], 0.0, straight).is([255, 10, 10, 0]);
        assert!(clear(false) && !clear(true));
        let grey = [128, 128, 128, 255];
        assert!(Like::new(W, 0.5, false).is(grey) && !Like::new(W, 0.4, false).is(grey) && Like::new(W, 1.0, false).is([0; 4]));
    }
}
