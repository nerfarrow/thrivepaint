//! Making a model a closed solid: one where every edge has a surface on both sides and everything
//! faces outwards. Many files are that already, and then nothing is done. Others have holes, pieces
//! facing inwards, or the same triangle twice; nothing can be cut off or put on before that is mended.

use super::{add, cross, dot, sub, Mesh, D3};
use std::collections::HashMap;

/// No triangle of the model: it closes a hole.
pub const FILLED: u32 = u32::MAX;

/// What had to be done.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mended {
    pub holes: usize,
    /// Holes with nothing in them: where the triangles on one side of an edge are smaller than on the other.
    pub seams: usize,
    /// How many triangles faced the wrong way, and how many were left out: the same one twice, or only a line.
    pub turned: usize,
    pub dropped: usize,
}

impl Mended {
    pub fn nothing(&self) -> bool {
        *self == Mended::default()
    }

    /// Without what nobody would call damaged.
    pub fn grave(self) -> Mended {
        Mended { seams: 0, ..self }
    }

    pub fn and(self, o: Mended) -> Mended {
        Mended { holes: self.holes + o.holes, seams: self.seams + o.seams, turned: self.turned + o.turned, dropped: self.dropped + o.dropped }
    }

    /// In words, for whoever it belongs to.
    pub fn words(&self) -> Option<String> {
        let many = |n: usize, one: &str, more: &str| (n > 0).then(|| if n == 1 { format!("1 {one}") } else { format!("{n} {more}") });
        let all: Vec<String> = [
            many(self.holes, "hole was closed", "holes were closed"),
            many(self.seams, "seam was closed", "seams were closed"),
            many(self.turned, "triangle was turned outwards", "triangles were turned outwards"),
            many(self.dropped, "useless triangle was left out", "useless triangles were left out"),
        ].into_iter().flatten().collect();
        (!all.is_empty()).then(|| all.join(", "))
    }
}

pub struct Whole {
    pub mesh: Mesh,
    /// Which triangle of the model each is, or `FILLED`.
    pub from: Vec<u32>,
    pub mended: Mended,
}

type Edge = (u32, u32);

fn key(a: u32, b: u32) -> Edge {
    (a.min(b), a.max(b))
}

fn edges(t: &[u32; 3]) -> [Edge; 3] {
    [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])]
}

/// Edges along which it isn't the same on both sides: how often more one way, from the smaller number
/// to the larger, than the other.
fn open(faces: &[[u32; 3]]) -> HashMap<Edge, i32> {
    let mut all: Vec<(Edge, i32)> = faces.iter().flat_map(edges).map(|(a, b)| (key(a, b), if a < b { 1 } else { -1 })).collect();
    rayon::slice::ParallelSliceMut::par_sort_unstable(&mut all[..]);
    all.chunk_by(|a, b| a.0 == b.0).map(|r| (r[0].0, r.iter().map(|e| e.1).sum())).filter(|e: &(Edge, i32)| e.1 != 0).collect()
}

pub(super) fn volume(m: &Mesh, faces: impl IntoIterator<Item = usize>) -> f64 {
    // From a corner of it, so that the numbers stay small.
    let Some(o) = m.faces.first().map(|f| m.points[f[0] as usize]) else { return 0.0 };
    faces.into_iter().map(|f| m.faces[f].map(|i| sub(m.points[i as usize], o))).map(|[a, b, c]| dot(a, cross(b, c)) / 6.0).sum()
}

impl Mesh {
    pub fn volume(&self) -> f64 {
        volume(self, 0..self.faces.len())
    }

    /// Every edge has a surface on both sides.
    pub fn closed(&self) -> bool {
        open(&self.faces).is_empty()
    }
}

/// `from` says which triangle of the model each is.
pub fn whole(mut m: Mesh, mut from: Vec<u32>) -> Whole {
    let mut done = Mended::default();
    tidy(&mut m, &mut from, &mut done);
    let mut bad = open(&m.faces);
    if !bad.is_empty() && near(&mut m, &bad) {
        tidy(&mut m, &mut from, &mut done);
        bad = open(&m.faces);
    }
    if !bad.is_empty() {
        turn(&mut m, &mut done);
        bad = open(&m.faces);
    }
    if !bad.is_empty() {
        fill(&mut m, &mut from, &bad, &mut done);
    }
    if volume(&m, 0..m.faces.len()) < 0.0 {
        m.faces.iter_mut().for_each(|f| f.swap(1, 2));
        done.turned += m.faces.len();
    }
    Whole { mesh: m, from, mended: done }
}

