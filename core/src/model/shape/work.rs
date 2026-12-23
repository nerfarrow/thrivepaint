//! What can be done to the shape of a model, from the model as it is to the one that comes of it.

use super::{
    ask::{self, How, Piece},
    by as times,
    form::Form,
    put::{put, New, Of, Source},
    rim,
    sub,
    whole::{volume, whole, Mended, FILLED},
    wide, Mesh, Move, D3, STOPPED,
};
use crate::{
    effect::Stop,
    model::{Detail, Figure, Look, Solid},
    Px,
};
use rayon::prelude::*;
use std::{ops::Range, sync::Arc};

/// Which side of a cut stays.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Side {
    #[default]
    Both,
    /// Where the direction of the cut points to.
    Upper,
    Lower,
}

/// What color new surfaces get. `None` is like a model without a color.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ink {
    /// The one that is round them, or this if there is nothing round them.
    Around(Option<Px>),
    One(Option<Px>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    /// A shape on the model or out of it, or only what is in both.
    Put {
        form: Form,
        /// Where its ground is.
        at: Move,
        how: How,
        /// So much farther down than its ground it begins, or farther up if it goes into the model.
        below: f64,
        ink: Ink,
        /// Another model brings the colors it has.
        own: bool,
        /// The triangle it stands on: to that part it goes.
        on: u32,
    },
    /// Through everything along a plane: `n · p = d`.
    Cut { n: D3, d: f64, keep: Side, apart: f64, ink: Ink },
    /// Turned, mirrored or resized.
    Move(Move),
    Repair,
    /// Everything that doesn't hang together becomes a part of its own.
    Split,
    /// All parts become one, without what is inside of it.
    Melt,
    /// Takes away the part that shows.
    Drop,
    /// As few triangles as it can do with, if none of it is to come farther than that from where it was.
    Simplify(f64),
}

/// Something that is to be done to a model.
pub struct Work {
    pub op: Op,
    pub to: Arc<Figure>,
}

/// What came of it, and what there is to say about that.
pub struct Done {
    pub figure: Figure,
    pub words: Option<String>,
}

/// As many parts it is taken apart into at most. All that is smaller becomes one more.
const PARTS: usize = 200;

/// A part of the model: one of its groups, or what is in none.
struct Section {
    name: String,
    faces: Range<usize>,
    /// It shows, and so it is what is worked on.
    shown: bool,
}

fn sections(s: &Solid, group: Option<usize>) -> Vec<Section> {
    let all = s.faces.len();
    if s.groups.is_empty() {
        return vec![Section { name: String::new(), faces: 0..all, shown: true }];
    }
    let mut v: Vec<Section> = s.groups.iter().enumerate().map(|(i, g)| Section { name: g.name.clone(), faces: g.faces.start as usize..g.faces.end as usize, shown: group.is_none_or(|k| k == i) }).collect();
    v.sort_by_key(|s| s.faces.start);
    let mut at = 0;
    let mut rest = vec![];
    for s in &v {
        if s.faces.start > at {
            rest.push(at..s.faces.start);
        }
        at = at.max(s.faces.end);
    }
    if at < all {
        rest.push(at..all);
    }
    v.extend(rest.into_iter().map(|faces| Section { name: "Rest".into(), faces, shown: group.is_none() }));
    v.retain(|s| !s.faces.is_empty());
    v
}

/// Some of the triangles of a model with only the points they need, and their numbers there.
pub(super) fn gather(s: &Solid, faces: Range<usize>) -> (Mesh, Vec<u32>) {
    let of = &s.faces[faces.clone()];
    let mut used: Vec<u32> = of.par_iter().flat_map_iter(|f| f.p).collect();
    used.par_sort_unstable();
    used.dedup();
    let mesh = Mesh {
        points: used.par_iter().map(|i| wide(s.points[*i as usize])).collect(),
        faces: of.par_iter().map(|f| f.p.map(|i| used.binary_search(&i).expect("it is one of them") as u32)).collect(),
    };
    (mesh, (faces.start as u32..faces.end as u32).collect())
}

