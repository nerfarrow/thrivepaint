//! A model made ready for drawing: where points coincide they are one, and at every corner it is
//! known which way the surface faces there.

use super::{fill::Beside, see::bright, Face, Group, Look, Model, Px, Skin, Up, P3};
use rayon::prelude::*;
use std::sync::OnceLock;

/// Where two faces meet at less than this they are drawn as one round surface. In degrees.
pub(super) const ROUND: f32 = 32.0;

/// What `Solid::tone` says of a look with no color of its own.
pub(super) const NO_TONE: Px = [0; 4];

/// Directions with 16 bits for each part.
pub(super) type Small = [i16; 3];

pub struct Solid {
    pub(super) points: Vec<P3>,
    pub(super) faces: Vec<Face>,
    pub(super) uv: Vec<[[f32; 2]; 3]>,
    pub(super) tints: Vec<[Px; 3]>,
    pub(super) corners: Vec<[Small; 3]>,
    pub(super) looks: Vec<Look>,
    pub groups: Vec<Group>,
    pub up: Up,
    pub unit: &'static str,
    /// Names of pictures and materials that weren't found.
    pub missing: Vec<String>,
    /// Found out the first time something is filled.
    pub(super) beside: OnceLock<Beside>,
}

impl Solid {
    /// About how much memory it takes, with what is found out about it later. Its pictures are shared.
    pub(super) fn bytes(&self) -> usize {
        fn of<T>(v: &[T]) -> usize {
            std::mem::size_of_val(v)
        }
        of(&self.points) + of(&self.faces) + of(&self.uv) + of(&self.tints) + of(&self.corners) + self.faces.len() * 12 + self.points.len() * 4
    }
}

pub(super) fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(super) fn cross(a: P3, b: P3) -> P3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