/// Leaves out what is only a line, and what is there twice.
fn tidy(m: &mut Mesh, from: &mut Vec<u32>, done: &mut Mended) {
    let line = |f: &[u32; 3]| f[0] == f[1] || f[1] == f[2] || f[2] == f[0];
    let mut order: Vec<([u32; 3], u32, bool)> = m.faces.iter().enumerate().filter(|(_, f)| !line(f)).map(|(i, f)| {
        let mut s = *f;
        s.sort_unstable();
        // Which way round it goes.
        let k = f.iter().position(|v| *v == s[0]).expect("one is the least");
        (s, i as u32, f[(k + 1) % 3] == s[1])
    }).collect();
    rayon::slice::ParallelSliceMut::par_sort_unstable(&mut order[..]);
    let mut keep = vec![false; m.faces.len()];
    for same in order.chunk_by(|a, b| a.0 == b.0) {
        // Two that face away from each other hold nothing between them.
        let way = same.iter().map(|s| if s.2 { 1 } else { -1 }).sum::<i32>();
        if let Some(s) = same.iter().find(|s| way != 0 && s.2 == (way > 0)) {
            keep[s.1 as usize] = true;
        }
    }
    // Lines don't count: they are no fault, only useless.
    let before = order.len();
    let mut k = keep.iter();
    m.faces.retain(|_| *k.next().expect("as long"));
    let mut k = keep.iter();
    from.retain(|_| *k.next().expect("as long"));
    done.dropped += before - m.faces.len();
}

/// Points at open edges that are only a hair apart become one. Says whether there were any.
fn near(m: &mut Mesh, bad: &HashMap<Edge, i32>) -> bool {
    let mut at: Vec<u32> = bad.keys().flat_map(|e| [e.0, e.1]).collect();
    at.sort_unstable();
    at.dedup();
    let (mut lo, mut hi) = ([f64::MAX; 3], [f64::MIN; 3]);
    m.points.iter().for_each(|p| (0..3).for_each(|i| (lo[i], hi[i]) = (lo[i].min(p[i]), hi[i].max(p[i]))));
    let hair = (0..3).map(|i| hi[i] - lo[i]).fold(0.0, f64::max) * 2e-5;
    if hair <= 0.0 {
        return false;
    }
    let cell = |p: D3| p.map(|v| (v / hair).floor() as i64);
    let mut cells: HashMap<[i64; 3], Vec<u32>> = HashMap::new();
    let mut to: HashMap<u32, u32> = HashMap::new();
    for i in at {
        let p = m.points[i as usize];
        let c = cell(p);
        let mut best: Option<(f64, u32)> = None;
        for d in 0..27i64 {
            for j in cells.get(&[c[0] + d % 3 - 1, c[1] + d / 3 % 3 - 1, c[2] + d / 9 - 1]).into_iter().flatten() {
                let e = sub(m.points[*j as usize], p);
                let far = dot(e, e);
                if far <= hair * hair && best.is_none_or(|b| far < b.0) {
                    best = Some((far, *j));
                }
            }
        }
        match best {
            Some((_, j)) => drop(to.insert(i, j)),
            None => cells.entry(c).or_default().push(i),
        }
    }
    if to.is_empty() {
        return false;
    }
    m.faces.iter_mut().flatten().for_each(|i| *i = *to.get(i).unwrap_or(i));
    true
}