/// What hangs together, as lists of triangles, the largest first. The wall of a hollow stays with what is round it.
pub(super) fn pieces(m: &Mesh) -> Vec<Vec<u32>> {
    let mut up: Vec<u32> = (0..m.points.len() as u32).collect();
    fn top(up: &mut [u32], mut i: u32) -> u32 {
        while up[i as usize] != i {
            up[i as usize] = up[up[i as usize] as usize];
            i = up[i as usize];
        }
        i
    }
    for f in &m.faces {
        let a = top(&mut up, f[0]);
        for k in &f[1..] {
            let b = top(&mut up, *k);
            up[b as usize] = a;
        }
    }
    let mut number = vec![u32::MAX; m.points.len()];
    let mut all: Vec<Vec<u32>> = vec![];
    for (i, f) in m.faces.iter().enumerate() {
        let t = top(&mut up, f[0]) as usize;
        if number[t] == u32::MAX {
            number[t] = all.len() as u32;
            all.push(vec![]);
        }
        all[number[t] as usize].push(i as u32);
    }
    struct Lump {
        faces: Vec<u32>,
        lo: D3,
        hi: D3,
        volume: f64,
    }
    let mut lumps: Vec<Lump> = all.into_iter().map(|faces| {
        let (mut lo, mut hi) = ([f64::MAX; 3], [f64::MIN; 3]);
        for p in faces.iter().flat_map(|f| m.faces[*f as usize]).map(|i| m.points[i as usize]) {
            (0..3).for_each(|i| (lo[i], hi[i]) = (lo[i].min(p[i]), hi[i].max(p[i])));
        }
        Lump { volume: volume(m, faces.iter().map(|f| *f as usize)), faces, lo, hi }
    }).collect();
    lumps.sort_by(|a, b| b.volume.total_cmp(&a.volume));
    let solid = lumps.iter().take_while(|l| l.volume >= 0.0).count();
    let hollow = lumps.split_off(solid);
    if lumps.is_empty() {
        return hollow.into_iter().map(|l| l.faces).collect();
    }
    for h in hollow {
        // The smallest one it lies in.
        let round = lumps.iter().rposition(|l| (0..3).all(|i| l.lo[i] <= h.lo[i] && l.hi[i] >= h.hi[i])).unwrap_or(0);
        lumps[round].faces.extend(h.faces);
    }
    lumps.into_iter().map(|l| l.faces).collect()
}

/// Some triangles of a mesh, without points nobody needs.
fn some(m: &Mesh, faces: &[u32]) -> Mesh {
    let mut used: Vec<u32> = faces.iter().flat_map(|f| m.faces[*f as usize]).collect();
    used.par_sort_unstable();
    used.dedup();
    Mesh {
        points: used.iter().map(|i| m.points[*i as usize]).collect(),
        faces: faces.par_iter().map(|f| m.faces[*f as usize].map(|i| used.binary_search(&i).expect("it is one of them") as u32)).collect(),
    }
}

/// A part on its way to the new model.
struct Part {
    name: String,
    mesh: Mesh,
    of: Vec<Of>,
    shown: bool,
}

impl Part {
    /// Just as it was.
    fn left(s: &Solid, x: &Section) -> Part {
        let (mesh, from) = gather(s, x.faces.clone());
        Part { name: x.name.clone(), mesh, of: from.into_iter().map(|i| Of::Old(0, i)).collect(), shown: x.shown }
    }
}

