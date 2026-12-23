//! Triangles cut up where their color changes: in a slicer's own writing, or as real ones.

use super::{super::paint::Sheet, super::solid::{dot, sub}, super::P3, palette, Cargo, Wear};
use crate::Px;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};

/// A corner: where it is, and how much each corner of the whole triangle counts there.
type Corner = (P3, [f32; 3]);

fn half(a: &Corner, b: &Corner) -> Corner {
    (std::array::from_fn(|i| (a.0[i] + b.0[i]) / 2.0), std::array::from_fn(|i| (a.1[i] + b.1[i]) / 2.0))
}

fn long(a: &Corner, b: &Corner) -> f32 {
    let d = sub(a.0, b.0);
    dot(d, d)
}

const WHOLE: [[f32; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

struct Writer<'a> {
    sheet: &'a Sheet,
    /// Which color each of its places has.
    which: Vec<u8>,
    /// Shorter sides aren't cut. Squared.
    fine: f32,
    /// Signs from 0 to 15, in the order in which they are read.
    out: Vec<u8>,
}

impl Writer<'_> {
    fn leaf(&mut self, color: usize) {
        // The first one is what the whole model is made of, and needs no name.
        let n = if color == 0 { 0 } else { color as u8 + 1 };
        if n < 3 { self.out.push(n << 2) } else { self.out.extend([3 << 2, n - 3]) }
    }

    /// Writes a piece. If it has only one color, nothing is written, and that comes back.
    fn piece(&mut self, t: [Corner; 3]) -> Option<usize> {
        // Each side is called by the corner across from it.
        let sides = [long(&t[1], &t[2]), long(&t[2], &t[0]), long(&t[0], &t[1])];
        let cut: Vec<usize> = (0..3).filter(|i| sides[*i] > self.fine).collect();
        let turned = |k: usize| [t[k], t[(k + 1) % 3], t[(k + 2) % 3]];
        let (k, pieces) = match cut.len() {
            0 => {
                let w = std::array::from_fn(|i| (t[0].1[i] + t[1].1[i] + t[2].1[i]) / 3.0);
                return Some(self.which[self.sheet.place(w)] as usize);
            }
            1 => {
                let [a, b, c] = turned(cut[0]);
                let m = half(&b, &c);
                (cut[0], vec![[a, b, m], [m, c, a]])
            }
            2 => {
                let kept = 3 - cut[0] - cut[1];
                let [a, b, c] = turned(kept);
                let (m, n) = (half(&a, &b), half(&c, &a));
                (kept, vec![[a, m, n], [m, b, n], [b, c, n]])
            }
            _ => {
                let [a, b, c] = t;
                let (m, n, o) = (half(&a, &b), half(&b, &c), half(&c, &a));
                (0, vec![[a, m, o], [m, b, n], [n, c, o], [m, n, o]])
            }
        };
        let start = self.out.len();
        self.out.push((cut.len() | k << 2) as u8);
        let mut all: Option<Option<usize>> = None;
        // The last one is read first.
        for p in pieces.into_iter().rev() {
            let color = self.piece(p);
            if let Some(c) = color {
                self.leaf(c);
            }
            all = Some(match all {
                None => color,
                Some(a) if a == color => a,
                _ => None,
            });
        }
        let one = all.flatten();
        if one.is_some() {
            self.out.truncate(start);
        }
        one
    }
}

/// Which of `colors` goes where on each triangle, in the writing of the slicers, and empty where it
/// is only the first.
pub fn painted(c: &Cargo, wears: &[Wear], places: &[Vec<Px>], colors: &[Px]) -> Vec<String> {
    let mut fine = c.fine(24e6, wears);
    loop {
        let all: Vec<String> = c.faces.par_iter().zip(wears).zip(places).map(|((f, w), px)| {
            let mut last = (colors[0], 0);
            let which = px.iter().map(|c| {
                if last.0 != *c {
                    last = (*c, palette::nearest(colors, *c) as u8);
                }
                last.1
            }).collect();
            let mut to = Writer { sheet: c.on.paint.grid.sheet(*f as usize), which, fine: fine * fine, out: vec![] };
            let one = match w {
                Wear::One(c) => Some(palette::nearest(colors, *c)),
                _ if c.stop.on() => Some(0),
                _ => {
                    let p = c.on.solid.faces[*f as usize].p;
                    to.piece(std::array::from_fn(|i| (c.on.solid.points[p[i] as usize], WHOLE[i])))
                }
            };
            match one {
                Some(0) => return String::new(),
                Some(n) => to.leaf(n),
                None => {}
            }
            // It is read from its end.
            to.out.iter().rev().map(|s| char::from_digit(*s as u32, 16).expect("below 16").to_ascii_uppercase()).collect()
        }).collect();
        // A photo is cut into more pieces than any slicer can work with.
        if all.par_iter().map(|s| s.len()).sum::<usize>() < 4_000_000 || c.stop.on() {
            return all;
        }
        fine *= 1.5;
    }
}

impl Cargo<'_> {
    /// How long the sides of the smallest pieces are, for about so many on what has more than one color.
    pub(super) fn fine(&self, most: f64, wears: &[Wear]) -> f32 {
        let s = self.on.solid;
        let area: f64 = self.faces.par_iter().zip(wears).filter(|(_, w)| !matches!(w, Wear::One(_) | Wear::Corners(_))).map(|(f, _)| {
            let p = s.faces[*f as usize].p.map(|i| s.points[i as usize]);
            let n = super::super::solid::cross(sub(p[1], p[0]), sub(p[2], p[0]));
            dot(n, n).sqrt() as f64 / 2.0
        }).sum();
        (self.on.paint.grid.step * 1.5).max((area / (0.43 * most)).sqrt() as f32)
    }
}

