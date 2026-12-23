//! What color new surfaces get: the one that is round them. What hangs together gets one color, the one
//! that is there along most of its edge. Is that on top of a hole another one than below it, the one at the
//! place that was clicked counts.

use super::{
    add, by, dot,
    put::{weights, Of, Source},
    sub, Mesh,
};
use crate::{
    model::{fill::Surface, Look},
    Px,
};
use rayon::prelude::*;
use std::collections::{BTreeMap, HashMap};

/// The color that was clicked is taken if this much of the edge has it.
const ENOUGH: f64 = 0.3;
/// So many places are looked at along each edge.
const PLACES: usize = 5;

fn edges(f: [u32; 3]) -> [[u32; 2]; 3] {
    [[f[0], f[1]], [f[1], f[2]], [f[2], f[0]]].map(|[a, b]| [a.min(b), a.max(b)])
}

/// Gives the new ones of these triangles a look, and puts it to the `looks` if it isn't there yet. `there`
/// is what the model looked like, `clicked` the color at the place where it was done, if it has any there.
pub fn color(there: &Surface, sources: &[Source], mesh: &Mesh, of: &mut [Of], looks: &mut Vec<Look>, clicked: Option<Px>) {
    let new: Vec<u32> = (0..of.len() as u32).filter(|i| matches!(of[*i as usize], Of::New(_))).collect();
    if new.is_empty() {
        return;
    }
    // Which of the new ones has an edge, and which of them hang together by one.
    let mut up: Vec<u32> = (0..new.len() as u32).collect();
    fn top(up: &mut [u32], mut i: u32) -> u32 {
        while up[i as usize] != i {
            up[i as usize] = up[up[i as usize] as usize];
            i = up[i as usize];
        }
        i
    }
    let mut on: HashMap<[u32; 2], u32> = HashMap::with_capacity(new.len() * 3);
    let mut point = vec![false; mesh.points.len()];
    for (k, i) in new.iter().enumerate() {
        for e in edges(mesh.faces[*i as usize]) {
            e.iter().for_each(|p| point[*p as usize] = true);
            match on.get(&e) {
                Some(o) => {
                    let (a, b) = (top(&mut up, *o), top(&mut up, k as u32));
                    up[b as usize] = a;
                }
                None => drop(on.insert(e, k as u32)),
            }
        }
    }
    // What is along them, and how far.
    let along: Vec<(u32, Option<Px>, f64)> = (0..of.len()).into_par_iter().flat_map_iter(|i| {
        let mut v = vec![];
        if let Of::Old(s, old) = of[i] {
            let s = &sources[s as usize];
            if std::ptr::eq(s.solid, there.solid) {
                for e in edges(mesh.faces[i]).into_iter().filter(|e| point[e[0] as usize] && point[e[1] as usize]) {
                    let Some(k) = on.get(&e) else { continue };
                    let [a, b] = e.map(|p| mesh.points[p as usize]);
                    let d = sub(b, a);
                    let t = s.corners(old as usize);
                    let long = dot(d, d).sqrt() / PLACES as f64;
                    v.extend((0..PLACES).map(|n| (*k, there.given(old as usize, weights(t, add(a, by(d, (n as f64 + 0.5) / PLACES as f64)))), long)));
                }
            }
        }
        v
    }).collect();
    // Nearly the same color is the same one: paint is soft at its rim.
    type Shares = BTreeMap<Option<[u8; 3]>, (f64, BTreeMap<Option<Px>, f64>)>;
    let mut all: BTreeMap<u32, Shares> = BTreeMap::new();
    let like = |c: Option<Px>| c.map(|c| [c[0] >> 4, c[1] >> 4, c[2] >> 4]);
    for (k, c, long) in along {
        let like = all.entry(top(&mut up, k)).or_default().entry(like(c)).or_default();
        like.0 += long;
        *like.1.entry(c).or_default() += long;
    }
    let most: BTreeMap<u32, Option<Px>> = all.into_iter().filter_map(|(k, mut v)| {
        let long: f64 = v.values().map(|v| v.0).sum();
        let here = like(clicked);
        let enough = v.get(&here).is_some_and(|v| v.0 >= ENOUGH * long);
        let one = if enough { v.remove(&here) } else { v.into_values().max_by(|a, b| a.0.total_cmp(&b.0)) }?;
        Some((k, one.1.into_iter().max_by(|a, b| a.1.total_cmp(&b.1))?.0))
    }).collect();
    for (k, i) in new.iter().enumerate() {
        let c = most.get(&top(&mut up, k as u32)).copied().unwrap_or(clicked);
        let at = looks.iter().position(|l| l.color == c).unwrap_or_else(|| {
            looks.push(Look { color: c, skin: None });
            looks.len() - 1
        });
        of[*i as usize] = Of::New(at as u32);
    }
}
