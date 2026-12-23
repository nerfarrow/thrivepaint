//! One picture for all that is painted: every triangle with more than one color gets a piece of it
//! to itself. Its corners are in the middle of pixels, and round it the colors go on for one more, so
//! that nothing of the neighbours shows along its edges.

use super::{super::fill::Surface, STOPPED};
use crate::{effect::Stop, Px};
use rayon::prelude::*;

pub struct Atlas {
    pub w: u32,
    pub h: u32,
    pub px: Vec<Px>,
    /// Where the corners of each triangle are, to the right and up, from 0 to 1.
    pub uv: Vec<[[f32; 2]; 3]>,
    /// The same for each single color.
    pub flat: Vec<[f32; 2]>,
}

/// Pixels round each piece that only go on with what is at its edge.
const ROUND: usize = 1;

pub fn of(on: &Surface, faces: &[u32], flat: &[Px], most: u32, stop: &Stop) -> Result<Atlas, String> {
    let most = most.max(64) as usize;
    let counts: Vec<(usize, usize)> = faces.par_iter().map(|f| {
        let s = on.paint.grid.sheet(*f as usize);
        let (w, h) = s.counts();
        // A picture that lies below the paint can be finer than that.
        let (skin, uv) = (&on.solid.looks[on.solid.faces[*f as usize].look as usize].skin, on.solid.uv.get(*f as usize));
        let k = match (skin, uv) {
            (Some(skin), Some(uv)) if on.owns(*f as usize) => (skin.places(uv) / (w * h) as f32).sqrt().clamp(1.0, 8.0),
            _ => 1.0,
        };
        ((w as f32 * k) as usize, (h as f32 * k) as usize)
    }).collect();
    let mut k = 1.0;
    let (at, w, h, sizes) = loop {
        // One more each way, as the corners are in the middle of pixels and not at their edges.
        let one = |n: usize| if n == 1 { 2 } else { ((n as f64 * k) as usize + 1).max(2) };
        let mut sizes: Vec<(usize, usize)> = counts.iter().map(|(w, h)| (one(*w) + 2 * ROUND, one(*h) + 2 * ROUND)).collect();
        sizes.extend(flat.iter().map(|_| (2 + 2 * ROUND, 2 + 2 * ROUND)));
        if let Some((at, w, h)) = packed(&sizes, most) {
            break (at, w, h, sizes);
        }
        k *= 0.85;
        if k < 1e-3 || stop.on() {
            return Err(if stop.on() { STOPPED } else { "it has too many triangles for a picture that size" }.into());
        }
    };
    let mut px = vec![[0u8, 0, 0, 255]; w * h];
    // Each row of the picture goes to one thread at a time: what is in it, from the left.
    let mut rows: Vec<Vec<u32>> = vec![vec![]; h];
    for (i, (_, y)) in at.iter().enumerate() {
        (*y..*y + sizes[i].1).for_each(|y| rows[y].push(i as u32));
    }
    px.par_chunks_mut(w).zip(rows).enumerate().for_each(|(y, (row, has))| {
        if stop.on() {
            return;
        }
        for i in has {
            let i = i as usize;
            let ((x0, y0), (wide, high)) = (at[i], sizes[i]);
            let to = &mut row[x0..x0 + wide];
            let Some(f) = faces.get(i).map(|f| *f as usize) else {
                to.fill(flat[i - faces.len()]);
                continue;
            };
            let s = on.paint.grid.sheet(f);
            let one = |v: usize, n: usize| (v as f32 - ROUND as f32) / (n - 2 * ROUND - 1) as f32;
            let t = one(y - y0, high).clamp(0.0, 1.0);
            for (x, o) in to.iter_mut().enumerate() {
                *o = on.at(f, s.weights(s.onto((one(x, wide).clamp(0.0, 1.0), t))));
            }
        }
    });
    if stop.on() {
        return Err(STOPPED.into());
    }
    let place = |i: usize, (s, t): (f32, f32)| {
        let ((x, y), (wide, high)) = (at[i], sizes[i]);
        let one = |v: f32, from: usize, n: usize, all: usize| (from as f32 + ROUND as f32 + 0.5 + v * (n - 2 * ROUND - 1) as f32) / all as f32;
        [one(s, x, wide, w), 1.0 - one(t, y, high, h)]
    };
    let uv = faces.par_iter().enumerate().map(|(i, f)| on.paint.grid.sheet(*f as usize).corners().map(|c| place(i, c))).collect();
    let flat = (0..flat.len()).map(|i| place(faces.len() + i, (0.5, 0.5))).collect();
    Ok(Atlas { w: w as u32, h: h as u32, px, uv, flat })
}

/// Puts them side by side in rows, the highest first. `None` if they don't fit.
fn packed(sizes: &[(usize, usize)], most: usize) -> Option<(Vec<(usize, usize)>, usize, usize)> {
    let mut order: Vec<usize> = (0..sizes.len()).collect();
    order.par_sort_unstable_by_key(|i| (usize::MAX - sizes[*i].1, usize::MAX - sizes[*i].0, *i));
    let all: usize = sizes.iter().map(|s| s.0 * s.1).sum();
    let widest = sizes.iter().map(|s| s.0).max().unwrap_or(1);
    let mut w = ((all as f64).sqrt() as usize).max(widest).next_power_of_two().max(16);
    while w <= most {
        let mut at = vec![(0, 0); sizes.len()];
        let (mut x, mut y, mut high) = (0, 0, 0);
        for i in &order {
            let s = sizes[*i];
            if x + s.0 > w {
                (x, y, high) = (0, y + high, 0);
            }
            at[*i] = (x, y);
            (x, high) = (x + s.0, high.max(s.1));
        }
        let h = (y + high).next_multiple_of(4);
        if h <= most {
            return Some((at, w, h));
        }
        w *= 2;
    }
    None
}
