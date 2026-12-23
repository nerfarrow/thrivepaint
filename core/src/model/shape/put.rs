//! Putting a model together again from pieces of itself and of others and from new surfaces, with the
//! colors, pictures and paint they had where they were.

use super::{cross, dot, sub, wide, Mesh, Move, D3};
use crate::model::{
    paint::{blank, stored, Paint, Piece as Places},
    see::{bright, dark},
    solid::large,
    Group, Look, Model, More, Solid, P3,
};
use rayon::prelude::*;
use std::sync::Arc;

/// Where a triangle comes from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Of {
    /// A piece of the triangle with that number, of the source with that number.
    Old(u32, u32),
    /// A new one that looks like this.
    New(u32),
}

/// One part of the model that comes of it.
pub struct New {
    pub name: String,
    pub mesh: Mesh,
    pub of: Vec<Of>,
}

/// A model some of it is taken from, and how that was moved before.
#[derive(Clone, Copy)]
pub struct Source<'a> {
    pub solid: &'a Solid,
    pub paint: Option<&'a Paint>,
    pub by: Option<Move>,
}

impl Source<'_> {
    pub fn corners(&self, f: usize) -> [D3; 3] {
        let t = self.solid.faces[f].p.map(|k| wide(self.solid.points[k as usize]));
        self.by.map_or(t, |m| t.map(|p| m.at(p)))
    }

    /// How fine its paint is, as large as it is now.
    fn step(&self) -> Option<f32> {
        Some(self.paint?.grid.step * self.by.map_or(1.0, |m| m.volume().abs().cbrt() as f32))
    }
}

/// How much each corner of a triangle counts at a point on it, or near it.
pub fn weights(t: [D3; 3], p: D3) -> [f32; 3] {
    if let Some(k) = t.iter().position(|q| *q == p) {
        return std::array::from_fn(|i| (i == k) as u32 as f32);
    }
    let (u, v, w) = (sub(t[1], t[0]), sub(t[2], t[0]), sub(p, t[0]));
    let n = cross(u, v);
    let nn = dot(n, n);
    if nn <= 0.0 {
        return [1.0, 0.0, 0.0];
    }
    let (b, c) = (dot(cross(w, v), n) / nn, dot(cross(u, w), n) / nn);
    let all = [1.0 - b - c, b, c].map(|v| v.clamp(0.0, 1.0));
    let sum = all[0] + all[1] + all[2];
    all.map(|v| (v / sum) as f32)
}

/// Which source, which triangle of it, and how much each corner of that counts at each of its own.
pub(in crate::model) type From = (u32, u32, [[f32; 3]; 3]);

