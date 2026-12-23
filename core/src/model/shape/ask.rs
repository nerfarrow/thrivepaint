//! What the program with Manifold in it is asked for, and its answers (`readers/src/solid.cpp`).

use super::{Mesh, D3};
use crate::effect::Stop;

/// A solid that came of it, and which triangle each of its own is a piece of: of which solid, those
/// that were worked on first, and the number it has there.
#[derive(Default, Debug)]
pub struct Piece {
    pub mesh: Mesh,
    pub from: Vec<[u32; 2]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    Join,
    CutOut,
    /// Only what is in both stays.
    Common,
}

struct Words(Vec<u8>);

impl Words {
    fn new(what: u32) -> Words {
        Words([b"TPS1".as_slice(), &what.to_le_bytes()].concat())
    }
    fn u32(&mut self, v: usize) {
        self.0.extend((v as u32).to_le_bytes());
    }
    fn floats(&mut self, v: impl IntoIterator<Item = f64>) {
        v.into_iter().for_each(|v| self.0.extend(v.to_le_bytes()));
    }
    fn meshes(&mut self, number: [f64; 4], a: &[Mesh], b: &[Mesh]) {
        self.floats(number);
        self.u32(a.len());
        self.u32(b.len());
        for m in a.iter().chain(b) {
            self.u32(m.points.len());
            self.u32(m.faces.len());
            self.floats(m.points.iter().flatten().copied());
            m.faces.iter().flatten().for_each(|i| self.u32(*i as usize));
        }
    }
    fn ask(self, stop: &Stop) -> Result<Vec<u8>, String> {
        let said = super::super::beside::run("join-solids", None, &self.0, stop)?;
        if stop.on() {
            return Err(super::STOPPED.into());
        }
        if said.well {
            return Ok(said.data);
        }
        if said.words.contains("error while loading shared libraries") {
            return Err("that needs one more package, libtbb12".into());
        }
        Err(said.why().unwrap_or("this shape can't be worked out").into())
    }
}

struct Answer<'a>(&'a [u8]);

impl<'a> Answer<'a> {
    fn u32(&mut self) -> Option<u32> {
        let (a, b) = self.0.split_first_chunk::<4>()?;
        self.0 = b;
        Some(u32::from_le_bytes(*a))
    }
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }
    fn numbers<const K: usize>(&mut self, n: usize) -> Option<Vec<[u32; K]>> {
        let one = |b: &[u8]| u32::from_le_bytes(b.try_into().expect("four"));
        Some(self.take(n.checked_mul(4 * K)?)?.chunks_exact(4 * K).map(|c| std::array::from_fn(|i| one(&c[4 * i..4 * i + 4]))).collect())
    }
    fn piece(&mut self) -> Option<Piece> {
        let (points, faces) = (self.u32()? as usize, self.u32()? as usize);
        let one = |b: &[u8]| f64::from_le_bytes(b.try_into().expect("eight"));
        let points: Vec<D3> = self.take(points.checked_mul(24)?)?.chunks_exact(24).map(|c| std::array::from_fn(|i| one(&c[8 * i..8 * i + 8]))).collect();
        let (faces, from) = (self.numbers::<3>(faces)?, self.numbers::<2>(faces)?);
        faces.iter().flatten().all(|i| (*i as usize) < points.len()).then_some(Piece { mesh: Mesh { points, faces }, from })
    }
}

const DAMAGED: &str = "the answer can't be read";

fn pieces(w: Words, stop: &Stop, n: usize) -> Result<Vec<Piece>, String> {
    let data = w.ask(stop)?;
    let mut a = Answer(&data);
    (0..n).map(|_| a.piece().ok_or_else(|| DAMAGED.into())).collect()
}

/// Each of `a` with all of `b`.
pub fn join(a: &[Mesh], b: &[Mesh], how: How, stop: &Stop) -> Result<Vec<Piece>, String> {
    let mut w = Words::new(1);
    w.meshes([how as u32 as f64, 0.0, 0.0, 0.0], a, b);
    pieces(w, stop, a.len())
}

/// Each in two: what lies beyond the plane `n · p = d` in the direction of `n` first.
pub fn split(a: &[Mesh], n: D3, d: f64, stop: &Stop) -> Result<Vec<[Piece; 2]>, String> {
    let mut w = Words::new(2);
    w.meshes([n[0], n[1], n[2], d], a, &[]);
    let mut all = pieces(w, stop, a.len() * 2)?.into_iter();
    Ok(std::iter::from_fn(|| Some([all.next()?, all.next()?])).collect())
}

/// All of them as one, without what is inside of it.
pub fn melt(a: &[Mesh], stop: &Stop) -> Result<Piece, String> {
    let mut w = Words::new(4);
    w.meshes([0.0; 4], a, &[]);
    Ok(pieces(w, stop, 1)?.remove(0))
}

/// Cuts figures with holes in them into triangles. Outer rings go against the clock, holes with it.
/// What comes out are numbers of points, counted through all rings.
pub fn triangles(rings: &[Vec<[f64; 2]>], stop: &Stop) -> Result<Vec<[u32; 3]>, String> {
    let mut w = Words::new(3);
    w.u32(rings.len());
    for r in rings {
        w.u32(r.len());
        w.floats(r.iter().flatten().copied());
    }
    let data = w.ask(stop)?;
    let mut a = Answer(&data);
    let all: u32 = rings.iter().map(|r| r.len() as u32).sum();
    let t = a.u32().and_then(|n| a.numbers::<3>(n as usize)).ok_or(DAMAGED)?;
    if t.iter().flatten().all(|i| *i < all) { Ok(t) } else { Err(DAMAGED.into()) }
}
