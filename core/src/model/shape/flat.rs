//! What is drawn on a layer as a solid: its outline becomes a wall, and its colors stay on it.

use super::{ask, Mesh, STOPPED};
use crate::{
    effect::Stop,
    geom::Rect,
    model::{Look, Model, More, Skin, Solid},
    raster::Raster,
    Px,
};
use std::sync::Arc;

/// How large it gets at first: its longer side and how thick it is, in millimeters.
const SIZE: (f64, f64) = (100.0, 5.0);
/// So far an outline may be from where it was drawn, in pixels.
const NEAR: f64 = 0.3;
/// With more corners it isn't a shape any more but a noise.
const MANY: usize = 400_000;

type Ring = Vec<[f64; 2]>;

/// The outlines of what is at least half there, in pixels. Going along one, what is there is on the left,
/// so outer ones go against the clock and holes with it.
pub fn outlines(px: &Raster) -> Vec<Ring> {
    let area = filled(px);
    if area.is_empty() {
        return vec![];
    }
    // With one row and column of nothing all round.
    let (w, h) = (area.w() as usize + 2, area.h() as usize + 2);
    let row = |y: usize, to: &mut Vec<u8>| {
        to.clear();
        to.resize(w, 0);
        if (1..h - 1).contains(&y) {
            let mut line = vec![[0; 4]; w - 2];
            px.read_row(area.x0, area.y0 + y as i32 - 1, &mut line);
            line.iter().zip(&mut to[1..]).for_each(|(p, o)| *o = p[3]);
        }
    };
    // From one line between two pixels that it crosses to the next: across ones are even, upright ones odd.
    let mut steps: Vec<(u64, u64, [f64; 2])> = vec![];
    let (mut above, mut below) = (vec![], vec![]);
    row(0, &mut above);
    let between = |a: u8, b: u8| (127.5 - a as f64) / (b as f64 - a as f64);
    for y in 0..h - 1 {
        row(y + 1, &mut below);
        for x in 0..w - 1 {
            let (tl, tr, br, bl) = (above[x], above[x + 1], below[x + 1], below[x]);
            let inside = [tl, tr, br, bl].iter().enumerate().map(|(i, v)| ((*v > 127) as u8) << i).sum::<u8>();
            if inside == 0 || inside == 15 {
                continue;
            }
            let id = |x: usize, y: usize, upright: u64| (y * w + x) as u64 * 2 + upright;
            let top = || (id(x, y, 0), [x as f64 + between(tl, tr), y as f64]);
            let bottom = || (id(x, y + 1, 0), [x as f64 + between(bl, br), y as f64 + 1.0]);
            let left = || (id(x, y, 1), [x as f64, y as f64 + between(tl, bl)]);
            let right = || (id(x + 1, y, 1), [x as f64 + 1.0, y as f64 + between(tr, br)]);
            let mut go = |a: (u64, [f64; 2]), b: (u64, [f64; 2])| steps.push((a.0, b.0, a.1));
            let joined = tl as u32 + tr as u32 + br as u32 + bl as u32 > 510;
            match inside {
                1 => go(left(), top()),
                2 => go(top(), right()),
                4 => go(right(), bottom()),
                8 => go(bottom(), left()),
                3 => go(left(), right()),
                6 => go(top(), bottom()),
                12 => go(right(), left()),
                9 => go(bottom(), top()),
                7 => go(left(), bottom()),
                14 => go(top(), left()),
                13 => go(right(), top()),
                11 => go(bottom(), right()),
                5 if joined => {
                    go(left(), bottom());
                    go(right(), top());
                }
                5 => {
                    go(left(), top());
                    go(right(), bottom());
                }
                _ if joined => {
                    go(top(), left());
                    go(bottom(), right());
                }
                _ => {
                    go(top(), right());
                    go(bottom(), left());
                }
            }
        }
        std::mem::swap(&mut above, &mut below);
    }
    steps.sort_unstable_by_key(|s| s.0);
    let mut used = vec![false; steps.len()];
    let mut rings = vec![];
    // The middle of a pixel is half a one from its edge, and there is one more at each side.
    let place = |p: [f64; 2]| [p[0] + area.x0 as f64 - 0.5, p[1] + area.y0 as f64 - 0.5];
    for first in 0..steps.len() {
        let (mut ring, mut i) = (vec![], first);
        while !used[i] {
            used[i] = true;
            ring.push(place(steps[i].2));
            i = steps.binary_search_by_key(&steps[i].1, |s| s.0).expect("every one goes on");
        }
        let ring = plain(ring);
        // Specks smaller than a pixel or two are none.
        if ring.len() > 2 && around(&ring).abs() > 1.5 {
            rings.push(ring);
        }
    }
    rings
}