/// Nothing but the numbers of what is to be there. `Of::New` counts through `looks`. With `named` every
/// part has a name by which it can be shown alone.
pub fn put(sources: &[Source], parts: Vec<New>, looks: Vec<Look>, named: bool) -> Result<(Solid, Option<Paint>), String> {
    let first = sources.first().map(|s| s.solid);
    let mut m = Model { up: first.map_or_else(Default::default, |s| s.up), unit: first.map_or("mm", |s| s.unit), ..Model::default() };
    // The looks of a model only once, also if it is there twice.
    let mut begins: Vec<u32> = vec![];
    for (i, s) in sources.iter().enumerate() {
        let same = sources[..i].iter().position(|o| std::ptr::eq(o.solid, s.solid));
        begins.push(same.map_or(m.looks.len() as u32, |k| begins[k]));
        if same.is_none() {
            m.looks.extend(s.solid.looks.iter().cloned());
        }
    }
    let new = m.looks.len() as u32;
    m.looks.extend(looks);
    let mut from: Vec<Option<From>> = vec![];
    for part in parts {
        let (first, start) = (m.points.len() as u32, m.faces.len() as u32);
        let ws: Vec<Option<From>> = part.mesh.faces.par_iter().zip(&part.of).map(|(f, of)| match of {
            Of::Old(s, i) => {
                let t = sources[*s as usize].corners(*i as usize);
                Some((*s, *i, f.map(|k| weights(t, part.mesh.points[k as usize]))))
            }
            Of::New(_) => None,
        }).collect();
        m.points.extend(part.mesh.points.iter().map(|p| p.map(|v| v as f32)));
        let mut kept = vec![];
        for ((f, of), w) in part.mesh.faces.iter().zip(&part.of).zip(ws) {
            // So narrow that with the numbers files have it is only a line.
            let [a, b, c] = f.map(|i| m.points[(i + first) as usize]);
            if a == b || b == c || c == a {
                continue;
            }
            let (look, more) = match (of, &w) {
                (Of::Old(s, i), Some((.., w))) => {
                    let of = &sources[*s as usize];
                    (begins[*s as usize] + of.solid.faces[*i as usize].look, carried(of, *i as usize, w))
                }
                (Of::New(look), _) => (new + look, More::default()),
                _ => unreachable!("only new ones have none"),
            };
            m.face(f.map(|i| i + first), look, more);
            kept.push(w);
        }
        from.extend(kept);
        if named && m.faces.len() as u32 > start {
            m.groups.push(Group { name: part.name, faces: start..m.faces.len() as u32 });
        }
    }
    let n = m.faces.len();
    let s = Solid::of(m)?;
    // One with numbers beyond all bounds was left out: then nobody knows any more which is which.
    if s.faces.len() != n {
        return Err("it gets too large".into());
    }
    let step = sources.iter().filter_map(|s| s.step()).fold(None, |a: Option<f32>, b| Some(a.map_or(b, |a| a.min(b))));
    let paint = step.map(|step| laid(&s, sources, &from, step)).filter(|p| !p.is_empty());
    Ok((s, paint))
}

/// What a piece of an old triangle has of it.
fn carried(s: &Source, i: usize, w: &[[f32; 3]; 3]) -> More {
    let old = s.solid;
    let mix = |k: usize, of: &dyn Fn(usize) -> f32| (0..3).map(|j| w[k][j] * of(j)).sum::<f32>();
    More {
        uv: old.uv.get(i).map(|uv| std::array::from_fn(|k| std::array::from_fn(|c| mix(k, &|j| uv[j][c])))),
        tint: old.tints.get(i).map(|t| std::array::from_fn(|k| {
            // Just at a corner it is that one's, to the last bit.
            match w[k].iter().position(|v| *v == 1.0) {
                Some(j) => t[j],
                None => std::array::from_fn(|c| if c == 3 { 255 } else { dark(mix(k, &|j| bright(t[j][c]))) }),
            }
        })),
        normal: Some(std::array::from_fn(|k| -> P3 {
            let d = old.corners[i].map(large);
            let n: P3 = std::array::from_fn(|c| mix(k, &|j| d[j][c]));
            s.by.map_or(n, |m| m.facing(wide(n)).map(|v| v as f32))
        })),
    }
}

/// The paint of all of them on the model that was made of their pieces.
fn laid(to: &Solid, sources: &[Source], from: &[Option<From>], step: f32) -> Paint {
    let mut new = Paint::new(to, step);
    let grid = new.grid.clone();
    new.pieces.par_iter_mut().enumerate().for_each(|(i, slot)| {
        let mut made: Option<Arc<Places>> = None;
        grid.each(i, |f, places, at| {
            let Some((s, old, w)) = &from[f] else { return };
            let Some(paint) = sources[*s as usize].paint.filter(|p| p.on(*old as usize)) else { return };
            let s = grid.sheet(f);
            for (j, n) in places.enumerate() {
                if let Some(p) = s.near(s.middle(n)) {
                    let here = s.weights(p);
                    let there = std::array::from_fn(|c| (0..3).map(|j| here[j] * w[j][c]).sum());
                    let c = stored(paint.at(*old as usize, there));
                    if c[3] > 0 {
                        Arc::make_mut(made.get_or_insert_with(blank))[at + j] = c;
                    }
                }
            }
        });
        *slot = made;
    });
    new
}
