//! PLY, as numbers. Its colors stand at its points, so what is painted is cut into small triangles.

use super::{cut, Cargo, Wear, Written};
use crate::Px;
use rayon::prelude::*;

/// As far apart as this two colors at one point still become one.
const ALIKE: u8 = 28;

pub fn write(c: &Cargo, name: &str, version: &str) -> Result<Written, String> {
    let mut head = format!("ply\nformat binary_little_endian 1.0\ncomment thrivePaint {version}\n");
    if c.plain {
        head += &format!("element vertex {}\nproperty float x\nproperty float y\nproperty float z\nelement face {}\nproperty list uchar int vertex_indices\nend_header\n", c.points.len(), c.faces.len());
        let mut d = head.into_bytes();
        d.extend(c.points.iter().flatten().flat_map(|v| v.to_le_bytes()));
        d.extend(c.faces.par_iter().flat_map_iter(|f| face(c.corners(*f))).collect::<Vec<u8>>());
        return Ok(Written { files: vec![(format!("{name}.ply"), d)], ..Written::default() });
    }
    let wears = c.wears();
    let p = cut::pieces(c, &wears, &c.places(&wears)?);
    let colors: Vec<[Px; 3]> = p.faces.par_iter().zip(&p.from).map(|((_, w), g)| match wears[g.0 as usize] {
        Wear::One(c) => [c; 3],
        _ => w.map(|w| c.on.at(c.faces[g.0 as usize] as usize, w)),
    }).collect();
    // A point is there once for each color it has.
    let mut first: Vec<Option<(Px, u32)>> = vec![None; p.points.len()];
    let mut others: std::collections::HashMap<u32, Vec<(Px, u32)>> = std::collections::HashMap::new();
    let mut points: Vec<(u32, Px)> = Vec::with_capacity(p.points.len());
    let like = |a: Px, b: Px| (0..3).all(|i| a[i].abs_diff(b[i]) <= ALIKE);
    let faces: Vec<[u32; 3]> = p.faces.iter().zip(&colors).map(|((t, _), c)| std::array::from_fn(|i| {
        let (at, c) = (t[i], c[i]);
        let mut new = || {
            points.push((at, c));
            points.len() as u32 - 1
        };
        let slot = &mut first[at as usize];
        match slot {
            None => slot.insert((c, new())).1,
            Some((o, n)) if like(*o, c) => *n,
            _ => {
                let all = others.entry(at).or_default();
                all.iter().find(|o| like(o.0, c)).map(|o| o.1).unwrap_or_else(|| {
                    let n = new();
                    all.push((c, n));
                    n
                })
            }
        }
    })).collect();
    head += &format!("element vertex {}\nproperty float x\nproperty float y\nproperty float z\nproperty uchar red\nproperty uchar green\nproperty uchar blue\nelement face {}\nproperty list uchar int vertex_indices\nend_header\n", points.len(), faces.len());
    let mut d = head.into_bytes();
    d.extend(points.par_iter().flat_map_iter(|(at, c)| p.points[*at as usize].into_iter().flat_map(f32::to_le_bytes).chain([c[0], c[1], c[2]])).collect::<Vec<u8>>());
    d.extend(faces.par_iter().flat_map_iter(|f| face(*f)).collect::<Vec<u8>>());
    Ok(Written { files: vec![(format!("{name}.ply"), d)], triangles: faces.len(), ..Written::default() })
}

fn face(f: [u32; 3]) -> impl Iterator<Item = u8> {
    std::iter::once(3).chain(f.into_iter().flat_map(u32::to_le_bytes))
}