impl Work {
    /// Does it. `size` is how large the picture is in which it stands.
    pub fn run(&self, size: (u32, u32), stop: &Stop) -> Result<Done, String> {
        if let Op::Simplify(within) = self.op {
            let was = self.to.shows().0;
            let (figure, gone) = crate::model::sculpt::simplify(&self.to, within, stop)?;
            return Ok(Done { figure, words: Some(format!("{} triangles instead of {}.", many(was - gone), many(was))) });
        }
        let (solid, paint) = (&*self.to.solid, self.to.paint.as_deref());
        let all = sections(solid, self.to.pose.group);
        let named = !solid.groups.is_empty();
        let own = Source { solid, paint, by: None };
        let halt = || if stop.on() { Err(STOPPED.to_string()) } else { Ok(()) };
        // Closed ones of those that are worked on, and what had to be mended.
        let closed = || -> Result<(Vec<(Mesh, Vec<u32>)>, Mended), String> {
            let mut done = Mended::default();
            let mut v = vec![];
            for x in all.iter().filter(|x| x.shown) {
                let (mesh, from) = gather(solid, x.faces.clone());
                let w = whole(mesh, from);
                halt()?;
                done = done.and(w.mended);
                v.push((w.mesh, w.from));
            }
            Ok((v, done))
        };
        let of = |source: u32, from: &[u32], i: u32| from.get(i as usize).filter(|f| **f != FILLED).map_or(Of::New(0), |f| Of::Old(source, *f));
        let mut said: Vec<String> = vec![];
        let mended = |m: Mended| m.grave().words().map(|w| format!("It wasn't a closed solid before: {w}."));
        let (parts, sources, ink, still): (Vec<Part>, Vec<Source>, Ink, bool);
        // Keeps what another model lends for as long as it is needed.
        let made;
        match &self.op {
            Op::Put { form, at, how, below, ink: color, own: brings, on } => {
                made = form.mesh(*how != How::Join, *below);
                let shape = made.mesh.moved(at);
                // It goes onto the part it stands on, and out of all that show.
                let to = all.iter().position(|x| x.shown && (*how != How::Join || x.faces.contains(&(*on as usize)))).ok_or("it stands on nothing")?;
                let worked = |i: usize| all[i].shown && (*how != How::Join || i == to);
                let mut done = Mended::default();
                let (mut meshes, mut froms) = (vec![], vec![]);
                for (_, x) in all.iter().enumerate().filter(|(i, _)| worked(*i)) {
                    let (mesh, from) = gather(solid, x.faces.clone());
                    let w = whole(mesh, from);
                    halt()?;
                    done = done.and(w.mended);
                    meshes.push(w.mesh);
                    froms.push(w.from);
                }
                let n = meshes.len() as u32;
                let mut new = ask::join(&meshes, &[shape], *how, stop)?.into_iter();
                let touched = |p: &Piece| p.from.iter().any(|f| f[0] >= n);
                let (mut v, mut k, mut any) = (vec![], 0, false);
                for (i, x) in all.iter().enumerate() {
                    if !worked(i) {
                        v.push(Part::left(solid, x));
                        continue;
                    }
                    let p = new.next().expect("as many as were sent");
                    any |= touched(&p) || p.mesh.faces.is_empty();
                    if *how == How::CutOut && !touched(&p) && !p.mesh.faces.is_empty() {
                        v.push(Part::left(solid, x));
                    } else if !p.mesh.faces.is_empty() {
                        let of = p.from.iter().map(|[s, i]| if *s < n { of(0, &froms[k], *i) } else { made.of.as_ref().filter(|_| *brings).map_or(Of::New(0), |b| of(1, &b.1, *i)) }).collect();
                        v.push(Part { name: x.name.clone(), mesh: p.mesh, of, shown: true });
                    }
                    k += 1;
                }
                if !any {
                    return Err("The shape doesn't reach into the model.".into());
                }
                said.extend(mended(done));
                let other = made.source().filter(|_| *brings).map(|s| Source { by: s.by.map(|m| Move { axes: m.axes.map(|a| at.dir(a)), to: at.at(m.to) }), ..s });
                (parts, sources, ink, still) = (v, [own].into_iter().chain(other).collect(), *color, true);
            }
            Op::Cut { n, d, keep, apart, ink: color } => {
                let (w, done) = closed()?;
                let (meshes, froms): (Vec<_>, Vec<_>) = w.into_iter().unzip();
                let mut new = ask::split(&meshes, *n, *d, stop)?.into_iter().zip(froms).enumerate();
                let up = Move { to: times(*n, if *keep == Side::Both { *apart } else { 0.0 }), ..Move::NONE };
                let (mut v, mut any) = (vec![], false);
                for x in &all {
                    if !x.shown {
                        v.push(Part::left(solid, x));
                        continue;
                    }
                    let (k, ([hi, lo], from)) = new.next().expect("as many as were sent");
                    let both = !hi.mesh.faces.is_empty() && !lo.mesh.faces.is_empty();
                    any |= both;
                    for (p, upper) in [(lo, false), (hi, true)] {
                        if p.mesh.faces.is_empty() || *keep == if upper { Side::Lower } else { Side::Upper } {
                            continue;
                        }
                        // One that only lies on that side goes along with it.
                        let name = match (both && *keep == Side::Both, x.name.as_str(), upper) {
                            (false, name, _) => name.to_string(),
                            (_, "", true) => "Upper Part".into(),
                            (_, "", false) => "Lower Part".into(),
                            (_, name, true) => format!("{name}, upper"),
                            (_, name, false) => format!("{name}, lower"),
                        };
                        let source = upper as u32;
                        let of = p.from.iter().map(|[s, i]| if *s == k as u32 { of(source, &from, *i) } else { Of::New(0) }).collect();
                        v.push(Part { name, mesh: if upper { p.mesh.moved(&up) } else { p.mesh }, of, shown: true });
                    }
                }
                if !any {
                    return Err("The cut doesn't go through the model.".into());
                }
                said.extend(mended(done));
                (parts, sources, ink, still) = (v, vec![own, Source { by: Some(up), ..own }], *color, true);
            }
            Op::Move(m) => {
                let v = all.iter().map(|x| {
                    let p = Part::left(solid, x);
                    if x.shown { Part { mesh: p.mesh.moved(m), of: p.of.iter().map(|o| if let Of::Old(_, i) = o { Of::Old(1, *i) } else { *o }).collect(), ..p } } else { p }
                }).collect();
                (parts, sources, ink, still) = (v, vec![own, Source { by: Some(*m), ..own }], Ink::Around(None), false);
            }
            Op::Repair => {
                let (w, done) = closed()?;
                said.push(done.words().ok_or("There is nothing to repair: it is closed all round, and everything faces outwards.")? + ".");
                let mut w = w.into_iter();
                let v = all.iter().map(|x| {
                    if !x.shown {
                        return Part::left(solid, x);
                    }
                    let (mesh, from) = w.next().expect("one for each");
                    Part { name: x.name.clone(), of: (0..from.len() as u32).map(|i| of(0, &from, i)).collect(), mesh, shown: true }
                }).filter(|p| !p.mesh.faces.is_empty()).collect();
                (parts, sources, ink, still) = (v, vec![own], Ink::Around(None), true);
            }
            Op::Split => {
                let mut v = vec![];
                for x in &all {
                    if !x.shown {
                        v.push(Part::left(solid, x));
                        continue;
                    }
                    let (mesh, from) = gather(solid, x.faces.clone());
                    let all = pieces(&mesh);
                    halt()?;
                    let many = all.len();
                    let name = |i: usize| match (many, x.name.as_str()) {
                        (1, name) => name.to_string(),
                        (_, "") => format!("Part {}", i + 1),
                        (_, name) => format!("{name} {}", i + 1),
                    };
                    let mut add = |faces: &[u32], name: String| v.push(Part { name, mesh: some(&mesh, faces), of: faces.iter().map(|f| Of::Old(0, from[*f as usize])).collect(), shown: true });
                    all.iter().take(PARTS).enumerate().for_each(|(i, faces)| add(faces, name(i)));
                    if many > PARTS {
                        add(&all[PARTS..].concat(), "Small Pieces".into());
                        said.push(format!("{many} pieces. The {} smallest are one part together.", many - PARTS));
                    }
                }
                if v.len() <= all.len() {
                    return Err(if v.len() > 1 { "Every part is in one piece already." } else { "It is all in one piece." }.into());
                }
                if said.is_empty() {
                    said.push(format!("{} parts now. The list in the row at the top shows each alone.", v.len()));
                }
                (parts, sources, ink, still) = (v, vec![own], Ink::Around(None), true);
            }
            Op::Melt => {
                let (w, done) = closed()?;
                // Each lump for itself: two in one part can stand in each other too.
                let (mut meshes, mut froms) = (vec![], vec![]);
                for (mesh, from) in &w {
                    for faces in pieces(mesh) {
                        froms.push(faces.iter().map(|f| from[*f as usize]).collect::<Vec<u32>>());
                        meshes.push(some(mesh, &faces));
                    }
                }
                if meshes.len() < 2 {
                    return Err("It is all in one piece.".into());
                }
                halt()?;
                let p = ask::melt(&meshes, stop)?;
                said.extend(mended(done));
                let melted = Part { name: all.iter().find(|x| x.shown).map_or(String::new(), |x| x.name.clone()), of: p.from.iter().map(|[s, i]| froms.get(*s as usize).map_or(Of::New(0), |from| of(0, from, *i))).collect(), mesh: p.mesh, shown: true };
                let mut v: Vec<Part> = all.iter().filter(|x| !x.shown).map(|x| Part::left(solid, x)).collect();
                v.insert(all.iter().position(|x| x.shown).unwrap_or(0).min(v.len()), melted);
                (parts, sources, ink, still) = (v, vec![own], Ink::Around(None), true);
            }
            Op::Simplify(_) => unreachable!("it is done already"),
            Op::Drop => {
                let v: Vec<Part> = all.iter().filter(|x| !x.shown).map(|x| Part::left(solid, x)).collect();
                if v.is_empty() {
                    return Err("Choose the part in the list in the row at the top first. All of it together is the layer: delete that.".into());
                }
                (parts, sources, ink, still) = (v, vec![own], Ink::Around(None), false);
            }
        }
        halt()?;
        if parts.iter().all(|p| !p.shown && !matches!(self.op, Op::Drop)) {
            return Err("Nothing of the model would be left.".into());
        }
        // What was chosen stays chosen, unless there are several of it now or it is gone.
        let mut shown = parts.iter().enumerate().filter(|(_, p)| p.shown).map(|p| p.0);
        let one = shown.next().filter(|_| self.to.pose.group.is_some() && shown.next().is_none());
        let named = parts.len() > 1 || named && !matches!(self.op, Op::Melt);
        let mut parts: Vec<New> = parts.into_iter().map(|p| New { name: p.name, mesh: p.mesh, of: p.of }).collect();
        let (Ink::Around(color) | Ink::One(color)) = ink;
        let mut looks = vec![Look { color, skin: None }];
        // Where nothing has a color there is none to be found.
        if matches!(ink, Ink::Around(_)) && (paint.is_some() || solid.colored()) {
            let sheets = self.to.sheets();
            let there = self.to.surface(&sheets);
            parts.iter_mut().for_each(|p| rim::color(&there, &sources, &p.mesh, &mut p.of, &mut looks, color));
        }
        let (new, paint) = put(&sources, parts, looks, named)?;
        halt()?;
        let mut figure = self.to.reshaped(Arc::new(new), paint.map(Arc::new), one.filter(|_| named), size, still);
        if let Some(d) = figure.draw(size, Detail::Rough(1.0), stop) {
            figure.show(d);
        }
        halt()?;
        Ok(Done { figure, words: (!said.is_empty()).then(|| said.join(" ")) })
    }
}