fn filled(px: &Raster) -> Rect {
    let b = px.bounds();
    let mut row = vec![[0; 4]; b.w() as usize];
    let mut r = Rect::EMPTY;
    for y in b.y0..b.y1 {
        px.read_row(b.x0, y, &mut row);
        if let (Some(a), Some(z)) = (row.iter().position(|p| p[3] > 127), row.iter().rposition(|p| p[3] > 127)) {
            r = r.or(Rect::new(a as i32, y, z as i32 + 1, y + 1));
        }
    }
    r
}

/// The area in it; holes are below zero.
fn around(r: &Ring) -> f64 {
    -(0..r.len()).map(|i| (r[i], r[(i + 1) % r.len()])).map(|(a, b)| a[0] * b[1] - a[1] * b[0]).sum::<f64>() / 2.0
}

/// Without the points that are nearly on the line between others.
fn plain(r: Ring) -> Ring {
    if r.len() < 4 {
        return r;
    }
    // Begins at a corner, as far as there is one: the one farthest from the first, and the one farthest from that.
    let far = |from: usize| (0..r.len()).max_by(|a, b| off(r[*a], r[from], r[from]).total_cmp(&off(r[*b], r[from], r[from]))).expect("some");
    let a = far(0);
    let b = far(a);
    let turned: Ring = (0..=r.len()).map(|i| r[(a + i) % r.len()]).collect();
    let mut keep = vec![false; turned.len()];
    let half = (b + r.len() - a) % r.len();
    let mut todo = vec![(0, half), (half, r.len())];
    while let Some((i, j)) = todo.pop() {
        (keep[i], keep[j]) = (true, true);
        if let Some(k) = (i + 1..j).max_by(|x, y| off(turned[*x], turned[i], turned[j]).total_cmp(&off(turned[*y], turned[i], turned[j]))) {
            if off(turned[k], turned[i], turned[j]) > NEAR * NEAR {
                todo.extend([(i, k), (k, j)]);
            }
        }
    }
    (0..r.len()).filter(|i| keep[*i]).map(|i| turned[i]).collect()
}

/// How far `p` is from the line between two points, times itself.
fn off(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (d, e) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
    let l = d[0] * d[0] + d[1] * d[1];
    let t = if l > 0.0 { ((e[0] * d[0] + e[1] * d[1]) / l).clamp(0.0, 1.0) } else { 0.0 };
    let q = [e[0] - t * d[0], e[1] - t * d[1]];
    q[0] * q[0] + q[1] * q[1]
}