/// Turns round what doesn't face the same way as what it hangs together with, and then those pieces
/// that are inside out.
fn turn(m: &mut Mesh, done: &mut Mended) {
    let mut all: Vec<(Edge, u32, bool)> = m.faces.iter().enumerate().flat_map(|(i, f)| edges(f).map(|(a, b)| (key(a, b), i as u32, a < b))).collect();
    rayon::slice::ParallelSliceMut::par_sort_unstable(&mut all[..]);
    // Over an edge with just two triangles each knows how the other has to lie.
    let mut beside: Vec<Vec<(u32, bool)>> = vec![vec![]; m.faces.len()];
    for two in all.chunk_by(|a, b| a.0 == b.0).filter(|r| r.len() == 2) {
        let same = two[0].2 != two[1].2;
        beside[two[0].1 as usize].push((two[1].1, same));
        beside[two[1].1 as usize].push((two[0].1, same));
    }
    let mut way: Vec<Option<bool>> = vec![None; m.faces.len()];
    for first in 0..m.faces.len() {
        if way[first].is_some() {
            continue;
        }
        way[first] = Some(true);
        let (mut piece, mut next) = (vec![first], 0);
        while next < piece.len() {
            let f = piece[next];
            next += 1;
            let now = way[f].expect("set before it got here");
            for (g, same) in &beside[f] {
                if way[*g as usize].is_none() {
                    way[*g as usize] = Some(now == *same);
                    piece.push(*g as usize);
                }
            }
        }
        // As most of it was. Nothing to turn: as it came, also where it is the wall of a hollow.
        let turned: Vec<usize> = piece.iter().copied().filter(|f| way[*f] == Some(false)).collect();
        if turned.is_empty() {
            continue;
        }
        let other = turned.len() * 2 > piece.len();
        let mut n = 0;
        for f in &piece {
            if (way[*f] == Some(false)) != other {
                m.faces[*f].swap(1, 2);
                n += 1;
            }
        }
        if volume(m, piece.iter().copied()) < 0.0 {
            piece.iter().for_each(|f| m.faces[*f].swap(1, 2));
            n = piece.len() - n;
        }
        done.turned += n;
    }
}

/// Closes every hole with triangles between the points round it.
fn fill(m: &mut Mesh, from: &mut Vec<u32>, bad: &HashMap<Edge, i32>, done: &mut Mended) {
    // The edges that are missing, each the other way round from the one that is there.
    let mut next: HashMap<u32, Vec<u32>> = HashMap::new();
    let mut order: Vec<(Edge, i32)> = bad.iter().map(|(e, n)| (*e, *n)).collect();
    order.sort_unstable();
    for ((a, b), n) in order {
        let (a, b) = if n > 0 { (b, a) } else { (a, b) };
        (0..n.abs()).for_each(|_| next.entry(a).or_default().push(b));
    }
    let mut starts: Vec<u32> = next.keys().copied().collect();
    starts.sort_unstable();
    for s in starts {
        // As many lead away from each point as come to it, so it always goes on until it is back.
        let (mut way, mut at): (Vec<u32>, HashMap<u32, usize>) = (vec![s], HashMap::from([(s, 0)]));
        while let Some(n) = next.get_mut(way.last().expect("never empty")).and_then(|n| n.pop()) {
            // Wherever it comes by a point again a ring is closed.
            if let Some(k) = at.get(&n).copied() {
                if close(m, from, &way[k..]) { done.holes += 1 } else { done.seams += 1 }
                for p in way.drain(k + 1..) {
                    at.remove(&p);
                }
            } else {
                at.insert(n, way.len());
                way.push(n);
            }
        }
    }
}

/// Says whether there was room between its edges.
fn close(m: &mut Mesh, from: &mut Vec<u32>, ring: &[u32]) -> bool {
    if ring.len() < 3 {
        return false;
    }
    let first = m.faces.len();
    if ring.len() > 3000 {
        // Round its middle.
        let sum = ring.iter().fold([0.0; 3], |s, i| add(s, m.points[*i as usize]));
        let middle = m.points.len() as u32;
        m.points.push(sum.map(|v| v / ring.len() as f64));
        m.faces.extend((0..ring.len()).map(|i| [ring[i], ring[(i + 1) % ring.len()], middle]));
    } else {
        let points: Vec<[f32; 3]> = ring.iter().map(|i| m.points[*i as usize].map(|v| v as f32)).collect();
        let all: Vec<u32> = (0..ring.len() as u32).collect();
        m.faces.extend(super::super::triangles(&all, &points).into_iter().map(|t| t.map(|i| ring[i])));
    }
    from.resize(m.faces.len(), FILLED);
    let area = |f: &[u32; 3]| {
        let [a, b, c] = f.map(|i| m.points[i as usize]);
        let n = cross(sub(b, a), sub(c, a));
        dot(n, n).sqrt()
    };
    let long = |i: usize| {
        let e = sub(m.points[ring[(i + 1) % ring.len()] as usize], m.points[ring[i] as usize]);
        dot(e, e).sqrt()
    };
    let round: f64 = (0..ring.len()).map(long).sum();
    m.faces[first..].iter().map(area).sum::<f64>() > 1e-5 * round * round
}
