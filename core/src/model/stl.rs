//! STL: nothing but triangles, as text or as numbers. Two programs' ways of putting a color on
//! each are known.

use super::{words, number, Face, Look, Model, More, Px, P3};
use crate::effect::Stop;
use rayon::prelude::*;

pub fn read(d: &[u8], stop: &Stop) -> Result<Model, String> {
    let said = d.get(80..84).map_or(0, |n| u32::from_le_bytes(n.try_into().expect("four")) as usize);
    let there = d.len().saturating_sub(84) / 50;
    // Many files of numbers begin with "solid" too, as those of words do.
    let head = &d[..d.len().min(2000)];
    let has = |w: &[u8]| head.windows(w.len()).any(|x| x.eq_ignore_ascii_case(w));
    let text = said != there && d.trim_ascii_start().get(..5).is_some_and(|s| s.eq_ignore_ascii_case(b"solid")) && (has(b"facet") || has(b"endsolid")) || d.len() < 84;
    let m = if text { of_words(d) } else { of_numbers(&d[..84], &d[84..84 + said.min(there) * 50], stop) };
    if m.faces.is_empty() {
        return Err("there are no triangles in it".into());
    }
    Ok(m)
}

fn of_numbers(head: &[u8], d: &[u8], stop: &Stop) -> Model {
    let f = |b: &[u8]| f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    let n = d.len() / 50;
    let mut m = Model { looks: vec![Look::default()], ..Model::default() };
    m.points = d.par_chunks_exact(50).flat_map_iter(|t| (0..3).map(move |c| std::array::from_fn(|i| f(&t[12 + 12 * c + 4 * i..])))).collect::<Vec<P3>>();
    m.faces = (0..n as u32).map(|i| Face { p: [3 * i, 3 * i + 1, 3 * i + 2], look: 0 }).collect();
    let more = |i: usize| u16::from_le_bytes([d[50 * i + 48], d[50 * i + 49]]);
    // Magics says in the header what color the whole has, and then the highest bit means "as the whole".
    let whole = head.windows(10).find(|w| w.starts_with(b"COLOR=")).map(|w| [w[6], w[7], w[8], 255]);
    let five = |v: u16, at: u32| ((v >> at & 31) as u32 * 255 / 31) as u8;
    let of = |v: u16| match whole {
        Some(_) if v & 0x8000 == 0 => [five(v, 0), five(v, 5), five(v, 10), 255],
        Some(all) => all,
        None => [five(v, 10), five(v, 5), five(v, 0), 255],
    };
    let colored = whole.is_some() || n > 0 && (0..n).all(|i| more(i) & 0x8000 != 0);
    if colored && !stop.on() {
        m.looks = vec![Look { color: Some(super::WHITE), skin: None }];
        m.tints = (0..n).map(|i| [of(more(i)); 3]).collect::<Vec<[Px; 3]>>();
    }
    m
}

fn of_words(d: &[u8]) -> Model {
    // In pieces, each of which ends behind a triangle.
    let end = b"endfacet";
    let find = |from: usize| d[from..].windows(end.len()).position(|w| w.eq_ignore_ascii_case(end)).map_or(d.len(), |i| from + i + end.len());
    let mut cuts = vec![0];
    while let Some(at) = cuts.last().copied().filter(|a| *a < d.len()) {
        cuts.push(find((at + (1 << 20)).min(d.len())));
    }
    let parts: Vec<Vec<P3>> = cuts.par_windows(2).map(|c| corners(&d[c[0]..c[1]])).collect();
    let mut m = Model { looks: vec![Look::default()], ..Model::default() };
    m.points = parts.concat();
    (0..m.points.len() as u32 / 3).for_each(|i| m.face([3 * i, 3 * i + 1, 3 * i + 2], 0, More::default()));
    m
}

/// Triples of them. What isn't a whole triangle is left out.
fn corners(d: &[u8]) -> Vec<P3> {
    let mut out = vec![];
    let mut w = words(d);
    while let Some(s) = w.next() {
        if s.eq_ignore_ascii_case(b"vertex") {
            let p = [(); 3].map(|_| w.next().and_then(number).unwrap_or(f32::NAN));
            out.push(p);
        } else if s.eq_ignore_ascii_case(b"endfacet") {
            out.truncate(out.len() / 3 * 3);
        }
    }
    out.truncate(out.len() / 3 * 3);
    out
}