/// A layer as a solid, lying on its back.
pub fn solid(px: &Raster, stop: &Stop) -> Result<Solid, String> {
    let rings = outlines(px);
    if rings.is_empty() {
        return Err("There is nothing on this layer that a 3D model could be made of. Draw or write something on an empty layer first.".into());
    }
    if rings.iter().map(Vec::len).sum::<usize>() > MANY {
        return Err("There are too many small spots on this layer for one 3D model.".into());
    }
    if stop.on() {
        return Err(STOPPED.into());
    }
    // As a model has it: up is up.
    let flat: Vec<Ring> = rings.iter().map(|r| r.iter().map(|p| [p[0], -p[1]]).collect()).collect();
    let faces = ask::triangles(&flat, stop)?;
    let all: Ring = flat.concat();
    let of = |k: usize, f: fn(f64, f64) -> f64, none: f64| all.iter().map(|p| p[k]).fold(none, f);
    let (lo, hi) = ([of(0, f64::min, f64::MAX), of(1, f64::min, f64::MAX)], [of(0, f64::max, f64::MIN), of(1, f64::max, f64::MIN)]);
    let k = SIZE.0 / (hi[0] - lo[0]).max(hi[1] - lo[1]);
    let n = all.len() as u32;
    let mut mesh = Mesh::default();
    for z in [0.0, SIZE.1] {
        mesh.points.extend(all.iter().map(|p| [(p[0] - (lo[0] + hi[0]) / 2.0) * k, (p[1] - (lo[1] + hi[1]) / 2.0) * k, z]));
    }
    for f in &faces {
        mesh.faces.extend([[f[0], f[2], f[1]], f.map(|i| i + n)]);
    }
    let mut first = 0;
    for r in &flat {
        let m = r.len() as u32;
        for i in 0..m {
            let (a, b) = (first + i, first + (i + 1) % m);
            mesh.faces.extend([[a, b, b + n], [a, b + n, a + n]]);
        }
        first += m;
    }
    let mut m = Model { points: mesh.points.iter().map(|p| p.map(|v| v as f32)).collect(), unit: "mm", ..Model::default() };
    let area = Rect::new(lo[0].floor() as i32, (-hi[1]).floor() as i32, hi[0].ceil() as i32, (-lo[1]).ceil() as i32).and(px.bounds());
    let (look, skinned) = look(px, area);
    let look = m.look(look);
    let uv = |i: u32| {
        let p = all[(i % n) as usize];
        [((p[0] - area.x0 as f64) / area.w() as f64) as f32, (1.0 - (-p[1] - area.y0 as f64) / area.h() as f64) as f32]
    };
    for f in &mesh.faces {
        m.face(*f, look, More { uv: skinned.then(|| f.map(uv)), ..More::default() });
    }
    Solid::of(m)
}

/// One color, or a picture of all of them.
fn look(px: &Raster, area: Rect) -> (Look, bool) {
    let (w, h) = (area.w() as usize, area.h() as usize);
    let mut all = vec![[0; 4]; w * h];
    for (y, row) in all.chunks_mut(w).enumerate() {
        px.read_row(area.x0, area.y0 + y as i32, row);
    }
    let mut there = all.iter().filter(|p| p[3] > 127).map(|p| [p[0], p[1], p[2]]);
    let first = there.next().unwrap_or([0; 3]);
    if there.all(|p| p == first) {
        return (Look { color: Some([first[0], first[1], first[2], 255]), skin: None }, false);
    }
    // What isn't quite there at the edge has the color of what is beside it.
    all.iter_mut().for_each(|p| if p[3] < 128 { *p = [0; 4] } else { p[3] = 255 });
    for _ in 0..6 {
        let was = all.clone();
        for i in (0..all.len()).filter(|i| was[*i][3] == 0) {
            let (x, y) = ((i % w) as i32, (i / w) as i32);
            let near: Vec<Px> = [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().map(|d| (x + d.0, y + d.1)).filter(|p| p.0 >= 0 && p.1 >= 0 && p.0 < w as i32 && p.1 < h as i32).map(|p| was[p.1 as usize * w + p.0 as usize]).filter(|p| p[3] > 0).collect();
            if !near.is_empty() {
                all[i] = std::array::from_fn(|k| (near.iter().map(|p| p[k] as usize).sum::<usize>() / near.len()) as u8);
            }
        }
    }
    all.iter_mut().for_each(|p| p[3] = 255);
    (Look { color: Some([255; 4]), skin: Some(Arc::new(Skin::new(w as u32, h as u32, all))) }, true)
}