/// Real triangles, so many that each has nearly one color at each corner and even ones between them.
/// No side of one ends in the middle of another's.
#[derive(Default)]
pub struct Pieces {
    /// Corners: numbers of points, and how much each corner of the one it was cut from counts there.
    pub faces: Vec<([u32; 3], [[f32; 3]; 3])>,
    /// Which of the cargo's triangles each comes from, and whether it may have to be cut further.
    pub from: Vec<(u32, bool)>,
    /// With those that were added.
    pub points: Vec<P3>,
}

/// So many triangles come out at most, or as many as went in.
const MOST: usize = 3_000_000;

pub fn pieces(c: &Cargo, wears: &[Wear], places: &[Vec<Px>]) -> Pieces {
    let mut p = Pieces { faces: c.faces.iter().map(|f| (c.corners(*f), WHOLE)).collect(), from: wears.iter().enumerate().map(|(i, w)| (i as u32, !matches!(w, Wear::One(_) | Wear::Corners(_)))).collect(), points: c.points.clone() };
    let fine = c.fine(MOST as f64 / 2.0, wears).powi(2);
    let step = c.on.paint.grid.step;
    let key = |a: u32, b: u32| (a.min(b), a.max(b));
    for _ in 0..24 {
        let cut: HashSet<(u32, u32)> = p.faces.par_iter().zip(&mut p.from).filter(|(_, g)| g.1).flat_map_iter(|((t, w), g)| {
            let at: [Corner; 3] = std::array::from_fn(|i| (p.points[t[i] as usize], w[i]));
            let sides = [long(&at[0], &at[1]), long(&at[1], &at[2]), long(&at[2], &at[0])];
            let most = sides.iter().copied().fold(0.0, f32::max);
            let sheet = c.on.paint.grid.sheet(c.faces[g.0 as usize] as usize);
            let cut = most > fine && varies(sheet, &places[g.0 as usize], w, (most.sqrt() / step).ceil().min(256.0) as usize);
            g.1 = cut;
            // Only the long ones, so that they don't get narrower and narrower.
            (0..3).filter(move |i| cut && sides[*i] > fine && sides[*i] * 2.0 >= most).map(|i| key(t[i], t[(i + 1) % 3])).collect::<Vec<_>>()
        }).collect();
        if cut.is_empty() || p.faces.len() + 2 * cut.len() > MOST.max(c.faces.len() * 2) || c.stop.on() {
            break;
        }
        let mut middle: HashMap<(u32, u32), u32> = HashMap::with_capacity(cut.len());
        let mut order: Vec<(u32, u32)> = cut.into_iter().collect();
        order.par_sort_unstable();
        for (a, b) in order {
            middle.insert((a, b), p.points.len() as u32);
            let (a, b) = (p.points[a as usize], p.points[b as usize]);
            p.points.push(std::array::from_fn(|i| (a[i] + b[i]) / 2.0));
        }
        let (faces, from) = p.faces.par_iter().zip(&p.from).flat_map_iter(|((t, w), g)| {
            type C = (u32, [f32; 3]);
            let on = |i: usize| middle.get(&key(t[i], t[(i + 1) % 3])).map(|m| -> C { (*m, std::array::from_fn(|k| (w[i][k] + w[(i + 1) % 3][k]) / 2.0)) });
            let (at, mid): ([C; 3], [Option<C>; 3]) = (std::array::from_fn(|i| (t[i], w[i])), std::array::from_fn(on));
            let out: Vec<[C; 3]> = match mid {
                [None, None, None] => vec![at],
                [Some(m), Some(n), Some(o)] => vec![[at[0], m, o], [m, at[1], n], [n, at[2], o], [m, n, o]],
                _ => {
                    // Turned so that the first side is cut, and of two the second is the other one.
                    let k = (0..3).find(|k| mid[*k].is_some() && mid[(k + 2) % 3].is_none()).expect("one or two are");
                    let (a, b, c, m) = (at[k], at[(k + 1) % 3], at[(k + 2) % 3], mid[k].expect("just looked"));
                    match mid[(k + 1) % 3] {
                        None => vec![[a, m, c], [m, b, c]],
                        Some(n) => vec![[m, b, n], [a, m, n], [a, n, c]],
                    }
                }
            };
            let g = *g;
            out.into_iter().map(move |t| ((t.map(|c| c.0), t.map(|c| c.1)), g))
        }).unzip();
        (p.faces, p.from) = (faces, from);
    }
    p
}

/// Whether somewhere on that piece the color isn't what lies evenly between those at its corners.
fn varies(sheet: &Sheet, px: &[Px], w: &[[f32; 3]; 3], n: usize) -> bool {
    let color = |w: [f32; 3]| palette::floats(px[sheet.place(w)]);
    let at = w.map(color);
    let n = n.max(2);
    (0..=n).any(|i| {
        (0..=n - i).any(|j| {
            let (a, b) = (i as f32 / n as f32, j as f32 / n as f32);
            let k = [1.0 - a - b, a, b];
            let p = std::array::from_fn(|i| (0..3).map(|j| k[j] * w[j][i]).sum());
            let here = color(p);
            (0..3).any(|i| (here[i] - (0..3).map(|j| k[j] * at[j][i]).sum::<f32>()).abs() > 14.0)
        })
    })
}