pub(super) fn dot(a: P3, b: P3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(super) fn unit(a: P3) -> P3 {
    let n = dot(a, a).sqrt();
    if n > 0.0 && n.is_finite() { a.map(|v| v / n) } else { [0.0; 3] }
}

pub(super) fn small(a: P3) -> Small {
    a.map(|v| (v * 32767.0) as i16)
}

pub(super) fn large(a: Small) -> P3 {
    a.map(|v| v as f32 / 32767.0)
}

impl Solid {
    pub(super) fn of(mut m: Model) -> Result<Solid, String> {
        // Numbers in which nothing can be reckoned any more are none.
        let fine = |p: &P3| p.iter().all(|v| v.abs() < 1e18);
        let n = m.points.len() as u32;
        let keep: Vec<bool> = m.faces.par_iter().map(|f| f.p.iter().all(|i| *i < n && fine(&m.points[*i as usize]))).collect();
        if keep.iter().any(|k| !k) {
            // Where each group ends moves along.
            let mut gone = vec![0u32; keep.len() + 1];
            keep.iter().enumerate().for_each(|(i, k)| gone[i + 1] = gone[i] + !k as u32);
            let last = keep.len() as u32;
            m.groups.iter_mut().for_each(|g| g.faces = g.faces.start - gone[g.faces.start.min(last) as usize]..g.faces.end - gone[g.faces.end.min(last) as usize]);
            fn sift<T>(v: &mut Vec<T>, keep: &[bool]) {
                let mut k = keep.iter();
                v.retain(|_| *k.next().unwrap_or(&true));
            }
            sift(&mut m.faces, &keep);
            sift(&mut m.uv, &keep);
            sift(&mut m.tints, &keep);
            sift(&mut m.normals, &keep);
        }
        if m.faces.is_empty() {
            return Err("there are no surfaces in it".into());
        }
        // As long as the faces, or nothing: the rest without one gets none.
        let all = m.faces.len();
        if !m.uv.is_empty() {
            m.uv.resize(all, [[0.0; 2]; 3]);
        }
        if !m.tints.is_empty() {
            m.tints.resize(all, [super::WHITE; 3]);
        }
        if !m.normals.is_empty() {
            m.normals.resize(all, [[0.0; 3]; 3]);
        }
        let mut s = Solid { points: m.points, faces: m.faces, uv: m.uv, tints: m.tints, corners: vec![], looks: m.looks, groups: m.groups, up: m.up, unit: m.unit, missing: m.missing, beside: OnceLock::new() };
        s.weld();
        s.round(&m.normals);
        Ok(s)
    }

    pub fn triangles(&self) -> usize {
        self.faces.len()
    }

    /// The color a look is split by into layers: the one its file gives it, `NO_TONE` for none.
    pub(super) fn tone(&self, look: usize) -> Px {
        self.looks.get(look).and_then(|l| l.color).unwrap_or(NO_TONE)
    }

    /// Whether the file says anything about how it looks.
    pub fn colored(&self) -> bool {
        self.faces.iter().any(|f| self.looks[f.look as usize].color.is_some())
    }

    /// The color a face came with at a place in it, `c` being what its look has. `level` is how often a
    /// picture that lies over it is to be halved.
    pub(super) fn own(&self, i: usize, t: [f32; 3], mut c: [f32; 3], level: impl Fn(&Skin, &[[f32; 2]; 3]) -> f32) -> [f32; 3] {
        if let Some(tint) = self.tints.get(i) {
            (0..3).for_each(|k| c[k] *= (0..3).map(|j| t[j] * bright(tint[j][k])).sum::<f32>());
        }
        if let (Some(skin), Some(uv)) = (&self.looks[self.faces[i].look as usize].skin, self.uv.get(i)) {
            let at = |j: usize| (0..3).map(|i| t[i] * uv[i][j]).sum::<f32>();
            let p = skin.at(at(0), at(1), level(skin, uv));
            (0..3).for_each(|k| c[k] *= bright(p[k]));
        }
        c
    }

    /// Many files give each face its own three points.
    fn weld(&mut self) {
        // -0 is 0.
        let bits = |p: &P3| p.map(|v| (v + 0.0).to_bits());
        let key = |p: &P3| {
            let [x, y, z] = bits(p).map(|v| v as u64);
            let mix = |h: u64| (h ^ h >> 29).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            mix(mix(x | y << 32).wrapping_add(z.wrapping_mul(0x9e37_79b9_7f4a_7c15)))
        };
        let mut order: Vec<(u64, u32)> = self.points.par_iter().enumerate().map(|(i, p)| (key(p), i as u32)).collect();
        order.par_sort_unstable();
        let mut to = vec![0u32; self.points.len()];
        let mut kept: Vec<P3> = vec![];
        let mut from = 0;
        while from < order.len() {
            let k = order[from].0;
            let n = order[from..].iter().take_while(|o| o.0 == k).count();
            let first = kept.len();
            // Nearly always they are all the same; two that only share the key stay two.
            for (_, i) in &order[from..from + n] {
                let p = self.points[*i as usize];
                let at = kept[first..].iter().position(|q| bits(q) == bits(&p)).unwrap_or_else(|| {
                    kept.push(p);
                    kept.len() - 1 - first
                });
                to[*i as usize] = (first + at) as u32;
            }
            from += n;
        }
        self.points = kept;
        self.faces.par_iter_mut().for_each(|f| f.p = f.p.map(|i| to[i as usize]));
    }

    /// Which way the surface faces at each corner: as the file says, or as the faces around it do
    /// that go on roundly from this one.
    fn round(&mut self, given: &[[P3; 3]]) {
        let Solid { points, faces, .. } = &*self;
        // As long as the face is large, which is how much it counts.
        let flat: Vec<P3> = faces.par_iter().map(|f| {
            let [a, b, c] = f.p.map(|i| points[i as usize]);
            cross(sub(b, a), sub(c, a))
        }).collect();
        // The faces at each point, one list after the other.
        let mut from = vec![0u32; points.len() + 1];
        faces.iter().flat_map(|f| f.p).for_each(|i| from[i as usize + 1] += 1);
        (1..from.len()).for_each(|i| from[i] += from[i - 1]);
        let mut next = from.clone();
        let mut at = vec![0u32; faces.len() * 3];
        for (i, f) in faces.iter().enumerate() {
            for p in f.p {
                at[next[p as usize] as usize] = i as u32;
                next[p as usize] += 1;
            }
        }
        // A triangle so narrow that its width is lost where its numbers were rounded has no direction
        // of its own. It gets that of the one beyond its longest edge, and if that is another such,
        // what that one gets.
        let most = points.par_iter().map(|p| p.iter().fold(0.0, |m: f32, v| m.max(v.abs()))).reduce(|| 0.0, f32::max);
        let longest = |f: &Face| {
            let long = |k: usize| {
                let e = sub(points[f.p[(k + 1) % 3] as usize], points[f.p[k] as usize]);
                dot(e, e)
            };
            let k = (0..3).max_by(|a, b| long(*a).total_cmp(&long(*b))).expect("three");
            (f.p[k], f.p[(k + 1) % 3], long(k).sqrt())
        };
        let mut dirs: Vec<P3> = flat.par_iter().zip(faces.par_iter()).map(|(n, f)| if dot(*n, *n).sqrt() > 2e-5 * most * longest(f).2 { unit(*n) } else { [0.0; 3] }).collect();
        for _ in 0..4 {
            let new: Vec<(usize, P3)> = faces.par_iter().enumerate().filter(|(i, _)| dirs[*i] == [0.0; 3]).filter_map(|(i, f)| {
                let (a, b, _) = longest(f);
                let around = &at[from[a as usize] as usize..from[a as usize + 1] as usize];
                around.iter().take(500).map(|g| *g as usize).find(|g| *g != i && dirs[*g] != [0.0; 3] && faces[*g].p.contains(&b)).map(|g| (i, dirs[g]))
            }).collect();
            if new.is_empty() {
                break;
            }
            new.into_iter().for_each(|(i, d)| dirs[i] = d);
        }
        let least = ROUND.to_radians().cos();
        let corners = faces.par_iter().enumerate().map(|(i, f)| {
            let own = dirs[i];
            let said = given.get(i).filter(|g| g.iter().all(|n| dot(*n, *n) > 0.1));
            std::array::from_fn(|k| {
                if let Some(g) = said {
                    return small(unit(g[k]));
                }
                let p = f.p[k] as usize;
                let mut sum = [0f32; 3];
                let around = &at[from[p] as usize..from[p + 1] as usize];
                // Hundreds at one point: the tip of a fan, where looking at some of them does.
                let step = around.len() / 64 + 1;
                for g in around.iter().step_by(step).map(|g| *g as usize).chain([i]) {
                    let d = dot(own, dirs[g]);
                    // Turned inside out is still the same surface.
                    if d.abs() >= least {
                        let s = if d < 0.0 { -1.0 } else { 1.0 };
                        (0..3).for_each(|k| sum[k] += s * flat[g][k]);
                    }
                }
                let n = unit(sum);
                small(if n == [0.0; 3] { own } else { n })
            })
        }).collect();
        self.corners = corners;
    }
}
