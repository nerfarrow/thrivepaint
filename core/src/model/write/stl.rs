//! STL: nothing but the triangles, as numbers.

use super::{super::solid::{cross, sub, unit}, Cargo, Written};
use rayon::prelude::*;

pub fn write(c: &Cargo, name: &str) -> Result<Written, String> {
    let n = u32::try_from(c.faces.len()).map_err(|_| "it has too many triangles for an STL")?;
    // It must not begin with "solid", or some take it for one of words.
    let mut d = vec![b' '; 80];
    d[..11].copy_from_slice(b"thrivePaint");
    d.extend(n.to_le_bytes());
    let all: Vec<[u8; 50]> = c.faces.par_iter().map(|f| {
        let p = c.corners(*f).map(|i| c.points[i as usize]);
        let dir = unit(cross(sub(p[1], p[0]), sub(p[2], p[0])));
        let mut t = [0; 50];
        for (to, v) in t.chunks_exact_mut(4).zip([dir, p[0], p[1], p[2]].iter().flatten()) {
            to.copy_from_slice(&v.to_le_bytes());
        }
        t
    }).collect();
    d.extend(all.as_flattened());
    Ok(Written { files: vec![(format!("{name}.stl"), d)], ..Written::default() })
}