/// A large number as one can read it.
pub fn many(n: usize) -> String {
    let s = n.to_string();
    s.bytes().enumerate().fold(String::new(), |mut to, (i, b)| {
        if i > 0 && (s.len() - i) % 3 == 0 {
            to.push(',');
        }
        to.push(b as char);
        to
    })
}

/// How a model stands, as a box: its lowest corner and its highest.
pub fn bounds(f: &Figure) -> (D3, D3) {
    let s = &f.solid;
    let one = |f: &crate::model::Face| f.p.map(|i| wide(s.points[i as usize]));
    let none = || ([f64::MAX; 3], [f64::MIN; 3]);
    let both = |a: (D3, D3), b: (D3, D3)| (std::array::from_fn(|i| a.0[i].min(b.0[i])), std::array::from_fn(|i| a.1[i].max(b.1[i])));
    s.faces[f.faces()].par_iter().fold(none, |b, t| one(t).into_iter().fold(b, |b, p| both(b, (p, p)))).reduce(none, both)
}

impl Move {
    /// The same for something that stands on the ground and keeps its middle there.
    pub fn standing(self, f: &Figure) -> Move {
        let (lo, hi) = bounds(f);
        let up = match f.pose.up {
            crate::model::Up::Z => 2,
            crate::model::Up::Y => 1,
        };
        let middle: D3 = std::array::from_fn(|i| (lo[i] + hi[i]) / 2.0);
        let m = self.around(middle);
        // All corners of it, to know how low it is now.
        let s = &f.solid;
        let low = s.faces[f.faces()].par_iter().flat_map_iter(|t| t.p).map(|i| m.at(wide(s.points[i as usize]))[up]).reduce(|| f64::MAX, f64::min);
        let mut to = m.to;
        to[up] += lo[up] - low;
        Move { to, ..m }
    }
}

/// How wide, deep and high the part of a model is that shows, in what its file counts in.
pub fn size(f: &Figure) -> D3 {
    let (lo, hi) = bounds(f);
    sub(hi, lo)
}
